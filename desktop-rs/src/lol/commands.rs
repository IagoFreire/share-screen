//! Turns a command from the phone into League client calls. The command arrives over the
//! network, so every field is checked here: only these fixed endpoints are reachable, with
//! nothing but validated numbers and a trimmed name ever interpolated or forwarded.

use reqwest::Method;
use serde_json::{Value, json};

use super::lcu::Lcu;
use super::types::{Command, RunePageDraft};

const RUNE_PAGE_PERKS: usize = 9;
const MAX_PAGE_NAME: usize = 40;
/// Larger ids can't round-trip through a JavaScript number on the phone's side.
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

fn id(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .filter(|id| (0..=MAX_SAFE_INTEGER).contains(id))
}

fn parse_draft(value: &Value) -> Option<RunePageDraft> {
    let name: String = value["name"]
        .as_str()?
        .trim()
        .chars()
        .take(MAX_PAGE_NAME)
        .collect();
    let perks = value["selectedPerkIds"].as_array()?;
    if name.is_empty() || perks.len() != RUNE_PAGE_PERKS {
        return None;
    }
    let draft_id = match &value["id"] {
        Value::Null => None,
        other => Some(id(other)?),
    };
    Some(RunePageDraft {
        id: draft_id,
        name,
        primary_style_id: id(&value["primaryStyleId"])?,
        sub_style_id: id(&value["subStyleId"])?,
        selected_perk_ids: perks.iter().map(id).collect::<Option<Vec<_>>>()?,
    })
}

/// A clean command, or None for anything unknown or malformed.
pub fn parse_command(value: &Value) -> Option<Command> {
    match value["kind"].as_str()? {
        "accept" => Some(Command::Accept),
        "decline" => Some(Command::Decline),
        "set-auto-accept" => value["enabled"].as_bool().map(Command::SetAutoAccept),
        "champ-action" => Some(Command::ChampAction {
            action_id: id(&value["actionId"])?,
            champion_id: id(&value["championId"])?,
            lock: value["lock"].as_bool()?,
        }),
        "save-rune-page" => parse_draft(&value["page"]).map(Command::SaveRunePage),
        "select-rune-page" => id(&value["id"]).map(Command::SelectRunePage),
        "delete-rune-page" => id(&value["id"]).map(Command::DeleteRunePage),
        "set-spells" => {
            let (spell1_id, spell2_id) = (id(&value["spell1Id"])?, id(&value["spell2Id"])?);
            (spell1_id != 0 && spell2_id != 0 && spell1_id != spell2_id).then_some(
                Command::SetSpells {
                    spell1_id,
                    spell2_id,
                },
            )
        }
        "bench-swap" => id(&value["championId"])
            .filter(|id| *id > 0)
            .map(Command::BenchSwap),
        "reroll" => Some(Command::Reroll),
        _ => None,
    }
}

async fn call(lcu: &Lcu, method: Method, path: &str, body: Option<Value>) -> anyhow::Result<()> {
    let response = lcu.request(method, path, body.as_ref()).await?;
    if (200..300).contains(&response.status) {
        return Ok(());
    }
    let detail = response.body["message"]
        .as_str()
        .filter(|message| !message.is_empty());
    anyhow::bail!(
        "{}",
        detail
            .map(str::to_owned)
            .unwrap_or_else(|| format!("HTTP {}", response.status))
    )
}

