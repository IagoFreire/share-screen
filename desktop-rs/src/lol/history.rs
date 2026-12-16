//! The logged-in account's last games, read from the League client for the phone's match
//! history. The client's list only describes this player; each game's own page adds the
//! other nine, so it is read once per game (games never change) and kept in a cache.
//! A port of `desktop/src/main/lol/matchHistory.ts`.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::lcu::Lcu;
use super::state::{list, num, text};
use super::types::{Account, Match, MatchHistory};

pub const HISTORY_SIZE: usize = 20;
/// A game whose own page keeps failing is kept as the list describes it after this many tries.
pub const FULL_READ_ATTEMPTS: u32 = 3;
const ITEM_SLOTS: usize = 7;

/// The Riot account; None until the client knows it (or without a Riot ID).
pub fn map_account(summoner: &Value, locale: &Value) -> Option<Account> {
    let game_name = text(&summoner["gameName"]);
    let tag_line = text(&summoner["tagLine"]);
    if game_name.is_empty() || tag_line.is_empty() {
        return None;
    }
    let region = text(&locale["region"]).to_lowercase();
    Some(Account {
        game_name,
        tag_line,
        region: if region.is_empty() {
            "br".into()
        } else {
            region
        },
        profile_icon_id: num(&summoner["profileIconId"]),
        level: num(&summoner["summonerLevel"]),
    })
}

/// Shapes one game from `puuid`'s side. The list's games hold only that player; a game's
/// own page holds all ten, which also gives the team's kills and both teams' champions.
pub fn map_game(game: &Value, puuid: &str) -> Option<Match> {
    if !game.is_object() {
        return None;
    }
    let participants = list(&game["participants"]);
    let puuids: HashMap<i64, String> = list(&game["participantIdentities"])
        .into_iter()
        .map(|identity| {
            (
                num(&identity["participantId"]),
                text(&identity["player"]["puuid"]),
            )
        })
        .collect();
    let me = participants
        .iter()
        .find(|participant| {
            puuids
                .get(&num(&participant["participantId"]))
                .is_some_and(|id| id == puuid)
        })
        .or_else(|| (participants.len() == 1).then(|| &participants[0]))?;

    let stats = &me["stats"];
    let team_id = num(&me["teamId"]);
    let (team, others): (Vec<&Value>, Vec<&Value>) = participants
        .iter()
        .partition(|participant| num(&participant["teamId"]) == team_id);

    Some(Match {
        game_id: num(&game["gameId"]),
        queue_id: num(&game["queueId"]),
        game_mode: text(&game["gameMode"]),
        started_at: num(&game["gameCreation"]),
        duration_seconds: num(&game["gameDuration"]),
        win: stats["win"] == true,
        remake: stats["gameEndedInEarlySurrender"] == true,
        champion_id: num(&me["championId"]),
        champ_level: num(&stats["champLevel"]),
        spell_ids: vec![num(&me["spell1Id"]), num(&me["spell2Id"])],
        keystone_id: num(&stats["perk0"]),
        sub_style_id: num(&stats["perkSubStyle"]),
        kills: num(&stats["kills"]),
        deaths: num(&stats["deaths"]),
        assists: num(&stats["assists"]),
        team_kills: team
            .iter()
            .map(|participant| num(&participant["stats"]["kills"]))
            .sum(),
        cs: num(&stats["totalMinionsKilled"]) + num(&stats["neutralMinionsKilled"]),
        items: (0..ITEM_SLOTS)
            .map(|slot| num(&stats[format!("item{slot}")]))
            .collect(),
        allies: team
            .iter()
            .map(|participant| num(&participant["championId"]))
            .collect(),
        enemies: others
            .iter()
            .map(|participant| num(&participant["championId"]))
            .collect(),
    })
}

/// Games already read, by `"{puuid}:{gameId}"` (the same game differs per player), and
/// failed reads of a game's own page by the same key.
#[derive(Default)]
pub struct HistoryCache {
    games: HashMap<String, Match>,
    failures: HashMap<String, u32>,
}

