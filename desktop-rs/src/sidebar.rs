//! What the sidebar shows (sidebarModel.ts): servers, and under each the voice channels
//! worth listing -- yours (always, so you can broadcast there even when nobody is live)
//! and any other channel with someone live in it. Which broadcasts arrive is the relay's
//! decision; this only groups and orders them, minus the desktop voice rooms' lives.

use std::cmp::Ordering;

use crate::relay::{ActiveBroadcast, VoiceLocation, voice_room_id_of_live};

const FALLBACK_SERVER_NAME: &str = "Servidor";
const FALLBACK_CHANNEL_NAME: &str = "Canal de voz";
const FALLBACK_PRESENTER_NAME: &str = "Alguém";

#[derive(Debug, Clone, PartialEq)]
pub struct Presenter {
    pub slot: u8,
    pub user_id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub channel_id: String,
    pub name: String,
    pub is_mine: bool,
    pub presenters: Vec<Presenter>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    /// `None` for broadcasts whose room never reported a guild.
    pub guild_id: Option<String>,
    pub name: String,
    pub icon_url: Option<String>,
    pub channels: Vec<Channel>,
}

impl Server {
    pub fn is_live(&self) -> bool {
        self.channels
            .iter()
            .any(|channel| !channel.presenters.is_empty())
    }
}

/// `localeCompare` closely enough for names: case-insensitive, then exact.
fn by_name(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

fn server_index(
    servers: &mut Vec<Server>,
    location: Option<&VoiceLocation>,
    guild_id: Option<&str>,
    name: Option<&str>,
) -> usize {
    if let Some(index) = servers
        .iter()
        .position(|server| server.guild_id.as_deref() == guild_id)
    {
        return index;
    }
    let mine = location.filter(|location| Some(location.guild_id.as_str()) == guild_id);
    let name = name
        .map(str::to_owned)
        .or_else(|| mine.and_then(|location| location.guild_name.clone()))
        .unwrap_or_else(|| FALLBACK_SERVER_NAME.to_owned());
    servers.push(Server {
        guild_id: guild_id.map(str::to_owned),
        name,
        icon_url: mine.and_then(|location| location.guild_icon_url.clone()),
        channels: Vec::new(),
    });
    servers.len() - 1
}

fn channel_index(
    server: &mut Server,
    location: Option<&VoiceLocation>,
    channel_id: &str,
    name: Option<&str>,
) -> usize {
    if let Some(index) = server
        .channels
        .iter()
        .position(|channel| channel.channel_id == channel_id)
    {
        return index;
    }
    server.channels.push(Channel {
        channel_id: channel_id.to_owned(),
        name: name.unwrap_or(FALLBACK_CHANNEL_NAME).to_owned(),
        is_mine: location.is_some_and(|location| location.channel_id == channel_id),
        presenters: Vec::new(),
    });
    server.channels.len() - 1
}

pub fn build(location: Option<&VoiceLocation>, broadcasts: &[ActiveBroadcast]) -> Vec<Server> {
    let mut servers = Vec::new();
    if let Some(here) = location {
        let server = server_index(
            &mut servers,
            location,
            Some(&here.guild_id),
            here.guild_name.as_deref(),
        );
        channel_index(
            &mut servers[server],
            location,
            &here.channel_id,
            here.channel_name.as_deref(),
        );
    }

    let discord_lives = broadcasts
        .iter()
        .filter(|broadcast| voice_room_id_of_live(&broadcast.room_id).is_none());
    for broadcast in discord_lives {
        let server = server_index(
            &mut servers,
            location,
            broadcast.guild_id.as_deref(),
            broadcast.guild_name.as_deref(),
        );
        let server = &mut servers[server];
        let channel = channel_index(
            server,
            location,
            &broadcast.room_id,
            broadcast.channel_name.as_deref(),
        );
        server.channels[channel].presenters.push(Presenter {
            slot: broadcast.slot,
            user_id: broadcast.presenter_id.clone(),
            name: broadcast
                .presenter_name
                .clone()
                .unwrap_or_else(|| FALLBACK_PRESENTER_NAME.to_owned()),
        });
    }

    for server in &mut servers {
        server.channels.sort_by(|a, b| {
            b.is_mine
                .cmp(&a.is_mine)
                .then_with(|| by_name(&a.name, &b.name))
        });
        for channel in &mut server.channels {
            channel.presenters.sort_by_key(|presenter| presenter.slot);
        }
    }
    let my_guild = location.map(|location| location.guild_id.as_str());
    let is_mine = |server: &Server| my_guild.is_some() && server.guild_id.as_deref() == my_guild;
    servers.sort_by(|a, b| {
        is_mine(b)
            .cmp(&is_mine(a))
            .then_with(|| by_name(&a.name, &b.name))
    });
    servers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> VoiceLocation {
        VoiceLocation {
            guild_id: "g1".into(),
            guild_name: Some("Zeta".into()),
            guild_icon_url: Some("https://cdn.discordapp.com/icons/g1/a.png".into()),
            channel_id: "c1".into(),
            channel_name: Some("Geral".into()),
        }
    }

    fn live(
        room: &str,
        guild: &str,
        guild_name: &str,
        channel: &str,
        slot: u8,
        name: &str,
    ) -> ActiveBroadcast {
        ActiveBroadcast {
            room_id: room.into(),
            guild_id: Some(guild.into()),
            guild_name: Some(guild_name.into()),
            channel_name: Some(channel.into()),
            slot,
            presenter_id: Some(format!("u-{name}")),
            presenter_name: Some(name.into()),
            viewer_count: 0,
        }
    }

    #[test]
    fn always_lists_your_own_channel_even_with_nobody_live() {
        let servers = build(Some(&here()), &[]);
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "Zeta");
        assert!(servers[0].icon_url.is_some());
        assert!(servers[0].channels[0].is_mine);
        assert!(!servers[0].is_live());
    }

    #[test]
    fn puts_your_server_and_channel_first_and_sorts_the_rest_by_name() {
        let lives = [
            live("c9", "g2", "Alfa", "Sala", 0, "Bia"),
            live("c3", "g1", "Zeta", "Aaa", 1, "Caio"),
            live("c3", "g1", "Zeta", "Aaa", 0, "Duda"),
        ];
        let servers = build(Some(&here()), &lives);
        assert_eq!(servers[0].name, "Zeta");
        assert_eq!(servers[1].name, "Alfa");
        let channels = &servers[0].channels;
        assert_eq!(channels[0].channel_id, "c1");
        assert_eq!(channels[1].channel_id, "c3");
        let names: Vec<_> = channels[1]
            .presenters
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, ["Duda", "Caio"]);
    }

    #[test]
    fn leaves_out_voice_room_lives_and_fills_missing_names() {
        let mut nameless = live("c5", "g3", "x", "x", 0, "x");
        nameless.guild_name = None;
        nameless.channel_name = None;
        nameless.presenter_name = None;
        let servers = build(None, &[live("voice:r1", "g2", "A", "B", 0, "C"), nameless]);
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "Servidor");
        assert_eq!(servers[0].channels[0].name, "Canal de voz");
        assert_eq!(servers[0].channels[0].presenters[0].name, "Alguém");
    }
}
