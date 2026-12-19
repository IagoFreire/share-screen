//! The viewer's remote-control state: handed control by whoever transmits, in control,
//! and the short notice when it starts or ends.

use std::time::{Duration, Instant};

use crate::remote::ControlState;
use crate::remote::capture::MoveThrottle;

/// How long "Você recebeu o controle" and the like stay on the video.
pub const NOTICE_FOR: Duration = Duration::from_secs(4);

pub const GIVEN: &str = "Você recebeu o controle do PC";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RemoteStatus {
    #[default]
    Idle,
    Active,
}

/// What whoever transmits picked in the viewer list, for the app to pass to the live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlChoice {
    Give { user_id: String, name: String },
    TakeBack,
}

#[derive(Default)]
pub struct RemoteSession {
    pub status: RemoteStatus,
    /// The live whose PC this viewer controls.
    slot: Option<u8>,
    /// The keyboard goes to the remote PC: the viewer clicked into the video.
    pub keyboard_focus: bool,
    pub throttle: MoveThrottle,
    notice: Option<(&'static str, Instant)>,
    /// "Dar controle" / "Tirar controle", until the app picks it up.
    pub choice: Option<ControlChoice>,
}

pub fn notice_for(reason: &str) -> &'static str {
    match reason {
        "unavailable" => "Controle remoto indisponível nesta live",
        _ => "O controle acabou",
    }
}

impl RemoteSession {
    /// Back to idle without a notice: the viewer let go, or left the live.
    pub fn reset(&mut self) {
        self.status = RemoteStatus::Idle;
        self.slot = None;
        self.keyboard_focus = false;
        self.throttle = MoveThrottle::default();
    }

    /// Control lasts only while watching that live (the relay ends it too).
    pub fn follow(&mut self, watching: Option<u8>) {
        if self.slot.is_some() && self.slot != watching {
            self.reset();
        }
    }

    /// News from the relay; `watching` is the live on screen, the only one control can be
    /// handed for.
    pub fn on_state(&mut self, slot: u8, state: &ControlState, watching: Option<u8>, now: Instant) {
        match state {
            ControlState::Active if watching == Some(slot) => {
                self.status = RemoteStatus::Active;
                self.slot = Some(slot);
                self.notice = Some((GIVEN, now));
            }
            ControlState::Ended(reason) if self.slot == Some(slot) => {
                self.reset();
                self.notice = Some((notice_for(reason), now));
            }
            _ => {}
        }
    }

    pub fn notice(&self, now: Instant) -> Option<&'static str> {
        self.notice
            .filter(|(_, since)| now.duration_since(*since) < NOTICE_FOR)
            .map(|(text, _)| text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_control_when_handed_it_and_says_when_it_ends() {
        let now = Instant::now();
        let mut remote = RemoteSession::default();
        remote.on_state(3, &ControlState::Active, Some(3), now);
        assert_eq!(remote.status, RemoteStatus::Active);
        assert_eq!(remote.notice(now), Some(GIVEN));
        remote.on_state(3, &ControlState::Ended("released".into()), Some(3), now);
        assert_eq!(remote.status, RemoteStatus::Idle);
        assert_eq!(remote.notice(now), Some("O controle acabou"));
        assert_eq!(remote.notice(now + NOTICE_FOR), None);
    }

    #[test]
    fn ignores_news_about_another_live() {
        let now = Instant::now();
        let mut remote = RemoteSession::default();
        remote.on_state(4, &ControlState::Active, Some(3), now);
        assert_eq!(remote.status, RemoteStatus::Idle);
        remote.on_state(3, &ControlState::Active, Some(3), now);
        remote.on_state(4, &ControlState::Ended("left".into()), Some(3), now);
        assert_eq!(remote.status, RemoteStatus::Active);
    }

    #[test]
    fn lets_go_when_the_viewer_changes_live() {
        let now = Instant::now();
        let mut remote = RemoteSession::default();
        remote.on_state(3, &ControlState::Active, Some(3), now);
        remote.follow(Some(4));
        assert_eq!(remote.status, RemoteStatus::Idle);
    }
}
