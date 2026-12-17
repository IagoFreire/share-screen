//! `janja://transmit?room=...&guild=...` (deepLink.ts): "Compartilhar tela" in the Discord
//! Activity opening this app even when it is closed. Windows starts Janja with the link
//! on its command line, or the second copy hands it to the running one (`instance`).
//!
//! Any web page can fire this link, so it only ever opens the Transmitir dialog, and
//! both ids are checked against the shapes the relay uses before they go anywhere.

pub const SCHEME: &str = "janja";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransmitLink {
    pub room_id: String,
    pub guild_id: Option<String>,
}

/// Relay room ids: an Activity instance id, or a "voice:" live room.
fn is_room_id(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-'))
}

/// Discord snowflakes.
fn is_guild_id(text: &str) -> bool {
    (1..=20).contains(&text.len()) && text.chars().all(|c| c.is_ascii_digit())
}

/// The transmit request in `link`, or `None` when it isn't a valid one.
pub fn parse_transmit_link(link: &str) -> Option<TransmitLink> {
    let parsed = url::Url::parse(link).ok()?;
    if parsed.scheme() != SCHEME || parsed.host_str() != Some("transmit") {
        return None;
    }
    let param = |name: &str| {
        parsed
            .query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    let room_id = param("room").filter(|room| is_room_id(room))?;
    let guild_id = match param("guild") {
        Some(guild) if is_guild_id(&guild) => Some(guild),
        Some(_) => return None,
        None => None,
    };
    Some(TransmitLink { room_id, guild_id })
}

/// The transmit request among a launch's arguments (Windows passes the link as one).
pub fn find_transmit_link<S: AsRef<str>>(args: &[S]) -> Option<TransmitLink> {
    let prefix = format!("{SCHEME}://");
    args.iter()
        .map(AsRef::as_ref)
        .filter(|arg| arg.to_ascii_lowercase().starts_with(&prefix))
        .find_map(parse_transmit_link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_room_and_a_guild() {
        assert_eq!(
            parse_transmit_link("janja://transmit?room=voice:abc_1-2&guild=123456789012345678"),
            Some(TransmitLink {
                room_id: "voice:abc_1-2".into(),
                guild_id: Some("123456789012345678".into()),
            })
        );
        assert_eq!(
            parse_transmit_link("janja://transmit?room=i-123"),
            Some(TransmitLink {
                room_id: "i-123".into(),
                guild_id: None,
            })
        );
    }

    #[test]
    fn refuses_other_links_and_odd_ids() {
        assert_eq!(parse_transmit_link("https://transmit?room=a"), None);
        assert_eq!(parse_transmit_link("janja://watch?room=a"), None);
        assert_eq!(parse_transmit_link("janja://transmit"), None);
        assert_eq!(parse_transmit_link("janja://transmit?room=a%20b"), None);
        assert_eq!(
            parse_transmit_link("janja://transmit?room=a&guild=x1"),
            None
        );
        let long = format!("janja://transmit?room={}", "a".repeat(129));
        assert_eq!(parse_transmit_link(&long), None);
        assert_eq!(parse_transmit_link("not a link"), None);
    }

    #[test]
    fn finds_the_link_among_the_arguments() {
        let args = ["C:\\Janja\\janja.exe", "--flag", "JANJA://transmit?room=r1"];
        assert_eq!(
            find_transmit_link(&args).map(|l| l.room_id),
            Some("r1".into())
        );
        assert_eq!(find_transmit_link(&["janja.exe"]), None);
    }
}
