//! The relay's /ws protocol (shared/src/protocol.ts): rooms, broadcasts, frames.

pub mod frame;
pub mod presenter;
pub mod room;
pub mod voice;

use serde::Deserialize;

/// Where the user sits in Discord (`VoiceLocation`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceLocation {
    pub guild_id: String,
    pub guild_name: Option<String>,
    pub guild_icon_url: Option<String>,
    pub channel_id: String,
    pub channel_name: Option<String>,
}

/// One live anywhere the relay lets this user see (`ActiveBroadcast`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveBroadcast {
    /// A voice channel id, or a desktop voice room's live room ("voice:…").
    pub room_id: String,
    pub guild_id: Option<String>,
    pub guild_name: Option<String>,
    pub channel_name: Option<String>,
    pub slot: u8,
    pub presenter_id: Option<String>,
    pub presenter_name: Option<String>,
    #[serde(default)]
    pub viewer_count: u32,
}

/// How a broadcast's sound is encoded (`AudioParams`).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioParams {
    pub sample_rate: u32,
    pub channels: u8,
}

/// One broadcast in the room being watched (`StreamInfo`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamInfo {
    pub slot: u8,
    pub presenter_id: Option<String>,
    pub audio: Option<AudioParams>,
    /// Nobody but the presenter watches, so it sends nothing until someone picks it.
    #[serde(default)]
    pub paused: bool,
    /// An admin's extra loudness for everyone (1 = as sent).
    pub gain: Option<f32>,
    /// Simulcast versions on offer; absent for single-version senders (the browser tab).
    pub layers: Option<Vec<LayerInfo>>,
    /// The apps in a desktop live's sound, which each viewer may mute for themself;
    /// absent when the presenter can't make mixes without them.
    #[serde(default)]
    pub audio_apps: Option<Vec<String>>,
    /// The presenter (a Janja desktop live) takes remote-control requests.
    #[serde(default)]
    pub remote_control: bool,
}

/// One simulcast version of a broadcast; layer 0 is the best (`LayerInfo`).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct LayerInfo {
    pub layer: u8,
    pub height: u32,
    pub framerate: u32,
}

/// One person in the room, for the viewer list (`RoomViewer`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomViewer {
    pub user_id: Option<String>,
    pub name: Option<String>,
    /// The broadcast they receive; none when they watch nothing.
    pub slot: Option<u8>,
    /// Their Janja watches `slot`, whose presenter can hand them control.
    #[serde(default)]
    pub can_control: bool,
    /// They control the PC of the presenter on `slot` now.
    #[serde(default)]
    pub in_control: bool,
}

/// What a desktop presenter's per-app audio captures (`AppAudioStatus`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AppAudioStatus {
    pub apps: Vec<AppAudio>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AppAudio {
    pub exe: String,
    /// ok, covered, quiet, muted, silent, failed or disabled (`AppAudioState`).
    pub state: String,
}

/// `VOICE_LIVE_ROOM_PREFIX` (shared/src/voice.ts): a desktop voice room's lives.
const VOICE_LIVE_ROOM_PREFIX: &str = "voice:";

/// Where an admin's player waits while they are in no call (`ADMIN_LOBBY_ROOM_ID`).
pub const ADMIN_LOBBY_ROOM_ID: &str = "lobby:admins";

/// The desktop voice room a live room belongs to, if it is one (`voiceRoomIdOfLive`).
pub fn voice_room_id_of_live(room_id: &str) -> Option<&str> {
    room_id
        .strip_prefix(VOICE_LIVE_ROOM_PREFIX)
        .filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_voice_room_lives_from_discord_channels() {
        assert_eq!(voice_room_id_of_live("voice:abc"), Some("abc"));
        assert_eq!(voice_room_id_of_live("voice:"), None);
        assert_eq!(voice_room_id_of_live("123456"), None);
    }

    #[test]
    fn reads_an_active_broadcast_from_the_relay() {
        let raw = r#"{"roomId":"1","guildId":"2","guildName":"G","channelName":"C",
            "slot":0,"presenterId":"9","presenterName":"Ana","viewerCount":3}"#;
        let broadcast: ActiveBroadcast = serde_json::from_str(raw).unwrap();
        assert_eq!(broadcast.presenter_name.as_deref(), Some("Ana"));
        assert_eq!(broadcast.viewer_count, 3);
    }
}
