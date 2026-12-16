//! Reads the client's current situation and shapes it into the LolState the phone draws.
//! A port of `desktop/src/main/lol/lolState.ts`.

use std::collections::HashSet;

use serde_json::Value;

use super::lcu::Lcu;
use super::types::{
    ActionType, AramSelect, ChampSelect, ChampSelectAction, LolState, ReadyCheck, ReadyResponse,
    RecommendedPage, RunePage, TeamMember,
};

// Lenient readers for the client's JSON: a missing or odd field reads as empty, like
// the TypeScript version's num/str/list.

pub(crate) fn num(value: &Value) -> i64 {
    match value {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        _ => 0,
    }
}

pub(crate) fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

pub(crate) fn list(value: &Value) -> Vec<&Value> {
    value
        .as_array()
        .map(|items| items.iter().filter(|item| item.is_object()).collect())
        .unwrap_or_default()
}

pub(crate) fn ids(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .map(|items| items.iter().map(num).filter(|id| *id > 0).collect())
        .unwrap_or_default()
}

pub fn map_ready_check(body: &Value) -> Option<ReadyCheck> {
    if body["state"] != "InProgress" {
        return None;
    }
    let response = match body["playerResponse"].as_str() {
        Some("Accepted") => ReadyResponse::Accepted,
        Some("Declined") => ReadyResponse::Declined,
        _ => ReadyResponse::None,
    };
    Some(ReadyCheck { response })
}

/// Every action in the session, flattened from its turns.
fn actions(session: &Value) -> Vec<&Value> {
    session["actions"]
        .as_array()
        .map(|turns| turns.iter().flat_map(list).collect())
        .unwrap_or_default()
}

fn action_type(action: &Value) -> Option<ActionType> {
    match action["type"].as_str() {
        Some("pick") => Some(ActionType::Pick),
        Some("ban") => Some(ActionType::Ban),
        _ => None,
    }
}

/// This player's turn if it is one, else their next unfinished action (picks can be shown early).
fn my_action(session: &Value, cell_id: i64) -> Option<ChampSelectAction> {
    let mine: Vec<&Value> = actions(session)
        .into_iter()
        .filter(|action| num(&action["actorCellId"]) == cell_id && action["completed"] != true)
        .filter(|action| action_type(action).is_some())
        .collect();
    let action = mine
        .iter()
        .find(|action| action["isInProgress"] == true)
        .or_else(|| {
            mine.iter()
                .find(|action| action_type(action) == Some(ActionType::Pick))
        })
        .or_else(|| mine.first())?;
    Some(ChampSelectAction {
        id: num(&action["id"]),
        kind: action_type(action)?,
        champion_id: num(&action["championId"]),
        in_progress: action["isInProgress"] == true,
    })
}

/// The bench, in modes that have one. Newer clients list `benchChampions` as objects,
/// older ones `benchChampionIds` as numbers.
pub fn map_aram(session: &Value, mode_name: &str) -> Option<AramSelect> {
    if session["benchEnabled"] != true {
        return None;
    }
    let bench = match session["benchChampions"].as_array() {
        Some(_) => list(&session["benchChampions"])
            .into_iter()
            .map(|entry| num(&entry["championId"]))
            .filter(|id| *id > 0)
            .collect(),
        None => ids(&session["benchChampionIds"]),
    };
    Some(AramSelect {
        mode_name: mode_name.to_owned(),
        bench,
        rerolls_remaining: num(&session["rerollsRemaining"]),
        can_reroll: session["allowRerolling"] == true,
    })
}

pub fn map_champ_select(
    session: &Value,
    pickable: &Value,
    bannable: &Value,
    mode_name: &str,
) -> Option<ChampSelect> {
    if !session["myTeam"].is_array() {
        return None;
    }
    let cell_id = num(&session["localPlayerCellId"]);
    let team = list(&session["myTeam"]);
    let me = team.iter().find(|member| num(&member["cellId"]) == cell_id);
    let timer = &session["timer"];
    let action = my_action(session, cell_id);

    let completed: Vec<&Value> = actions(session)
        .into_iter()
        .filter(|entry| entry["completed"] == true && num(&entry["championId"]) > 0)
        .collect();
    let of_type = |kind: ActionType| -> Vec<i64> {
        completed
            .iter()
            .filter(|entry| action_type(entry) == Some(kind))
            .map(|entry| num(&entry["championId"]))
            .collect()
    };
    let bans = of_type(ActionType::Ban);
    let taken: HashSet<i64> = bans
        .iter()
        .copied()
        .chain(of_type(ActionType::Pick))
        .collect();
    let allowed = match &action {
        Some(action) if action.kind == ActionType::Ban => ids(bannable),
        Some(_) => ids(pickable),
        None => Vec::new(),
    };

    Some(ChampSelect {
        timer_phase: text(&timer["phase"]),
        seconds_left: (num(&timer["adjustedTimeLeftInPhase"]) / 1000).max(0),
        my_action: action,
        my_team: team
            .iter()
            .map(|member| {
                let champion = num(&member["championId"]);
                TeamMember {
                    champion_id: if champion > 0 {
                        champion
                    } else {
                        num(&member["championPickIntent"])
                    },
                    position: text(&member["assignedPosition"]),
                    is_me: num(&member["cellId"]) == cell_id,
                }
            })
            .collect(),
        their_team: list(&session["theirTeam"])
            .into_iter()
            .map(|member| num(&member["championId"]))
            .collect(),
        bans,
        available_ids: allowed
            .into_iter()
            .filter(|id| !taken.contains(id))
            .collect(),
        my_spells: vec![
            me.map(|me| num(&me["spell1Id"])).unwrap_or(0),
            me.map(|me| num(&me["spell2Id"])).unwrap_or(0),
        ],
        recommended: Vec::new(),
        aram: map_aram(session, mode_name),
    })
}

