//! Each live's sound as you left it: muted stays muted, a lowered volume stays lowered,
//! the next time you open that person's live. Kept on this PC by presenter, in
//! `live-audio.json`, so it outlives restarts too.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// At most this many presenters are remembered; the oldest choice goes first.
const MAX_REMEMBERED: usize = 64;

/// One live's volume (0 = muted) and the level unmuting goes back to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LiveAudio {
    pub volume: f32,
    pub before_mute: f32,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// Presenter id → their live's sound, oldest choice first.
    lives: Vec<(String, LiveAudio)>,
}

/// The sound of every live this viewer changed, shared by every player.
#[derive(Clone)]
pub struct LiveVolumes {
    lives: Arc<Mutex<Vec<(String, LiveAudio)>>>,
    path: PathBuf,
}

impl LiveVolumes {
    /// A missing or broken file remembers nothing: every live starts at full volume.
    pub fn load(path: PathBuf) -> Self {
        let saved: Saved = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let lives = saved
            .lives
            .into_iter()
            .filter(|(_, audio)| valid(audio))
            .collect();
        Self {
            lives: Arc::new(Mutex::new(lives)),
            path,
        }
    }

    pub fn get(&self, presenter_id: &str) -> Option<LiveAudio> {
        let lives = self.lives.lock().ok()?;
        lives
            .iter()
            .find(|(id, _)| id == presenter_id)
            .map(|(_, audio)| *audio)
    }

    /// Remembers `audio` for `presenter_id`'s live and saves the file.
    pub fn set(&self, presenter_id: &str, audio: LiveAudio) {
        if !valid(&audio) {
            return;
        }
        let snapshot = {
            let Ok(mut lives) = self.lives.lock() else {
                return;
            };
            if lives
                .iter()
                .any(|(id, kept)| id == presenter_id && *kept == audio)
            {
                return;
            }
            let next = remembered(&lives, presenter_id, audio);
            lives.clone_from(&next);
            next
        };
        let saved = serde_json::to_vec(&Saved { lives: snapshot })
            .map_err(anyhow::Error::from)
            .and_then(|bytes| std::fs::write(&self.path, bytes).map_err(anyhow::Error::from));
        if let Err(error) = saved {
            eprintln!("janja: não deu para lembrar o volume da live: {error:#}");
        }
    }
}

fn valid(audio: &LiveAudio) -> bool {
    audio.volume.is_finite()
        && audio.before_mute.is_finite()
        && audio.volume >= 0.0
        && audio.before_mute > 0.0
}

/// The list with `presenter_id`'s choice moved to the end, the oldest dropped past the cap.
fn remembered(
    lives: &[(String, LiveAudio)],
    presenter_id: &str,
    audio: LiveAudio,
) -> Vec<(String, LiveAudio)> {
    let mut next: Vec<(String, LiveAudio)> = lives
        .iter()
        .filter(|(id, _)| id != presenter_id)
        .cloned()
        .collect();
    next.push((presenter_id.to_owned(), audio));
    let extra = next.len().saturating_sub(MAX_REMEMBERED);
    next.split_off(extra)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MUTED: LiveAudio = LiveAudio {
        volume: 0.0,
        before_mute: 1.0,
    };
    const LOUD: LiveAudio = LiveAudio {
        volume: 1.0,
        before_mute: 1.0,
    };

    fn temp_file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("janja-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn a_muted_live_stays_muted_after_a_restart() {
        let path = temp_file("live-audio-restart.json");
        let volumes = LiveVolumes::load(path.clone());
        assert_eq!(volumes.get("ana"), None);
        let quiet = LiveAudio {
            volume: 0.0,
            before_mute: 0.4,
        };
        volumes.set("ana", quiet);
        assert_eq!(LiveVolumes::load(path.clone()).get("ana"), Some(quiet));
        assert_eq!(LiveVolumes::load(path.clone()).get("bia"), None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_broken_file_or_bad_numbers_remember_nothing() {
        let path = temp_file("live-audio-broken.json");
        std::fs::write(&path, b"{not json").expect("write");
        let volumes = LiveVolumes::load(path.clone());
        assert_eq!(volumes.get("ana"), None);
        volumes.set(
            "ana",
            LiveAudio {
                volume: f32::NAN,
                before_mute: 1.0,
            },
        );
        assert_eq!(volumes.get("ana"), None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn keeps_only_the_latest_choices() {
        let mut lives = Vec::new();
        for index in 0..MAX_REMEMBERED {
            lives = remembered(&lives, &format!("p{index}"), LOUD);
        }
        let next = remembered(&lives, "new", MUTED);
        assert_eq!(next.len(), MAX_REMEMBERED);
        assert_eq!(next[0].0, "p1");
        assert_eq!(next.last(), Some(&("new".to_owned(), MUTED)));

        // Choosing again moves it to the end instead of keeping two.
        let again = remembered(&next, "p1", MUTED);
        assert_eq!(again.len(), MAX_REMEMBERED);
        assert_eq!(again.last().map(|(id, _)| id.as_str()), Some("p1"));
    }
}
