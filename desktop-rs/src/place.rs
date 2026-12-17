//! Which relay room the app is in (livePlace.ts): the voice room you sit in inside the
//! app (when voice rooms are on), else your Discord voice channel, else -- for an admin
//! -- the lobby, from which every live can be opened. A voice room wins over a Discord
//! channel: sitting in one is something you just did in this app.

use crate::relay::ADMIN_LOBBY_ROOM_ID;
use crate::relay::voice::VoiceState;

const FALLBACK_CHANNEL_NAME: &str = "canal de voz";
const LOBBY_NAME: &str = "Lives ativas";
/// `VOICE_LIVE_ROOM_PREFIX`: a voice room's lives go to its own relay room.
const VOICE_LIVE_ROOM_PREFIX: &str = "voice:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    VoiceRoom,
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

/// The app's voice room you sit in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceRoomSeat<'a> {
    pub id: &'a str,
    pub name: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct PlaceInput<'a> {
    /// Your Discord voice channel.
    pub discord: &'a VoiceState,
    pub voice_room: Option<VoiceRoomSeat<'a>>,
    /// The voice socket can't say yet where you sit: connecting, or getting back into a room.
    pub voice_room_unsettled: bool,
}

pub fn voice_live_room_id(voice_room_id: &str) -> String {
    format!("{VOICE_LIVE_ROOM_PREFIX}{voice_room_id}")
}

/// Where "Transmitir" sends a live; the lobby never takes one.
pub fn transmit_place(input: &PlaceInput<'_>) -> Option<LivePlace> {
    if let Some(room) = input.voice_room {
        return Some(LivePlace {
            kind: PlaceKind::VoiceRoom,
            room_id: voice_live_room_id(room.id),
            guild_id: None,
            name: room.name.to_owned(),
        });
    }
    let location = input.discord.location()?;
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

/// Where the player connects. `current` is where it is now: it stays in a voice room
/// while the voice socket reconnects instead of bouncing out and back in. `may_be_admin`
/// is false once the relay said this user is not one.
pub fn player_place(
    input: &PlaceInput<'_>,
    current: Option<&LivePlace>,
    may_be_admin: bool,
) -> Option<LivePlace> {
    if input.voice_room_unsettled
        && let Some(current) = current.filter(|place| place.kind == PlaceKind::VoiceRoom)
    {
        return Some(current.clone());
    }
    if let Some(place) = transmit_place(input) {
        return Some(place);
    }
    // Not knowing your Discord channel yet isn't being in none: wait rather than flash the lobby.
    if *input.discord == VoiceState::Unknown || !may_be_admin {
        return None;
    }
    Some(LivePlace {
        kind: PlaceKind::Lobby,
        room_id: ADMIN_LOBBY_ROOM_ID.to_owned(),
        guild_id: None,
        name: LOBBY_NAME.to_owned(),
    })
}

/// Every relay room you are in right now, for noticing that you left the one you broadcast
/// to; `known` is false while either side can't tell yet.
pub fn whereabouts(input: &PlaceInput<'_>) -> (bool, Vec<String>) {
    let mut room_ids = Vec::new();
    if let Some(room) = input.voice_room {
        room_ids.push(voice_live_room_id(room.id));
    }
    if let Some(location) = input.discord.location() {
        room_ids.push(location.channel_id.clone());
    }
    let known = *input.discord != VoiceState::Unknown && !input.voice_room_unsettled;
    (known, room_ids)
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

    fn input<'a>(
        discord: &'a VoiceState,
        voice_room: Option<VoiceRoomSeat<'a>>,
        unsettled: bool,
    ) -> PlaceInput<'a> {
        PlaceInput {
            discord,
            voice_room,
            voice_room_unsettled: unsettled,
        }
    }

    const ROOM: VoiceRoomSeat<'static> = VoiceRoomSeat {
        id: "r1",
        name: "Resenha",
    };

    #[test]
    fn your_discord_channel_wins_over_the_lobby() {
        let discord = in_channel(Some("Geral"));
        let place = player_place(&input(&discord, None, false), None, true).unwrap();
        assert_eq!(place.kind, PlaceKind::Discord);
        assert_eq!(place.room_id, "c");
        assert_eq!(place.name, "Geral");
        let unnamed = in_channel(None);
        assert_eq!(
            transmit_place(&input(&unnamed, None, false)).unwrap().name,
            "canal de voz"
        );
    }

    #[test]
    fn a_voice_room_wins_over_discord() {
        let discord = in_channel(Some("Geral"));
        let place = transmit_place(&input(&discord, Some(ROOM), false)).unwrap();
        assert_eq!(place.kind, PlaceKind::VoiceRoom);
        assert_eq!(place.room_id, "voice:r1");
        assert_eq!(place.guild_id, None);
        assert_eq!(place.name, "Resenha");
    }

    #[test]
    fn reconnecting_keeps_the_player_in_the_voice_room() {
        let discord = in_channel(Some("Geral"));
        let current = transmit_place(&input(&discord, Some(ROOM), false)).unwrap();
        let kept = player_place(&input(&discord, None, true), Some(&current), true).unwrap();
        assert_eq!(kept, current);
        let settled = player_place(&input(&discord, None, false), Some(&current), true).unwrap();
        assert_eq!(settled.kind, PlaceKind::Discord);
    }

    #[test]
    fn out_of_voice_an_admin_waits_in_the_lobby() {
        let none = VoiceState::NotInVoice;
        let place = player_place(&input(&none, None, false), None, true).unwrap();
        assert_eq!(place.kind, PlaceKind::Lobby);
        assert_eq!(place.room_id, "lobby:admins");
        assert_eq!(player_place(&input(&none, None, false), None, false), None);
        let unknown = VoiceState::Unknown;
        assert_eq!(
            player_place(&input(&unknown, None, false), None, true),
            None
        );
        assert_eq!(transmit_place(&input(&none, None, false)), None);
    }

    #[test]
    fn whereabouts_lists_both_and_waits_for_both() {
        let discord = in_channel(None);
        let (known, rooms) = whereabouts(&input(&discord, Some(ROOM), false));
        assert!(known);
        assert_eq!(rooms, vec!["voice:r1".to_owned(), "c".to_owned()]);
        assert!(!whereabouts(&input(&discord, Some(ROOM), true)).0);
        assert!(!whereabouts(&input(&VoiceState::Unknown, None, false)).0);
    }
}