const RUNE_PAGE_PERKS: usize = 9;

/// The client's suggested pages; only complete ones, since the phone saves them as they are.
pub fn map_recommended(body: &Value) -> Vec<RecommendedPage> {
    list(body)
        .into_iter()
        .map(|page| {
            let descriptor = text(&page["keystone"]["recommendationDescriptor"]);
            RecommendedPage {
                label: if descriptor.is_empty() {
                    text(&page["primaryRecommendationAttribute"])
                } else {
                    descriptor
                },
                primary_style_id: num(&page["primaryPerkStyleId"]),
                sub_style_id: num(&page["secondaryPerkStyleId"]),
                selected_perk_ids: list(&page["perks"])
                    .into_iter()
                    .map(|perk| num(&perk["id"]))
                    .collect(),
                spell_ids: ids(&page["summonerSpellIds"]),
            }
        })
        .filter(|page| {
            page.primary_style_id > 0
                && page.sub_style_id > 0
                && page.selected_perk_ids.len() == RUNE_PAGE_PERKS
                && page.selected_perk_ids.iter().all(|id| *id > 0)
        })
        .collect()
}

pub fn map_rune_pages(body: &Value) -> Vec<RunePage> {
    list(body)
        .into_iter()
        .map(|page| RunePage {
            id: num(&page["id"]),
            name: text(&page["name"]),
            primary_style_id: num(&page["primaryStyleId"]),
            sub_style_id: num(&page["subStyleId"]),
            selected_perk_ids: ids(&page["selectedPerkIds"]),
            current: page["current"] == true,
            editable: page["isEditable"] != false,
        })
        .collect()
}

/// Summoner's Rift, when the game's map can't be read.
const DEFAULT_MAP_ID: i64 = 11;

#[derive(Debug, Clone, PartialEq)]
struct Queue {
    map_id: i64,
    name: String,
}

fn read_queue(gameflow: &Value) -> Queue {
    let queue = &gameflow["gameData"]["queue"];
    let map_id = num(&queue["mapId"]);
    let description = text(&queue["description"]);
    Queue {
        map_id: if map_id > 0 { map_id } else { DEFAULT_MAP_ID },
        name: if description.is_empty() {
            text(&queue["shortName"])
        } else {
            description
        },
    }
}

/// What the reader remembers between ticks: answers that only change with the champion,
/// lane or queue, instead of asking the client every second.
#[derive(Default)]
pub struct StateReader {
    recommended: Option<(String, Vec<RecommendedPage>)>,
    queue: Option<Queue>,
}

impl StateReader {
    async fn recommended(
        &mut self,
        lcu: &Lcu,
        select: &ChampSelect,
        map_id: i64,
    ) -> Vec<RecommendedPage> {
        let Some(me) = select.my_team.iter().find(|member| member.is_me) else {
            return Vec::new();
        };
        if me.champion_id == 0 {
            return Vec::new();
        }
        // Blind and ARAM have no assigned lane; the client files those suggestions under NONE.
        let position = if me.position.is_empty() {
            "NONE"
        } else {
            me.position.as_str()
        };
        let key = format!("{}:{position}:{map_id}", me.champion_id);
        if let Some((cached_key, pages)) = &self.recommended
            && *cached_key == key
        {
            return pages.clone();
        }
        let path = format!(
            "/lol-perks/v1/recommended-pages/champion/{}/position/{position}/map/{map_id}",
            me.champion_id
        );
        let pages = map_recommended(&lcu.get(&path).await);
        self.recommended = Some((key, pages.clone()));
        pages
    }

