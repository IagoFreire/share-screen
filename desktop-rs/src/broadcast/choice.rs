//! What the Transmitir dialog remembers between lives (transmitModal.ts's localStorage):
//! the quality, Potato, whether the live has sound, its quality, and the apps left out.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::quality::{
    AudioQuality, BitrateLevel, POTATO, POTATO_AUDIO, Preset, Resolution, preset,
};

/// Discord's builds start out excluded: its call echoing into the live is why the list exists.
const DEFAULT_EXCLUDED_APPS: [&str; 3] = ["discord.exe", "discordptb.exe", "discordcanary.exe"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choice {
    pub resolution: Resolution,
    pub fps: u32,
    pub bitrate: BitrateLevel,
    pub potato: bool,
    pub audio: bool,
    pub audio_quality: AudioQuality,
    /// Lowercased executable names.
    pub excluded_apps: BTreeSet<String>,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            resolution: Resolution::P1080,
            fps: 60,
            bitrate: BitrateLevel::Balanced,
            potato: false,
            audio: true,
            audio_quality: AudioQuality::High,
            excluded_apps: DEFAULT_EXCLUDED_APPS
                .iter()
                .map(|exe| (*exe).to_owned())
                .collect(),
        }
    }
}

impl Choice {
    pub fn load(path: &Path) -> Self {
        let mut choice: Self = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if choice.fps != 30 && choice.fps != 60 {
            choice.fps = Self::default().fps;
        }
        choice
    }

    pub fn save(&self, path: &PathBuf) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self)
            && let Err(error) = std::fs::write(path, bytes)
        {
            eprintln!("Saving the live settings failed: {error}");
        }
    }

    pub fn quality(&self) -> Preset {
        if self.potato {
            POTATO
        } else {
            preset(self.resolution, self.fps, self.bitrate)
        }
    }

    /// What the sound encodes at: Potato pins the lightest without touching the saved pick.
    pub fn effective_audio_quality(&self) -> AudioQuality {
        if self.potato {
            POTATO_AUDIO
        } else {
            self.audio_quality
        }
    }

    pub fn is_excluded(&self, exe: &str) -> bool {
        self.excluded_apps.contains(&exe.to_lowercase())
    }

    pub fn toggle_app(&mut self, exe: &str) {
        let key = exe.to_lowercase();
        if !self.excluded_apps.remove(&key) {
            self.excluded_apps.insert(key);
        }
    }
}

/// Friendlier names for apps people are likely to see; others lose ".exe".
pub fn app_label(exe: &str) -> String {
    let known = match exe.to_lowercase().as_str() {
        "discord.exe" => "Discord",
        "discordptb.exe" => "Discord PTB",
        "discordcanary.exe" => "Discord Canary",
        "msedge.exe" => "Microsoft Edge",
        "chrome.exe" => "Google Chrome",
        "brave.exe" => "Brave",
        "firefox.exe" => "Firefox",
        "opera.exe" => "Opera",
        "spotify.exe" => "Spotify",
        "steam.exe" => "Steam",
        "shellexperiencehost.exe" => "Sons do Windows",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    let cut = exe.len().saturating_sub(4);
    if exe.len() > 4 && exe[cut..].eq_ignore_ascii_case(".exe") {
        exe[..cut].to_owned()
    } else {
        exe.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_current_app() {
        let choice = Choice::default();
        assert_eq!(
            choice.quality(),
            preset(Resolution::P1080, 60, BitrateLevel::Balanced)
        );
        assert!(choice.audio);
        assert!(choice.is_excluded("Discord.exe"));
        assert!(!choice.is_excluded("spotify.exe"));
    }

    #[test]
    fn potato_pins_quality_and_sound_but_keeps_the_saved_pick() {
        let choice = Choice {
            potato: true,
            audio_quality: AudioQuality::Normal,
            ..Choice::default()
        };
        assert_eq!(choice.quality(), POTATO);
        assert_eq!(choice.effective_audio_quality(), AudioQuality::Light);
        assert_eq!(choice.audio_quality, AudioQuality::Normal);
    }

    #[test]
    fn toggling_an_app_flips_it_case_insensitively() {
        let mut choice = Choice::default();
        choice.toggle_app("Spotify.exe");
        assert!(choice.is_excluded("spotify.exe"));
        choice.toggle_app("SPOTIFY.EXE");
        assert!(!choice.is_excluded("spotify.exe"));
    }

    #[test]
    fn a_saved_choice_reads_back_and_bad_files_fall_back() {
        let folder = std::env::temp_dir().join(format!("janja-choice-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let path = folder.join("broadcast.json");
        let choice = Choice {
            resolution: Resolution::P720,
            fps: 30,
            potato: true,
            ..Choice::default()
        };
        choice.save(&path);
        assert_eq!(Choice::load(&path), choice);
        std::fs::write(&path, b"{\"fps\": 45}").expect("write");
        assert_eq!(Choice::load(&path).fps, 60);
        std::fs::write(&path, b"not json").expect("write");
        assert_eq!(Choice::load(&path), Choice::default());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn apps_get_friendly_names() {
        assert_eq!(app_label("ShellExperienceHost.exe"), "Sons do Windows");
        assert_eq!(app_label("LEDKeeper2.exe"), "LEDKeeper2");
    }
}
