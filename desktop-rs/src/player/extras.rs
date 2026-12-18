//! The player's controls beyond watching (watchView.ts with its ui/ modules): the
//! quality picker and "Estatísticas" for everyone, and for admins "assistir oculto", the
//! alert bell, ending a live, "Ganho", "Apps" and the list of who is in the room.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::Player;
use super::admin::{self, AppAudioRow, QualityChoice, StatsInput, ViewerEntry};
use super::muted::{self, MutedAppRow, MutedApps};
use super::video::Counters;
use crate::relay::room::RoomEvent;
use crate::relay::{AppAudioStatus, LayerInfo, RoomViewer};

/// The bell can't ring again for this long (`LOCKOUT_MS`): the sound lasts half a second.
const ALERT_LOCKOUT: Duration = Duration::from_secs(2);
/// "Ganho" moves are sent at most this often while dragging (`SEND_EVERY_MS`).
const GAIN_SEND_EVERY: Duration = Duration::from_millis(150);
/// The open list of who is in the room is asked for again this often.
const VIEWERS_POLL: Duration = Duration::from_secs(5);
const STATS_REFRESH: Duration = Duration::from_millis(500);

/// Where "assistir oculto" is remembered between runs (the Electron app keeps it in the
/// page's storage, which outlives restarts too).
#[derive(Clone)]
pub struct HiddenWatch {
    hidden: Arc<AtomicBool>,
    path: PathBuf,
}

impl HiddenWatch {
    pub fn load(path: PathBuf) -> Self {
        let hidden = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| value["hidden"].as_bool())
            .unwrap_or(false);
        Self {
            hidden: Arc::new(AtomicBool::new(hidden)),
            path,
        }
    }

    /// Shared with the connection, which sends it with every join.
    pub fn flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.hidden)
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden.load(Ordering::Relaxed)
    }

    fn set(&self, hidden: bool) {
        self.hidden.store(hidden, Ordering::Relaxed);
        let saved = serde_json::to_vec(&json!({ "hidden": hidden }))
            .map_err(anyhow::Error::from)
            .and_then(|bytes| std::fs::write(&self.path, bytes).map_err(anyhow::Error::from));
        if let Err(error) = saved {
            eprintln!("janja: não deu para lembrar o modo oculto: {error:#}");
        }
    }
}

pub struct Extras {
    layer_choice: QualityChoice,
    current_layer: u8,
    capture: Option<AppAudioStatus>,
    /// Clicked in "Apps", waiting for the presenter's next report to confirm.
    pending_apps: HashMap<String, bool>,
    /// None while the open list is loading.
    viewers: Option<Vec<RoomViewer>>,
    /// Set while the list is open: when it was last asked for.
    viewers_asked: Option<Instant>,
    alert_locked_until: Option<Instant>,
    /// "Ganho" while the admin drags it, and when it was last sent.
    gain_dragging: Option<u32>,
    gain_sent: Option<Instant>,
    hidden: HiddenWatch,
    /// The apps muted for this viewer only ("Sons").
    muted: MutedApps,
    stats: Option<StatsPanel>,
}

struct StatsPanel {
    lines: Vec<String>,
    at: Instant,
    counters: Option<Counters>,
}

impl Extras {
    pub fn new(hidden: HiddenWatch, muted: MutedApps) -> Self {
        Self {
            layer_choice: QualityChoice::Auto,
            current_layer: 0,
            capture: None,
            pending_apps: HashMap::new(),
            viewers: None,
            viewers_asked: None,
            alert_locked_until: None,
            gain_dragging: None,
            gain_sent: None,
            hidden,
            muted,
            stats: None,
        }
    }

    /// Another live: its apps and reports are not this one's.
    pub(super) fn live_changed(&mut self) {
        self.capture = None;
        self.pending_apps.clear();
        self.gain_dragging = None;
    }
}

