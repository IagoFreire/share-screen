//! "Sons": muting one app of a live only for yourself (ui/mutedAppsControl.ts). The
//! choice is kept on this PC by exe name, so Spotify stays muted in the next live too;
//! the relay hands this viewer a mix without those apps (`set-muted-apps`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::broadcast::audio::is_exe_name;

/// `MAX_MUTED_APPS`.
const MAX_MUTED: usize = 16;

/// Valid exe names, lower case, once each, sorted, at most `MAX_MUTED`.
pub fn normalize_muted<S: AsRef<str>>(names: &[S]) -> Vec<String> {
    let mut names: Vec<String> = names
        .iter()
        .map(AsRef::as_ref)
        .filter(|name| is_exe_name(name))
        .map(str::to_lowercase)
        .collect();
    names.sort();
    names.dedup();
    names.truncate(MAX_MUTED);
    names
}

/// The apps this viewer muted, remembered between runs.
#[derive(Clone)]
pub struct MutedApps {
    muted: Arc<Mutex<Vec<String>>>,
    path: PathBuf,
}

impl MutedApps {
    /// A missing or broken file starts hearing everything.
    pub fn load(path: PathBuf) -> Self {
        let saved: Vec<String> = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| serde_json::from_value(value["muted"].clone()).ok())
            .unwrap_or_default();
        Self {
            muted: Arc::new(Mutex::new(normalize_muted(&saved))),
            path,
        }
    }

    pub fn list(&self) -> Vec<String> {
        self.muted
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default()
    }

    /// Mutes or unmutes one app; returns the new list.
    pub fn set(&self, exe: &str, mute: bool) -> Vec<String> {
        let key = exe.to_lowercase();
        let mut next: Vec<String> = self.list().into_iter().filter(|n| *n != key).collect();
        if mute {
            next.push(key);
        }
        let next = normalize_muted(&next);
        if let Ok(mut list) = self.muted.lock() {
            list.clone_from(&next);
        }
        let saved = serde_json::to_vec(&json!({ "muted": next }))
            .map_err(anyhow::Error::from)
            .and_then(|bytes| std::fs::write(&self.path, bytes).map_err(anyhow::Error::from));
        if let Err(error) = saved {
            eprintln!("janja: não deu para lembrar os apps silenciados: {error:#}");
        }
        next
    }

    /// What the relay is told, after each join and each change.
    pub fn message(&self) -> Value {
        json!({"kind": "set-muted-apps", "exes": self.list()})
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MutedAppRow {
    pub exe: String,
    pub name: String,
    pub muted: bool,
}

pub fn muted_app_rows(apps: &[String], muted: &[String]) -> Vec<MutedAppRow> {
    let mut rows: Vec<MutedAppRow> = apps
        .iter()
        .map(|exe| MutedAppRow {
            exe: exe.clone(),
            name: super::admin::without_exe(exe).to_owned(),
            muted: muted.contains(&exe.to_lowercase()),
        })
        .collect();
    rows.sort_by_key(|row| row.name.to_lowercase());
    rows
}

pub fn muted_apps_button_label(rows: &[MutedAppRow]) -> String {
    match rows.iter().filter(|row| row.muted).count() {
        0 => "Sons".to_owned(),
        1 => "Sons · 1 mudo".to_owned(),
        off => format!("Sons · {off} mudos"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("janja-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn keeps_valid_exe_names_only_lower_case_once_sorted() {
        let names = ["Spotify.exe", "spotify.exe", "x", "C:/a.exe", "chrome.exe"];
        assert_eq!(normalize_muted(&names), vec!["chrome.exe", "spotify.exe"]);
    }

    #[test]
    fn remembers_the_choice_between_runs() {
        let path = temp_file("muted.json");
        let muted = MutedApps::load(path.clone());
        assert!(muted.list().is_empty());
        assert_eq!(muted.set("Spotify.exe", true), vec!["spotify.exe"]);
        assert_eq!(MutedApps::load(path.clone()).list(), vec!["spotify.exe"]);
        assert!(muted.set("spotify.exe", false).is_empty());
        assert!(MutedApps::load(path.clone()).list().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_broken_file_starts_hearing_everything() {
        let path = temp_file("broken.json");
        std::fs::write(&path, b"{oops").unwrap();
        assert!(MutedApps::load(path.clone()).list().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn shows_the_lives_apps_with_what_this_viewer_muted() {
        let apps = vec!["Spotify.exe".to_owned(), "chrome.exe".to_owned()];
        let rows = muted_app_rows(&apps, &["spotify.exe".to_owned()]);
        assert_eq!(rows[0].name, "chrome");
        assert!(!rows[0].muted);
        assert_eq!(rows[1].name, "Spotify");
        assert!(rows[1].muted);
        assert_eq!(muted_apps_button_label(&rows), "Sons · 1 mudo");
        assert_eq!(muted_apps_button_label(&muted_app_rows(&apps, &[])), "Sons");
    }
}
