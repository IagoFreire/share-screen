//! What the voice settings remember (voicePrefs.ts and voiceDevices.ts): microphone
//! volume and sensitivity, noise suppression, the devices, and each person's volume.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::level::{DEFAULT_SENSITIVITY_DB, LEVEL_FLOOR_DB};

/// Volumes go to 200 %.
pub const MAX_VOLUME: f32 = 2.0;

pub fn clamp_volume(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, MAX_VOLUME)
    } else {
        1.0
    }
}

pub fn clamp_sensitivity(db: f32) -> f32 {
    if db.is_finite() {
        db.round().clamp(LEVEL_FLOOR_DB, 0.0)
    } else {
        DEFAULT_SENSITIVITY_DB
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoicePrefs {
    pub input_gain: f32,
    pub sensitivity_db: f32,
    pub noise_suppression: bool,
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    /// Only the ones moved off 100 %.
    pub user_volumes: BTreeMap<String, f32>,
}

impl Default for VoicePrefs {
    fn default() -> Self {
        Self {
            input_gain: 1.0,
            sensitivity_db: DEFAULT_SENSITIVITY_DB,
            noise_suppression: true,
            input_device: None,
            output_device: None,
            user_volumes: BTreeMap::new(),
        }
    }
}

impl VoicePrefs {
    pub fn load(path: &Path) -> Self {
        let prefs: Self = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            input_gain: clamp_volume(prefs.input_gain),
            sensitivity_db: clamp_sensitivity(prefs.sensitivity_db),
            user_volumes: prefs
                .user_volumes
                .into_iter()
                .map(|(user, volume)| (user, clamp_volume(volume)))
                .collect(),
            ..prefs
        }
    }

    pub fn save(&self, path: &Path) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self)
            && let Err(error) = std::fs::write(path, bytes)
        {
            eprintln!("Could not save the voice settings: {error}");
        }
    }

    pub fn user_volume(&self, user_id: &str) -> f32 {
        self.user_volumes.get(user_id).copied().unwrap_or(1.0)
    }

    pub fn set_user_volume(&mut self, user_id: &str, volume: f32) {
        let volume = clamp_volume(volume);
        if volume == 1.0 {
            self.user_volumes.remove(user_id);
        } else {
            self.user_volumes.insert(user_id.to_owned(), volume);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_what_it_reads() {
        assert_eq!(clamp_volume(3.0), 2.0);
        assert_eq!(clamp_volume(f32::NAN), 1.0);
        assert_eq!(clamp_sensitivity(-90.4), -80.0);
        assert_eq!(clamp_sensitivity(-49.6), -50.0);
    }

    #[test]
    fn keeps_only_volumes_moved_off_100() {
        let mut prefs = VoicePrefs::default();
        prefs.set_user_volume("a", 1.5);
        prefs.set_user_volume("b", 1.0);
        assert_eq!(prefs.user_volume("a"), 1.5);
        assert_eq!(prefs.user_volume("b"), 1.0);
        assert_eq!(prefs.user_volumes.len(), 1);
    }

    #[test]
    fn saves_and_loads() {
        let path = std::env::temp_dir().join(format!("janja-voice-{}.json", std::process::id()));
        let mut prefs = VoicePrefs {
            sensitivity_db: -30.0,
            noise_suppression: false,
            ..VoicePrefs::default()
        };
        prefs.set_user_volume("a", 0.5);
        prefs.save(&path);
        assert_eq!(VoicePrefs::load(&path), prefs);
        let _ = std::fs::remove_file(path);
    }
}