    /// Errors when the client doesn't answer (closed or restarting).
    pub async fn read(
        &mut self,
        lcu: &Lcu,
        auto_accept: bool,
        rune_pages: &[RunePage],
    ) -> anyhow::Result<LolState> {
        let phase_response = lcu
            .request(
                reqwest::Method::GET,
                "/lol-gameflow/v1/gameflow-phase",
                None,
            )
            .await?;
        let phase = phase_response
            .body
            .as_str()
            .filter(|_| phase_response.status == 200)
            .unwrap_or("None")
            .to_owned();
        let ready_check = if phase == "ReadyCheck" {
            map_ready_check(&lcu.get("/lol-matchmaking/v1/ready-check").await)
        } else {
            None
        };

        let mut champ_select = None;
        if phase == "ChampSelect" {
            let gameflow_needed = self.queue.is_none();
            let (session, pickable, bannable, gameflow) = tokio::join!(
                lcu.get("/lol-champ-select/v1/session"),
                lcu.get("/lol-champ-select/v1/pickable-champion-ids"),
                lcu.get("/lol-champ-select/v1/bannable-champion-ids"),
                async {
                    if gameflow_needed {
                        lcu.get("/lol-gameflow/v1/session").await
                    } else {
                        Value::Null
                    }
                },
            );
            // Keep the queue only once the client answered with one; until then, ask again.
            let queue = match &self.queue {
                Some(queue) => queue.clone(),
                None => {
                    let queue = read_queue(&gameflow);
                    if !gameflow.is_null() {
                        self.queue = Some(queue.clone());
                    }
                    queue
                }
            };
            if let Some(mut select) = map_champ_select(&session, &pickable, &bannable, &queue.name)
            {
                select.recommended = self.recommended(lcu, &select, queue.map_id).await;
                champ_select = Some(select);
            }
        } else {
            self.recommended = None;
            self.queue = None;
        }

        Ok(LolState {
            client_open: true,
            phase,
            auto_accept,
            ready_check,
            champ_select,
            rune_pages: rune_pages.to_vec(),
        })
    }
}

pub async fn read_rune_pages(lcu: &Lcu) -> Vec<RunePage> {
    map_rune_pages(&lcu.get("/lol-perks/v1/pages").await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn offers_the_current_ban_without_champions_already_banned() {
        let session = json!({
            "localPlayerCellId": 0,
            "timer": { "phase": "BAN_PICK", "adjustedTimeLeftInPhase": 25_500 },
            "myTeam": [{ "cellId": 0, "championId": 0, "assignedPosition": "middle" }],
            "theirTeam": [],
            "actions": [
                [{ "id": 1, "actorCellId": 5, "type": "ban", "completed": true, "championId": 10 }],
                [{ "id": 2, "actorCellId": 0, "type": "ban", "completed": false, "isInProgress": true, "championId": 0 }],
                [{ "id": 3, "actorCellId": 0, "type": "pick", "completed": false, "isInProgress": false, "championId": 0 }],
            ],
        });

        let result = map_champ_select(&session, &json!([20]), &json!([10, 11]), "").unwrap();

        assert_eq!(
            result.my_action,
            Some(ChampSelectAction {
                id: 2,
                kind: ActionType::Ban,
                champion_id: 0,
                in_progress: true
            })
        );
        assert_eq!(result.available_ids, vec![11]);
        assert_eq!(result.seconds_left, 25);
        assert_eq!(result.aram, None);
    }

    #[test]
    fn reads_the_aram_bench_and_rerolls() {
        let session = json!({
            "localPlayerCellId": 1,
            "benchEnabled": true,
            "benchChampions": [{ "championId": 22 }, { "championId": 51 }],
            "rerollsRemaining": 2,
            "allowRerolling": true,
            "myTeam": [{ "cellId": 0, "championId": 17 }, { "cellId": 1, "championId": 103 }],
            "theirTeam": [{ "championId": 0 }],
            "actions": [],
        });

        let result = map_champ_select(&session, &json!([]), &json!([]), "ARAM: Caos").unwrap();

        assert_eq!(
            result.aram,
            Some(AramSelect {
                mode_name: "ARAM: Caos".into(),
                bench: vec![22, 51],
                rerolls_remaining: 2,
                can_reroll: true
            })
        );
        assert_eq!(result.my_action, None);
        assert_eq!(
            result.my_team[1],
            TeamMember {
                champion_id: 103,
                position: String::new(),
                is_me: true
            }
        );
    }

    #[test]
    fn reads_the_older_bench_list() {
        let session = json!({
            "localPlayerCellId": 0,
            "myTeam": [{ "cellId": 0 }],
            "benchEnabled": true,
            "benchChampionIds": [7, 0]
        });
        let select = map_champ_select(&session, &json!([]), &json!([]), "").unwrap();
        assert_eq!(select.aram.unwrap().bench, vec![7]);
    }

    #[test]
    fn keeps_only_complete_recommended_pages() {
        let perks: Vec<Value> = [8112, 8139, 8138, 8135, 8226, 8210, 5008, 5008, 5011]
            .iter()
            .map(|id| json!({ "id": id }))
            .collect();
        let body = json!([
            {
                "keystone": { "recommendationDescriptor": "Dano" },
                "primaryPerkStyleId": 8100,
                "secondaryPerkStyleId": 8200,
                "perks": perks,
                "summonerSpellIds": [4, 14]
            },
            { "primaryPerkStyleId": 8100, "secondaryPerkStyleId": 8200, "perks": [] },
        ]);
        let pages = map_recommended(&body);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].label, "Dano");
        assert_eq!(pages[0].spell_ids, vec![4, 14]);
    }
}