/// `SetAutoAccept` is the app's own setting, handled by the bridge before this.
pub async fn run_command(lcu: &Lcu, command: &Command) -> anyhow::Result<()> {
    match command {
        Command::Accept => {
            call(
                lcu,
                Method::POST,
                "/lol-matchmaking/v1/ready-check/accept",
                None,
            )
            .await
        }
        Command::Decline => {
            call(
                lcu,
                Method::POST,
                "/lol-matchmaking/v1/ready-check/decline",
                None,
            )
            .await
        }
        Command::SetAutoAccept(_) => Ok(()),
        Command::ChampAction {
            action_id,
            champion_id,
            lock,
        } => {
            let body = if *lock {
                json!({ "championId": champion_id, "completed": true })
            } else {
                json!({ "championId": champion_id })
            };
            call(
                lcu,
                Method::PATCH,
                &format!("/lol-champ-select/v1/session/actions/{action_id}"),
                Some(body),
            )
            .await
        }
        Command::SaveRunePage(page) => {
            let body = json!({
                "name": page.name,
                "primaryStyleId": page.primary_style_id,
                "subStyleId": page.sub_style_id,
                "selectedPerkIds": page.selected_perk_ids,
                "current": true,
            });
            match page.id {
                None => call(lcu, Method::POST, "/lol-perks/v1/pages", Some(body)).await,
                Some(page_id) => {
                    let mut body = body;
                    body["id"] = json!(page_id);
                    call(
                        lcu,
                        Method::PUT,
                        &format!("/lol-perks/v1/pages/{page_id}"),
                        Some(body),
                    )
                    .await
                }
            }
        }
        Command::SelectRunePage(page_id) => {
            call(
                lcu,
                Method::PUT,
                "/lol-perks/v1/currentpage",
                Some(json!(page_id)),
            )
            .await
        }
        Command::DeleteRunePage(page_id) => {
            call(
                lcu,
                Method::DELETE,
                &format!("/lol-perks/v1/pages/{page_id}"),
                None,
            )
            .await
        }
        Command::SetSpells {
            spell1_id,
            spell2_id,
        } => {
            let body = json!({ "spell1Id": spell1_id, "spell2Id": spell2_id });
            call(
                lcu,
                Method::PATCH,
                "/lol-champ-select/v1/session/my-selection",
                Some(body),
            )
            .await
        }
        Command::BenchSwap(champion_id) => {
            call(
                lcu,
                Method::POST,
                &format!("/lol-champ-select/v1/session/bench/swap/{champion_id}"),
                None,
            )
            .await
        }
        Command::Reroll => {
            call(
                lcu,
                Method::POST,
                "/lol-champ-select/v1/session/my-selection/reroll",
                None,
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_two_different_summoner_spells_and_nothing_else() {
        assert_eq!(
            parse_command(&json!({ "kind": "set-spells", "spell1Id": 4, "spell2Id": 14 })),
            Some(Command::SetSpells {
                spell1_id: 4,
                spell2_id: 14
            })
        );
        assert_eq!(
            parse_command(&json!({ "kind": "set-spells", "spell1Id": 4, "spell2Id": 4 })),
            None
        );
        assert_eq!(
            parse_command(&json!({ "kind": "set-spells", "spell1Id": 4, "spell2Id": "14" })),
            None
        );
    }

    #[test]
    fn refuses_an_id_that_could_change_the_request_path() {
        assert_eq!(
            parse_command(&json!({ "kind": "delete-rune-page", "id": "1/../x" })),
            None
        );
        assert_eq!(
            parse_command(
                &json!({ "kind": "champ-action", "actionId": -1, "championId": 1, "lock": true })
            ),
            None
        );
        assert_eq!(
            parse_command(&json!({ "kind": "request", "path": "/lol-store/v1" })),
            None
        );
        assert_eq!(
            parse_command(&json!({ "kind": "bench-swap", "championId": "22/../x" })),
            None
        );
    }

    #[test]
    fn accepts_a_bench_swap_and_a_reroll() {
        assert_eq!(
            parse_command(&json!({ "kind": "bench-swap", "championId": 22 })),
            Some(Command::BenchSwap(22))
        );
        assert_eq!(
            parse_command(&json!({ "kind": "bench-swap", "championId": 0 })),
            None
        );
        assert_eq!(
            parse_command(&json!({ "kind": "reroll", "extra": 1 })),
            Some(Command::Reroll)
        );
    }

    #[test]
    fn keeps_a_rune_page_only_when_complete() {
        let page = json!({ "name": "  Minha  ", "primaryStyleId": 8100, "subStyleId": 8200, "selectedPerkIds": [1,2,3,4,5,6,7,8,9] });
        let Some(Command::SaveRunePage(draft)) =
            parse_command(&json!({ "kind": "save-rune-page", "page": page }))
        else {
            panic!("expected a page");
        };
        assert_eq!(draft.name, "Minha");
        assert_eq!(draft.id, None);
        let short =
            json!({ "name": "x", "primaryStyleId": 1, "subStyleId": 2, "selectedPerkIds": [1] });
        assert_eq!(
            parse_command(&json!({ "kind": "save-rune-page", "page": short })),
            None
        );
    }
}
