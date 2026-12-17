//! The /voice socket's messages (shared/src/voice.ts). Audio travels as relay frames,
//! Opus mono 48 kHz, with `slot` the speaker's seat; control frames carry JSON.

use serde::Deserialize;
use serde_json::{Value, json};

pub const SAMPLE_RATE: u32 = 48_000;
pub const BITRATE_KBPS: i32 = 40;
pub const ROOM_NAME_MAX: usize = 40;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceMember {
    /// Seat in the room; the `slot` on that member's audio frames.
    pub slot: u8,
    pub user_id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub deafened: bool,
    /// Broadcasting a live to this room right now.
    #[serde(default)]
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VoiceRoomInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub members: Vec<VoiceMember>,
}

/// What the server says.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerMessage {
    Welcome {
        user_id: String,
        is_admin: bool,
    },
    Rooms {
        rooms: Vec<VoiceRoomInfo>,
        enabled: bool,
    },
    /// Where this connection sits now; `None` once out of every room.
    InRoom {
        room_id: Option<String>,
        slot: Option<u8>,
    },
    /// "Compartilhar tela" in the Discord Activity: open the transmit dialog there.
    OpenTransmit {
        room_id: String,
        guild_id: Option<String>,
    },
    Error {
        message: String,
        session_invalid: bool,
    },
}

pub fn interpret(message: &Value) -> Option<ServerMessage> {
    Some(match message["kind"].as_str()? {
        "welcome" => ServerMessage::Welcome {
            user_id: message["userId"].as_str()?.to_owned(),
            is_admin: message["isAdmin"].as_bool() == Some(true),
        },
        "rooms" => ServerMessage::Rooms {
            rooms: serde_json::from_value(message["rooms"].clone()).ok()?,
            enabled: message["enabled"].as_bool() != Some(false),
        },
        "in-room" => ServerMessage::InRoom {
            room_id: message["roomId"].as_str().map(str::to_owned),
            slot: message["slot"]
                .as_u64()
                .and_then(|slot| u8::try_from(slot).ok()),
        },
        "open-transmit" => ServerMessage::OpenTransmit {
            room_id: message["roomId"]
                .as_str()
                .filter(|id| !id.is_empty())?
                .to_owned(),
            guild_id: message["guildId"].as_str().map(str::to_owned),
        },
        "error" => ServerMessage::Error {
            message: message["message"].as_str().unwrap_or_default().to_owned(),
            session_invalid: message["code"].as_str() == Some("invalid-session"),
        },
        _ => return None,
    })
}

pub fn hello(session: &str, name: &str, avatar_url: Option<&str>) -> Value {
    json!({"kind": "hello", "session": session, "name": name, "avatarUrl": avatar_url})
}

pub fn create_room(name: &str) -> Value {
    let name: String = name.chars().take(ROOM_NAME_MAX).collect();
    json!({"kind": "create-room", "name": name})
}

pub fn join_room(room_id: &str) -> Value {
    json!({"kind": "join-room", "roomId": room_id})
}

pub fn leave_room() -> Value {
    json!({"kind": "leave-room"})
}

/// Muted on the wire while deafened too, as today.
pub fn set_state(muted: bool, deafened: bool) -> Value {
    json!({"kind": "set-state", "muted": muted || deafened, "deafened": deafened})
}

pub fn delete_room(room_id: &str) -> Value {
    json!({"kind": "delete-room", "roomId": room_id})
}

pub fn set_enabled(enabled: bool) -> Value {
    json!({"kind": "set-enabled", "enabled": enabled})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_room_list() {
        let message = json!({"kind": "rooms", "enabled": true, "rooms": [{"id": "r1", "name": "Sala",
            "members": [{"slot": 2, "userId": "9", "name": "Ana", "avatarUrl": null, "muted": true,
            "deafened": false, "live": true}]}]});
        let Some(ServerMessage::Rooms { rooms, enabled }) = interpret(&message) else {
            panic!("rooms");
        };
        assert!(enabled);
        assert_eq!(rooms[0].members[0].slot, 2);
        assert!(rooms[0].members[0].muted && rooms[0].members[0].live);
    }

    #[test]
    fn reads_the_seat_and_errors() {
        assert_eq!(
            interpret(&json!({"kind": "in-room", "roomId": null, "slot": null})),
            Some(ServerMessage::InRoom {
                room_id: None,
                slot: None
            })
        );
        assert_eq!(
            interpret(&json!({"kind": "error", "message": "x", "code": "invalid-session"})),
            Some(ServerMessage::Error {
                message: "x".into(),
                session_invalid: true
            })
        );
    }

    #[test]
    fn deafened_goes_out_muted_too() {
        assert_eq!(set_state(false, true)["muted"], true);
        assert_eq!(
            create_room(&"x".repeat(60))["name"].as_str().unwrap().len(),
            40
        );
    }
}