/// None while the client has nobody logged in yet.
pub async fn read_match_history(
    lcu: &Lcu,
    cache: &mut HistoryCache,
    now: i64,
) -> Option<MatchHistory> {
    let (summoner, locale) = tokio::join!(
        lcu.get("/lol-summoner/v1/current-summoner"),
        lcu.get("/riotclient/region-locale")
    );
    let account = map_account(&summoner, &locale)?;
    let puuid = text(&summoner["puuid"]);
    if puuid.is_empty() {
        return None;
    }

    let path = format!(
        "/lol-match-history/v1/products/lol/{}/matches?begIndex=0&endIndex={}",
        url::form_urlencoded::byte_serialize(puuid.as_bytes()).collect::<String>(),
        HISTORY_SIZE - 1
    );
    let body = lcu.get(&path).await;
    let games = list(&body["games"]["games"]);

    let mut matches = Vec::new();
    for game in games.into_iter().take(HISTORY_SIZE) {
        let key = format!("{puuid}:{}", num(&game["gameId"]));
        if let Some(known) = cache.games.get(&key) {
            matches.push(known.clone());
            continue;
        }
        let full = map_game(
            &lcu.get(&format!(
                "/lol-match-history/v1/games/{}",
                num(&game["gameId"])
            ))
            .await,
            &puuid,
        );
        let Some(game_match) = full.clone().or_else(|| map_game(game, &puuid)) else {
            continue;
        };
        // A game read in full is final; one from the list alone is retried a few times, then kept.
        if full.is_some() {
            cache.games.insert(key.clone(), game_match.clone());
            cache.failures.remove(&key);
        } else {
            let failed = cache.failures.get(&key).copied().unwrap_or(0) + 1;
            cache.failures.insert(key.clone(), failed);
            if failed >= FULL_READ_ATTEMPTS {
                cache.games.insert(key, game_match.clone());
            }
        }
        matches.push(game_match);
    }
    matches.sort_by_key(|game| std::cmp::Reverse(game.started_at));

    Some(MatchHistory {
        account,
        matches,
        updated_at: now,
    })
}

/// Accepts only what a saved history file could hold; anything else is ignored.
pub fn parse_saved_history(text_content: &str) -> Option<MatchHistory> {
    let value: Value = serde_json::from_str(text_content).ok()?;
    let saved = &value["account"];
    let summoner = json!({
        "gameName": saved["gameName"],
        "tagLine": saved["tagLine"],
        "profileIconId": saved["profileIconId"],
        "summonerLevel": saved["level"],
    });
    let account = map_account(&summoner, &json!({ "region": saved["region"] }))?;
    let matches: Vec<Match> = serde_json::from_value(value["matches"].clone()).ok()?;
    Some(MatchHistory {
        account,
        matches,
        updated_at: num(&value["updatedAt"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_account_and_defaults_the_region() {
        let account = map_account(
            &json!({ "gameName": "Iago", "tagLine": "BR1", "summonerLevel": 30 }),
            &Value::Null,
        )
        .unwrap();
        assert_eq!(account.region, "br");
        assert_eq!(account.level, 30);
        assert_eq!(map_account(&json!({ "gameName": "" }), &Value::Null), None);
    }

    #[test]
    fn shapes_a_full_game_from_the_players_side() {
        let game = json!({
            "gameId": 9, "queueId": 450, "gameMode": "ARAM", "gameCreation": 1000, "gameDuration": 1200,
            "participantIdentities": [
                { "participantId": 1, "player": { "puuid": "me" } },
                { "participantId": 2, "player": { "puuid": "ally" } },
                { "participantId": 3, "player": { "puuid": "foe" } },
            ],
            "participants": [
                { "participantId": 1, "teamId": 100, "championId": 103, "stats": { "win": true, "kills": 5, "item0": 3089 } },
                { "participantId": 2, "teamId": 100, "championId": 17, "stats": { "kills": 3 } },
                { "participantId": 3, "teamId": 200, "championId": 22, "stats": { "kills": 9 } },
            ],
        });
        let result = map_game(&game, "me").unwrap();
        assert!(result.win);
        assert_eq!(result.team_kills, 8);
        assert_eq!(result.allies, vec![103, 17]);
        assert_eq!(result.enemies, vec![22]);
        assert_eq!(result.items[0], 3089);
        assert_eq!(result.items.len(), 7);
    }

    #[test]
    fn reads_back_a_saved_history_and_refuses_garbage() {
        let saved = json!({
            "account": { "gameName": "Iago", "tagLine": "BR1", "region": "br", "profileIconId": 1, "level": 30 },
            "matches": [],
            "updatedAt": 5,
        });
        let history = parse_saved_history(&saved.to_string()).unwrap();
        assert_eq!(history.account.level, 30);
        assert_eq!(history.updated_at, 5);
        assert_eq!(parse_saved_history("nope"), None);
    }
}
