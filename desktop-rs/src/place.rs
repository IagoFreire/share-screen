//! Which relay room the app is in (livePlace.ts): your Discord voice channel, else --
//! for an admin -- the lobby, from which every live can be opened. The app's own voice
//! rooms come with phase 5.

use crate::relay::ADMIN_LOBBY_ROOM_ID;
use crate::relay::voice::VoiceState;

const FALLBACK_CHANNEL_NAME: &str = "canal de voz";
const LOBBY_NAME: &str = "Lives ativas";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    Discord,
    Lobby,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LivePlace {
    pub kind: PlaceKind,
    /// The relay room.
    pub room_id: String,
    pub guild_id: Option<String>,
    pub name: String,
}

/// Where "Transmitir" sends a live; the lobby never takes one.
pub fn transmit_place(voice: &VoiceState) -> Option<LivePlace> {
    let location = voice.location()?;
    Some(LivePlace {
        kind: PlaceKind::Discord,
        room_id: location.channel_id.clone(),
        guild_id: Some(location.guild_id.clone()),
        name: location
            .channel_name
            .clone()
            .unwrap_or_else(|| FALLBACK_CHANNEL_NAME.to_owned()),
    })
}

/// Where the player connects. `may_be_admin` is false once the relay said this user is
/// not one: the lobby is only tried while it could still let them in.
pub fn player_place(voice: &VoiceState, may_be_admin: bool) -> Option<LivePlace> {
    if let Some(place) = transmit_place(voice) {
        return Some(place);
    }
    // Not knowing your Discord channel yet isn't being in none: wait rather than flash the lobby.
    if *voice == VoiceState::Unknown || !may_be_admin {
        return None;
    }
    Some(LivePlace {
        kind: PlaceKind::Lobby,
        room_id: ADMIN_LOBBY_ROOM_ID.to_owned(),
        guild_id: None,
        name: LOBBY_NAME.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::VoiceLocation;

    fn in_channel(name: Option<&str>) -> VoiceState {
        VoiceState::InChannel(VoiceLocation {
            guild_id: "g".into(),
            guild_name: None,
            guild_icon_url: None,
            channel_id: "c".into(),
            channel_name: name.map(str::to_owned),
        })
    }

    #[test]
    fn your_discord_channel_wins() {
        let place = player_place(&in_channel(Some("Geral")), true).unwrap();
        assert_eq!(place.kind, PlaceKind::Discord);
        assert_eq!(place.room_id, "c");
        assert_eq!(place.name, "Geral");
        assert_eq!(
            transmit_place(&in_channel(None)).unwrap().name,
            "canal de voz"
        );
    }

    #[test]
    fn out_of_voice_an_admin_waits_in_the_lobby() {
        let place = player_place(&VoiceState::NotInVoice, true).unwrap();
        assert_eq!(place.kind, PlaceKind::Lobby);
        assert_eq!(place.room_id, "lobby:admins");
        assert_eq!(player_place(&VoiceState::NotInVoice, false), None);
        assert_eq!(player_place(&VoiceState::Unknown, true), None);
        assert_eq!(transmit_place(&VoiceState::NotInVoice), None);
    }
}
