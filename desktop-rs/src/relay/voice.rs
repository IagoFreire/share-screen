//! Which Discord voice channel the user is in, asked of the relay every 15 seconds and
//! whenever the window comes back into focus (voicePoller.ts): the bot has no live
//! gateway feed, so polling is how a channel switch gets noticed.

use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::VoiceLocation;
use crate::server::{Server, VoiceLookup};

/// `VOICE_POLL_INTERVAL_MS`.
const POLL_INTERVAL: Duration = Duration::from_secs(15);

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
        loop {
            let lookup = server.voice_lookup(&session).await;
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
            tokio::select! {
                _ = tokio::time::sleep(POLL_INTERVAL) => {}
                _ = woken.notified() => {}
            }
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