impl Player {
    /// The parts of the room's news these controls follow.
    pub(super) fn extras_on_event(&mut self, event: &RoomEvent) -> Vec<Value> {
        match event {
            RoomEvent::Joined { .. } => {
                // A fresh connection starts on "auto"; a fixed choice is asked for again.
                self.extras.current_layer = 0;
                let mut messages = match self.extras.layer_choice {
                    QualityChoice::Auto => Vec::new(),
                    choice => vec![json!({"kind": "select-layer", "layer": choice.wire()})],
                };
                // And the apps muted here, so the new connection gets the right mix.
                if !self.extras.muted.list().is_empty() {
                    messages.push(self.extras.muted.message());
                }
                messages
            }
            RoomEvent::LayerChanged(layer) => {
                self.extras.current_layer = *layer;
                Vec::new()
            }
            RoomEvent::AudioStatus { slot, status } => {
                if self.watch.current().map(|s| s.slot) == Some(*slot) {
                    self.extras.capture = status.clone();
                    let rows = admin::app_audio_rows(status.as_ref());
                    // The report confirms a click once it shows the app as asked.
                    self.extras.pending_apps.retain(|exe, wanted| {
                        !rows
                            .iter()
                            .any(|row| row.exe.to_lowercase() == *exe && row.disabled == *wanted)
                    });
                }
                Vec::new()
            }
            RoomEvent::Viewers(viewers) => {
                if self.viewers_open() {
                    self.extras.viewers = Some(viewers.clone());
                }
                Vec::new()
            }
            // Someone came or went: ask now rather than on the next poll.
            RoomEvent::ViewerCount(_) if self.viewers_open() => {
                self.extras.viewers_asked = Some(Instant::now());
                vec![json!({"kind": "request-viewers"})]
            }
            _ => Vec::new(),
        }
    }

    // --- Quality (everyone) ---

    /// The versions on offer, when there is a choice (never for your own live).
    pub fn quality_layers(&self) -> Option<&[LayerInfo]> {
        if self.watch.is_self() {
            return None;
        }
        let layers = self.watch.current()?.layers.as_deref()?;
        (layers.len() >= 2).then_some(layers)
    }

    pub fn quality_choice(&self) -> QualityChoice {
        self.extras.layer_choice
    }

    pub fn current_layer(&self) -> u8 {
        self.extras.current_layer
    }

    pub fn select_quality(&mut self, choice: QualityChoice) {
        self.extras.layer_choice = choice;
        self.control
            .send(json!({"kind": "select-layer", "layer": choice.wire()}));
    }

    // --- Admin moderation ---

    /// Admin-only, and never for your own live.
    pub fn can_moderate(&self) -> bool {
        self.watch.is_admin && self.watch.is_watching() && !self.watch.is_self()
    }

    pub fn alert_locked(&self) -> bool {
        self.extras
            .alert_locked_until
            .is_some_and(|until| Instant::now() < until)
    }

    pub fn play_alert(&mut self, sound: &str) {
        let Some(slot) = self.watch.current().map(|s| s.slot) else {
            return;
        };
        if self.alert_locked() {
            return;
        }
        self.extras.alert_locked_until = Some(Instant::now() + ALERT_LOCKOUT);
        self.control
            .send(json!({"kind": "play-alert", "slot": slot, "sound": sound}));
    }

