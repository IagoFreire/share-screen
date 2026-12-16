//! The LoL messages shared with the relay and the phone, as `shared/src/lol.ts` defines
//! them. Field names follow the TypeScript ones (camelCase on the wire).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunePage {
    pub id: i64,
    pub name: String,
    pub primary_style_id: i64,
    pub sub_style_id: i64,
    /// Keystone, 3 primary, 2 secondary and 3 stat shards, in that order.
    pub selected_perk_ids: Vec<i64>,
    pub current: bool,
    /// Riot's preset pages can be selected but not changed.
    pub editable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionType {
    Pick,
    Ban,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChampSelectAction {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: ActionType,
    /// Hovered champion, 0 when none yet.
    pub champion_id: i64,
    /// False while it isn't this player's turn.
    pub in_progress: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecommendedPage {
    pub label: String,
    pub primary_style_id: i64,
    pub sub_style_id: i64,
    pub selected_perk_ids: Vec<i64>,
    pub spell_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamMember {
    pub champion_id: i64,
    pub position: String,
    pub is_me: bool,
}

/// ARAM and its variants: the bench and the rerolls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AramSelect {
    pub mode_name: String,
    pub bench: Vec<i64>,
    pub rerolls_remaining: i64,
    pub can_reroll: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChampSelect {
    pub timer_phase: String,
    pub seconds_left: i64,
    pub my_action: Option<ChampSelectAction>,
    pub my_team: Vec<TeamMember>,
    pub their_team: Vec<i64>,
    pub bans: Vec<i64>,
    pub available_ids: Vec<i64>,
    pub my_spells: Vec<i64>,
    pub recommended: Vec<RecommendedPage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aram: Option<AramSelect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadyResponse {
    None,
    Accepted,
    Declined,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadyCheck {
    pub response: ReadyResponse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LolState {
    pub client_open: bool,
    pub phase: String,
    pub auto_accept: bool,
    pub ready_check: Option<ReadyCheck>,
    pub champ_select: Option<ChampSelect>,
    pub rune_pages: Vec<RunePage>,
}

impl LolState {
    /// The League client is closed.
    pub fn closed(auto_accept: bool) -> Self {
        Self {
            client_open: false,
            phase: "None".into(),
            auto_accept,
            ready_check: None,
            champ_select: None,
            rune_pages: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub game_name: String,
    pub tag_line: String,
    pub region: String,
    pub profile_icon_id: i64,
    pub level: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub game_id: i64,
    pub queue_id: i64,
    pub game_mode: String,
    pub started_at: i64,
    pub duration_seconds: i64,
    pub win: bool,
    pub remake: bool,
    pub champion_id: i64,
    pub champ_level: i64,
    pub spell_ids: Vec<i64>,
    pub keystone_id: i64,
    pub sub_style_id: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub team_kills: i64,
    pub cs: i64,
    pub items: Vec<i64>,
    pub allies: Vec<i64>,
    pub enemies: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchHistory {
    pub account: Account,
    pub matches: Vec<Match>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunePageDraft {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub name: String,
    pub primary_style_id: i64,
    pub sub_style_id: i64,
    pub selected_perk_ids: Vec<i64>,
}

/// What the phone may ask for. Built by `commands::parse_command`, never deserialized
/// straight from the wire: every field is checked there.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Accept,
    Decline,
    SetAutoAccept(bool),
    ChampAction {
        action_id: i64,
        champion_id: i64,
        lock: bool,
    },
    SaveRunePage(RunePageDraft),
    SelectRunePage(i64),
    DeleteRunePage(i64),
    SetSpells {
        spell1_id: i64,
        spell2_id: i64,
    },
    BenchSwap(i64),
    Reroll,
}

/// From this app to the relay's /lol socket.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ClientMessage<'a> {
    Hello {
        role: &'static str,
        session: &'a str,
    },
    State {
        state: &'a LolState,
    },
    History {
        history: &'a MatchHistory,
    },
    Error {
        message: String,
    },
}
