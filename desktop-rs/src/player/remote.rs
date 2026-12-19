//! The viewer's remote-control state: asking, waiting, in control, and the short notice
//! when it ends.

use std::time::{Duration, Instant};

use crate::remote::ControlState;
use crate::remote::capture::MoveThrottle;

/// How long "Pedido recusado" and the like stay on the video.
pub const NOTICE_FOR: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RemoteStatus {
    #[default]
    Idle,
    Pending,
    Active,
}

#[derive(Default)]
pub struct RemoteSession {
    pub status: RemoteStatus,
    /// The live asked about, so news about another one is ignored.
    slot: Option<u8>,
    /// The keyboard goes to the remote PC: the viewer clicked into the video.
    pub keyboard_focus: bool,
    pub throttle: MoveThrottle,
    notice: Option<(&'static str, Instant)>,
}

pub fn notice_for(reason: &str) -> &'static str {
    match reason {
        "denied" => "Pedido recusado",
        "busy" => "Já tem alguém controlando",
        "expired" => "Sem resposta ao pedido",
        "unavailable" => "Controle remoto indisponível nesta live",
        _ => "O controle acabou",
    }
}

impl RemoteSession {
    pub fn asked(&mut self, slot: u8) {
        self.status = RemoteStatus::Pending;
        self.slot = Some(slot);
        self.notice = None;
    }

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

    pub fn on_state(&mut self, slot: u8, state: &ControlState, now: Instant) {
        if self.slot != Some(slot) {
            return;
        }
        match state {
            ControlState::Pending => self.status = RemoteStatus::Pending,
            ControlState::Active => self.status = RemoteStatus::Active,
            ControlState::Ended(reason) => {
                self.reset();
                self.notice = Some((notice_for(reason), now));
            }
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
    fn follows_the_relay_and_says_why_it_ended() {
        let now = Instant::now();
        let mut remote = RemoteSession::default();
        remote.asked(3);
        assert_eq!(remote.status, RemoteStatus::Pending);
        remote.on_state(3, &ControlState::Active, now);
        assert_eq!(remote.status, RemoteStatus::Active);
        remote.on_state(3, &ControlState::Ended("denied".into()), now);
        assert_eq!(remote.status, RemoteStatus::Idle);
        assert_eq!(remote.notice(now), Some("Pedido recusado"));
        assert_eq!(remote.notice(now + NOTICE_FOR), None);
    }

    #[test]
    fn ignores_news_about_another_live() {
        let now = Instant::now();
        let mut remote = RemoteSession::default();
        remote.asked(3);
        remote.on_state(4, &ControlState::Active, now);
        assert_eq!(remote.status, RemoteStatus::Pending);
    }

    #[test]
    fn has_a_notice_for_every_reason() {
        assert_eq!(notice_for("busy"), "Já tem alguém controlando");
        assert_eq!(notice_for("expired"), "Sem resposta ao pedido");
        assert_eq!(notice_for("unavailable"), "Controle remoto indisponível nesta live");
        assert_eq!(notice_for("released"), "O controle acabou");
        assert_eq!(notice_for("left"), "O controle acabou");
    }
}