    /// One click, no confirmation, like the current app.
    pub fn end_stream(&mut self) {
        if let Some(slot) = self.watch.current().map(|s| s.slot) {
            self.control
                .send(json!({"kind": "request-stop-presenting", "slot": slot}));
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.extras.hidden.is_hidden()
    }

    pub fn toggle_hidden(&mut self) {
        let hidden = !self.is_hidden();
        self.extras.hidden.set(hidden);
        self.control
            .send(json!({"kind": "set-hidden", "hidden": hidden}));
    }

    // --- Ganho ---

    /// What the slider shows: the admin's drag, else what the relay says.
    pub fn gain_percent(&self) -> u32 {
        self.extras
            .gain_dragging
            .unwrap_or_else(|| admin::percent_from_gain(self.watch.current().and_then(|s| s.gain)))
    }

    /// `done`: the drag ended or a preset was clicked, so it is sent right away.
    pub fn set_gain_percent(&mut self, percent: u32, done: bool) {
        let percent = percent.min(admin::MAX_GAIN_PERCENT);
        self.extras.gain_dragging = (!done).then_some(percent);
        let due = done
            || self
                .extras
                .gain_sent
                .is_none_or(|at| at.elapsed() >= GAIN_SEND_EVERY);
        let Some(slot) = self.watch.current().map(|s| s.slot) else {
            return;
        };
        if due {
            self.extras.gain_sent = Some(Instant::now());
            let gain = admin::gain_from_percent(percent);
            self.control
                .send(json!({"kind": "set-stream-gain", "slot": slot, "gain": gain}));
        }
    }

    // --- Apps ---

    /// Only once the presenter's helper has reported (desktop lives).
    pub fn app_audio_rows(&self) -> Option<Vec<AppAudioRow>> {
        let capture = self.extras.capture.as_ref()?;
        Some(admin::app_audio_rows(Some(capture)))
    }

    /// Clicked and not yet confirmed: what it was asked to become.
    pub fn app_audio_pending(&self, exe: &str) -> Option<bool> {
        self.extras.pending_apps.get(&exe.to_lowercase()).copied()
    }

    pub fn set_app_audio_disabled(&mut self, exe: &str, disabled: bool) {
        let Some(slot) = self.watch.current().map(|s| s.slot) else {
            return;
        };
        self.extras
            .pending_apps
            .insert(exe.to_lowercase(), disabled);
        self.control.send(json!({
            "kind": "set-app-audio-disabled",
            "slot": slot,
            "exe": exe,
            "disabled": disabled,
        }));
    }

    // --- Sons (everyone) ---

    /// The watched live's apps, when it lets viewers mute them (never your own live).
    pub fn muted_app_rows(&self) -> Option<Vec<MutedAppRow>> {
        if self.watch.is_self() {
            return None;
        }
        let apps = self.watch.current()?.audio_apps.as_deref()?;
        Some(muted::muted_app_rows(apps, &self.extras.muted.list()))
    }

    pub fn set_app_muted(&mut self, exe: &str, mute: bool) {
        self.extras.muted.set(exe, mute);
        self.control.send(self.extras.muted.message());
    }

    // --- Na sala ---

    pub fn viewers_open(&self) -> bool {
        self.extras.viewers_asked.is_some()
    }

    pub fn open_viewers(&mut self) {
        self.extras.viewers = None;
        self.extras.viewers_asked = Some(Instant::now());
        self.control.send(json!({"kind": "request-viewers"}));
    }

    pub fn close_viewers(&mut self) {
        self.extras.viewers_asked = None;
        self.extras.viewers = None;
    }

    /// Asks again while the list is open (call every frame).
    pub fn poll_viewers(&mut self) {
        if let Some(asked) = self.extras.viewers_asked
            && asked.elapsed() >= VIEWERS_POLL
        {
            self.extras.viewers_asked = Some(Instant::now());
            self.control.send(json!({"kind": "request-viewers"}));
        }
    }

    /// None while loading.
    pub fn viewer_entries(&self) -> Option<Vec<ViewerEntry>> {
        let viewers = self.extras.viewers.as_ref()?;
        Some(admin::viewer_entries(
            viewers,
            &self.watch.streams,
            self.watch.selected,
            &self.watch.user_id,
        ))
    }

    // --- Estatísticas ---

    pub fn toggle_stats(&mut self) {
        self.extras.stats = match self.extras.stats {
            Some(_) => None,
            None => Some(StatsPanel {
                lines: Vec::new(),
                at: Instant::now(),
                counters: None,
            }),
        };
        self.refresh_stats();
    }

    fn refresh_stats(&mut self) {
        let now = Instant::now();
        let counters = self.video.as_ref().map(|video| video.counters());
        let earlier = self
            .extras
            .stats
            .as_ref()
            .and_then(|panel| Some((panel.counters?, panel.at)));
        let input = StatsInput {
            audio: self.audio.as_ref().and_then(|audio| audio.stats()),
            video: counters.map(|c| c.stats(earlier, now)),
            receiver: self.router.receiver_stats(),
            layer: self
                .watch
                .current()
                .and_then(|s| s.layers.as_ref())
                .map(|_| self.extras.current_layer),
            auto_layer: self.extras.layer_choice == QualityChoice::Auto,
            capture: self.extras.capture.as_ref().filter(|_| self.watch.is_admin),
        };
        let lines = admin::stats_lines(&input);
        if let Some(panel) = &mut self.extras.stats {
            panel.lines = lines;
            panel.at = now;
            panel.counters = counters;
        }
    }

    /// The panel's lines while it is shown, refreshed twice a second.
    pub fn stats_lines(&mut self) -> Option<&[String]> {
        let due = self
            .extras
            .stats
            .as_ref()
            .is_some_and(|panel| panel.at.elapsed() >= STATS_REFRESH);
        if due {
            self.refresh_stats();
        }
        self.extras
            .stats
            .as_ref()
            .map(|panel| panel.lines.as_slice())
    }
}
