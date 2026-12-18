//! Which Discord voice channel the user is in, asked of the relay every 15 seconds and
//! whenever the window comes back into focus (voicePoller.ts): the bot has no live
//! gateway feed, so polling is how a channel switch gets noticed. A failed lookup is
//! asked again soon (2, 4, 8 s, then every 15 s), not a whole interval later: the first
//! one failing used to leave "Procurando seu canal…" up for 15 seconds or more.

use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::VoiceLocation;
use crate::server::{Server, VoiceLookup};

/// `VOICE_POLL_INTERVAL_MS`.
const POLL_INTERVAL: Duration = Duration::from_secs(15);
/// The wait after a first failed lookup; it doubles up to `POLL_INTERVAL`.
const FIRST_RETRY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
pub enum VoiceState {
    Unknown,
    InChannel(VoiceLocation),
    NotInVoice,
}

impl VoiceState {
    pub fn location(&self) -> Option<&VoiceLocation> {
        match self {
            Self::InChannel(location) => Some(location),
            Self::Unknown | Self::NotInVoice => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum VoiceEvent {
    /// Sent only when the state actually changes.
    Changed(VoiceState),
    SessionInvalid,
}

/// Stops polling when dropped.
pub struct VoicePoller {
    task: JoinHandle<()>,
    refresh: Arc<Notify>,
}

impl VoicePoller {
    /// Asks again now (the window regained focus).
    pub fn refresh(&self) {
        self.refresh.notify_one();
    }
}

impl Drop for VoicePoller {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The state a lookup leads to; `None` keeps the last one (a failed lookup).
pub fn state_after(lookup: &VoiceLookup) -> Option<VoiceState> {
    match lookup {
        VoiceLookup::Found(Some(location)) => Some(VoiceState::InChannel(location.clone())),
        VoiceLookup::Found(None) => Some(VoiceState::NotInVoice),
        VoiceLookup::SessionInvalid | VoiceLookup::Failed => None,
    }
}

/// How long to wait before asking again; `failures` counts failed lookups in a row,
/// this one included.
pub fn wait_after(lookup: &VoiceLookup, failures: u32) -> Duration {
    if *lookup != VoiceLookup::Failed || failures == 0 {
        return POLL_INTERVAL;
    }
    let doublings = failures.saturating_sub(1).min(8);
    FIRST_RETRY
        .saturating_mul(1 << doublings)
        .min(POLL_INTERVAL)
}

pub fn start(
    runtime: &Handle,
    server: Server,
    session: String,
    notify: Arc<dyn Fn(VoiceEvent) + Send + Sync>,
) -> VoicePoller {
    let refresh = Arc::new(Notify::new());
    let woken = refresh.clone();
    let task = runtime.spawn(async move {
        let mut last = VoiceState::Unknown;
        let mut failures = 0u32;
        // The window coming back into focus asks past the relay's short cache: the user
        // has most likely just joined a channel in Discord.
        let mut fresh = false;
        loop {
            let lookup = server.voice_lookup(&session, fresh).await;
            failures = if lookup == VoiceLookup::Failed {
                failures + 1
            } else {
                0
            };
            if lookup == VoiceLookup::SessionInvalid {
                notify(VoiceEvent::SessionInvalid);
                return;
            }
            if let Some(state) = state_after(&lookup)
                && state != last
            {
                last = state.clone();
                notify(VoiceEvent::Changed(state));
            }
            fresh = tokio::select! {
                _ = tokio::time::sleep(wait_after(&lookup, failures)) => false,
                _ = woken.notified() => true,
            };
        }
    });
    VoicePoller { task, refresh }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location() -> VoiceLocation {
        VoiceLocation {
            guild_id: "g".into(),
            guild_name: None,
            guild_icon_url: None,
            channel_id: "c".into(),
            channel_name: Some("Geral".into()),
        }
    }

    #[test]
    fn a_failed_lookup_keeps_the_last_channel() {
        assert_eq!(state_after(&VoiceLookup::Failed), None);
        assert_eq!(state_after(&VoiceLookup::SessionInvalid), None);
    }

    #[test]
    fn a_failed_lookup_is_asked_again_soon_then_backs_off() {
        let waits: Vec<u64> = (1..=6)
            .map(|failures| wait_after(&VoiceLookup::Failed, failures).as_secs())
            .collect();
        assert_eq!(waits, [2, 4, 8, 15, 15, 15]);
        assert_eq!(wait_after(&VoiceLookup::Failed, u32::MAX), POLL_INTERVAL);
    }

    #[test]
    fn an_answered_lookup_waits_the_whole_interval() {
        assert_eq!(wait_after(&VoiceLookup::Found(None), 0), POLL_INTERVAL);
        assert_eq!(
            wait_after(&VoiceLookup::Found(Some(location())), 0),
            POLL_INTERVAL
        );
    }

    #[test]
    fn a_lookup_says_in_or_out_of_voice() {
        assert_eq!(
            state_after(&VoiceLookup::Found(Some(location()))),
            Some(VoiceState::InChannel(location()))
        );
        assert_eq!(
            state_after(&VoiceLookup::Found(None)),
            Some(VoiceState::NotInVoice)
        );
    }
}
