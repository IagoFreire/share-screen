//! The words and numbers behind the player's extra controls, ported from the current
//! app's modules so both read the same: the quality picker (qualityMenu.ts), the admin's
//! "Ganho" (gainControl.ts), "Apps" (appAudioControl.ts), the alert bell (alertMenu.ts),
//! "Na sala" (viewersMenu.ts) and "Estatísticas" (statsOverlay.ts).

use crate::relay::{AppAudioStatus, LayerInfo, RoomViewer, StreamInfo};

// --- Quality ---

/// "Automático" (the relay picks from what the connection keeps up with) or one version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QualityChoice {
    #[default]
    Auto,
    Layer(u8),
}

impl QualityChoice {
    /// The `select-layer` message's `layer` field.
    pub fn wire(self) -> serde_json::Value {
        match self {
            Self::Auto => serde_json::json!("auto"),
            Self::Layer(layer) => serde_json::json!(layer),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QualityItem {
    pub choice: QualityChoice,
    pub label: String,
    pub detail: String,
    pub selected: bool,
}

fn describe(layer: Option<&LayerInfo>) -> String {
    layer.map_or_else(String::new, |l| format!("{}p{}", l.height, l.framerate))
}

fn layer_at(layers: &[LayerInfo], index: u8) -> Option<&LayerInfo> {
    layers.get(usize::from(index))
}

pub fn quality_button_label(layers: &[LayerInfo], choice: QualityChoice, current: u8) -> String {
    match choice {
        QualityChoice::Auto => {
            let height = layer_at(layers, current)
                .or(layers.first())
                .map_or_else(String::new, |l| l.height.to_string());
            format!("Auto · {height}p")
        }
        QualityChoice::Layer(layer) => describe(layer_at(layers, layer)),
    }
}

pub fn quality_items(layers: &[LayerInfo], choice: QualityChoice, current: u8) -> Vec<QualityItem> {
    let auto = QualityItem {
        choice: QualityChoice::Auto,
        label: "Automático".to_owned(),
        detail: describe(layer_at(layers, current)),
        selected: choice == QualityChoice::Auto,
    };
    let fixed = layers.iter().map(|layer| QualityItem {
        choice: QualityChoice::Layer(layer.layer),
        label: format!("{}p", layer.height),
        detail: format!("{} fps", layer.framerate),
        selected: choice == QualityChoice::Layer(layer.layer),
    });
    std::iter::once(auto).chain(fixed).collect()
}

// --- Ganho ---

/// `MAX_STREAM_GAIN` (10×), as a percentage.
pub const MAX_GAIN_PERCENT: u32 = 1000;
pub const GAIN_STEP_PERCENT: u32 = 10;
pub const GAIN_PRESETS: [u32; 4] = [100, 200, 400, 1000];

pub fn percent_from_gain(gain: Option<f32>) -> u32 {
    (gain.unwrap_or(1.0) * 100.0).round().max(0.0) as u32
}

pub fn gain_from_percent(percent: u32) -> f32 {
    percent.min(MAX_GAIN_PERCENT) as f32 / 100.0
}

pub fn gain_button_label(percent: u32) -> String {
    format!("Ganho {percent}%")
}

pub fn gain_preset_label(percent: u32) -> String {
    if percent == 100 {
        "Normal".to_owned()
    } else {
        format!("{percent}%")
    }
}

// --- Apps ---

#[derive(Debug, Clone, PartialEq)]
pub struct AppAudioRow {
    pub exe: String,
    pub name: String,
    /// An admin took it out of this live.
    pub disabled: bool,
}

pub(super) fn without_exe(exe: &str) -> &str {
    let cut = exe.len().saturating_sub(4);
    match exe.get(cut..) {
        Some(tail) if tail.eq_ignore_ascii_case(".exe") => &exe[..cut],
        _ => exe,
    }
}

pub fn app_audio_rows(status: Option<&AppAudioStatus>) -> Vec<AppAudioRow> {
    let Some(status) = status else {
        return Vec::new();
    };
    let mut rows: Vec<AppAudioRow> = status
        .apps
        .iter()
        .map(|app| AppAudioRow {
            exe: app.exe.clone(),
            name: without_exe(&app.exe).to_owned(),
            disabled: app.state == "disabled",
        })
        .collect();
    rows.sort_by_key(|row| row.name.to_lowercase());
    rows
}

pub fn app_audio_button_label(rows: &[AppAudioRow]) -> String {
    match rows.iter().filter(|row| row.disabled).count() {
        0 => "Apps".to_owned(),
        off => format!("Apps · {off} off"),
    }
}

// --- Alert ---

/// `ALERT_MENU_ITEMS`: what play-alert plays at the presenter.
pub const ALERT_ITEMS: [(&str, &str); 3] = [
    ("knock", "Bater na porta"),
    ("usb-in", "USB conectado"),
    ("usb-out", "USB desconectado"),
];

// --- Na sala ---

#[derive(Debug, Clone, PartialEq)]
pub struct ViewerEntry {
    pub name: String,
    pub initial: String,
    /// For the avatar color; none without an id (`avatarColor(null)`).
    pub color_seed: Option<String>,
    pub detail: &'static str,
    /// "Dar controle" / "Tirar controle", shown to whoever transmits the live they watch.
    pub control: Option<ControlOffer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlOffer {
    pub user_id: String,
    pub in_control: bool,
}

/// What this user, live on one of `streams`, can do about `viewer` controlling their PC.
fn control_offer(viewer: &RoomViewer, streams: &[StreamInfo], user_id: &str) -> Option<ControlOffer> {
    let id = viewer.user_id.as_deref().filter(|id| *id != user_id && !user_id.is_empty())?;
    if !(viewer.can_control || viewer.in_control) {
        return None;
    }
    let mine = streams.iter().any(|stream| {
        Some(stream.slot) == viewer.slot
            && stream.remote_control
            && stream.presenter_id.as_deref() == Some(user_id)
    });
    mine.then(|| ControlOffer { user_id: id.to_owned(), in_control: viewer.in_control })
}

/// `shortId`: the last four characters of an id.
pub fn short_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(4)..].iter().collect();
    format!("…{tail}")
}

fn activity(
    viewer: &RoomViewer,
    is_presenter: bool,
    streams: &[StreamInfo],
    selected: Option<u8>,
) -> &'static str {
    if is_presenter {
        return "Transmitindo";
    }
    if !streams
        .iter()
        .any(|stream| Some(stream.slot) == viewer.slot)
    {
        return "Não está assistindo";
    }
    if streams.len() < 2 {
        return "Assistindo";
    }
    if viewer.slot == selected {
        "Assistindo esta live"
    } else {
        "Assistindo outra live"
    }
}

/// Whoever is broadcasting first, everyone else in join order (`viewerEntries`).
pub fn viewer_entries(
    viewers: &[RoomViewer],
    streams: &[StreamInfo],
    selected: Option<u8>,
    user_id: &str,
) -> Vec<ViewerEntry> {
    let rows: Vec<(ViewerEntry, bool)> = viewers
        .iter()
        .map(|viewer| {
            let is_presenter = viewer.user_id.as_ref().is_some_and(|id| {
                streams
                    .iter()
                    .any(|stream| stream.presenter_id.as_ref() == Some(id))
            });
            let shown = match (&viewer.name, &viewer.user_id) {
                (Some(name), _) => name.clone(),
                (None, Some(id)) => short_id(id),
                (None, None) => "Anônimo".to_owned(),
            };
            let is_self = !user_id.is_empty() && viewer.user_id.as_deref() == Some(user_id);
            let initial = viewer
                .name
                .as_deref()
                .and_then(|name| name.trim().chars().next())
                .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect());
            let entry = ViewerEntry {
                name: if is_self {
                    format!("{shown} (você)")
                } else {
                    shown
                },
                initial,
                color_seed: viewer.user_id.clone(),
                detail: activity(viewer, is_presenter, streams, selected),
                control: control_offer(viewer, streams, user_id),
            };
            (entry, is_presenter)
        })
        .collect();
    let (presenters, others): (Vec<_>, Vec<_>) = rows.into_iter().partition(|(_, p)| *p);
    presenters
        .into_iter()
        .chain(others)
        .map(|(entry, _)| entry)
        .collect()
}

// --- Estatísticas ---

#[derive(Debug, Clone, Copy, Default)]
pub struct AudioStats {
    pub peak_db: f32,
    pub lead_ms: f32,
    pub underruns: u32,
    pub catch_ups: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct VideoStats {
    pub shown_fps: f32,
    pub received_fps: f32,
    pub buffered_chunks: u32,
    pub dropped_frames: u32,
    pub decode_lag_ms: f32,
    pub overloads: u32,
    pub catch_ups: u32,
    pub waiting_for_keyframe: bool,
    pub resolution: Option<(usize, usize)>,
    pub decoder_errors: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ReceiverStats {
    pub queue_delay_ms: Option<f32>,
    pub gaps: u32,
    pub congestion_reports: u32,
}

pub struct StatsInput<'a> {
    pub audio: Option<AudioStats>,
    pub video: Option<VideoStats>,
    pub receiver: ReceiverStats,
    /// Simulcast layer being received; none for a single-version broadcast.
    pub layer: Option<u8>,
    pub auto_layer: bool,
    /// Admins: what the presenter's per-app audio captures.
    pub capture: Option<&'a AppAudioStatus>,
}

/// Anything quieter than this is no sound at all, as far as anyone can hear.
const SILENCE_DB: f32 = -90.0;

fn decimal(value: f32, digits: usize) -> String {
    format!("{value:.digits$}").replace('.', ",")
}

fn capture_state(state: &str) -> &str {
    match state {
        "ok" => "✓",
        "covered" => "✓ (pelo processo pai)",
        "quiet" => "sem som agora",
        "muted" => "✗ toca, mas a captura sai muda",
        "silent" => "pai mudo, trocado pelos apps de dentro",
        "failed" => "✗ a captura falhou",
        "disabled" => "desligado por um admin",
        other => other,
    }
}

fn capture_line(capture: &AppAudioStatus) -> String {
    if capture.apps.is_empty() {
        return "Captura do apresentador: nenhum app com som".to_owned();
    }
    let apps: Vec<String> = capture
        .apps
        .iter()
        .map(|app| {
            let name = without_exe(&app.exe);
            if app.state == "ok" {
                format!("{name} ✓")
            } else {
                format!("{name}: {}", capture_state(&app.state))
            }
        })
        .collect();
    format!("Captura do apresentador: {}", apps.join(" · "))
}

fn audio_line(audio: Option<AudioStats>) -> String {
    let Some(audio) = audio else {
        return "Áudio: sem áudio".to_owned();
    };
    let level = if audio.peak_db > SILENCE_DB {
        format!("{} dB", audio.peak_db.round())
    } else {
        "silêncio".to_owned()
    };
    // This player never speeds sound up or down: it skips back to live instead.
    format!(
        "Áudio: nível {level} · folga {} ms · velocidade {}× · falhas {} · saltos ao vivo {}",
        audio.lead_ms.round(),
        decimal(1.0, 4),
        audio.underruns,
        audio.catch_ups
    )
}

fn video_lines(video: Option<VideoStats>) -> Vec<String> {
    let Some(video) = video else {
        return vec!["Vídeo: sem vídeo".to_owned()];
    };
    let waiting = if video.waiting_for_keyframe {
        " · aguardando keyframe"
    } else {
        ""
    };
    let resolution = video.resolution.map_or_else(
        || "sem imagem ainda".to_owned(),
        |(width, height)| format!("{width}×{height}"),
    );
    // Only the newest picture is ever kept, so the shown queue and the decoder's own
    // queue are always empty here.
    vec![
        format!(
            "Vídeo: {} fps na tela ({} recebidos) · fila 0 + {} no buffer · descartados {} · no decoder 0 ({} ms) · sobrecargas {} · alcances {}{waiting}",
            video.shown_fps.round(),
            video.received_fps.round(),
            video.buffered_chunks,
            video.dropped_frames,
            video.decode_lag_ms.round(),
            video.overloads,
            video.catch_ups,
        ),
        format!(
            "Decoder: {resolution} · automático · erros {}",
            video.decoder_errors
        ),
    ]
}

/// The panel's lines (`formatPlaybackStats`).
pub fn stats_lines(input: &StatsInput<'_>) -> Vec<String> {
    let delay = input
        .receiver
        .queue_delay_ms
        .map_or_else(|| "—".to_owned(), |ms| format!("{} ms", ms.round()));
    let network = format!(
        "Rede: atraso de fila {delay} · quadros perdidos {} · avisos de congestionamento {}",
        input.receiver.gaps, input.receiver.congestion_reports
    );
    let quality = match input.layer {
        None => "Qualidade: versão única".to_owned(),
        Some(layer) if input.auto_layer => format!("Qualidade: camada {layer} (automático)"),
        Some(layer) => format!("Qualidade: camada {layer}"),
    };
    let mut lines = vec![audio_line(input.audio)];
    lines.extend(video_lines(input.video));
    lines.push(network);
    lines.push(quality);
    lines.extend(input.capture.map(capture_line));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::AppAudio;

    fn layers() -> Vec<LayerInfo> {
        vec![
            LayerInfo {
                layer: 0,
                height: 1080,
                framerate: 60,
            },
            LayerInfo {
                layer: 1,
                height: 720,
                framerate: 30,
            },
        ]
    }

    fn stream(slot: u8, presenter: &str) -> StreamInfo {
        StreamInfo {
            slot,
            presenter_id: Some(presenter.to_owned()),
            audio: None,
            paused: false,
            gain: None,
            layers: None,
            audio_apps: None,
            remote_control: false,
        }
    }

    #[test]
    fn quality_reads_like_the_current_app() {
        let layers = layers();
        assert_eq!(
            quality_button_label(&layers, QualityChoice::Auto, 1),
            "Auto · 720p"
        );
        assert_eq!(
            quality_button_label(&layers, QualityChoice::Layer(0), 1),
            "1080p60"
        );
        let items = quality_items(&layers, QualityChoice::Layer(1), 0);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].label, "Automático");
        assert_eq!(items[0].detail, "1080p60");
        assert_eq!(items[2].label, "720p");
        assert_eq!(items[2].detail, "30 fps");
        assert!(items[2].selected && !items[0].selected);
    }

    #[test]
    fn gain_is_a_percentage_capped_at_1000() {
        assert_eq!(percent_from_gain(None), 100);
        assert_eq!(percent_from_gain(Some(2.5)), 250);
        assert_eq!(gain_from_percent(5000), 10.0);
        assert_eq!(gain_button_label(400), "Ganho 400%");
        assert_eq!(gain_preset_label(100), "Normal");
        assert_eq!(gain_preset_label(200), "200%");
    }

    #[test]
    fn app_rows_are_sorted_without_exe() {
        let status = AppAudioStatus {
            apps: vec![
                AppAudio {
                    exe: "Spotify.exe".to_owned(),
                    state: "disabled".to_owned(),
                },
                AppAudio {
                    exe: "chrome.EXE".to_owned(),
                    state: "ok".to_owned(),
                },
            ],
        };
        let rows = app_audio_rows(Some(&status));
        assert_eq!(rows[0].name, "chrome");
        assert_eq!(rows[1].name, "Spotify");
        assert!(rows[1].disabled);
        assert_eq!(app_audio_button_label(&rows), "Apps · 1 off");
        assert_eq!(app_audio_button_label(&rows[..1]), "Apps");
    }

    #[test]
    fn viewers_put_presenters_first() {
        let streams = vec![stream(0, "p"), stream(1, "q")];
        let viewers = vec![
            RoomViewer {
                user_id: Some("me".to_owned()),
                name: Some("iago".to_owned()),
                slot: Some(0),
                can_control: false,
                in_control: false,
            },
            RoomViewer {
                user_id: Some("12345678".to_owned()),
                name: None,
                slot: Some(1),
                can_control: false,
                in_control: false,
            },
            RoomViewer {
                user_id: Some("p".to_owned()),
                name: Some("ana".to_owned()),
                slot: None,
                can_control: false,
                in_control: false,
            },
            RoomViewer {
                user_id: None,
                name: None,
                slot: Some(7),
                can_control: false,
                in_control: false,
            },
        ];
        let entries = viewer_entries(&viewers, &streams, Some(0), "me");
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["ana", "iago (você)", "…5678", "Anônimo"]);
        assert_eq!(entries[0].detail, "Transmitindo");
        assert_eq!(entries[0].initial, "A");
        assert_eq!(entries[1].detail, "Assistindo esta live");
        assert_eq!(entries[2].detail, "Assistindo outra live");
        assert_eq!(entries[3].detail, "Não está assistindo");
        assert_eq!(entries[3].initial, "?");
    }

    #[test]
    fn offers_control_only_to_whoever_transmits_the_live_they_watch() {
        let mut mine = stream(0, "me");
        mine.remote_control = true;
        let mut other = stream(1, "q");
        other.remote_control = true;
        let streams = vec![mine, other];
        let viewer = |id: &str, slot: u8, can: bool, has: bool| RoomViewer {
            user_id: Some(id.to_owned()),
            name: None,
            slot: Some(slot),
            can_control: can,
            in_control: has,
        };
        let viewers = vec![
            viewer("ana", 0, true, false),
            viewer("bia", 0, true, true),
            viewer("web", 0, false, false),
            viewer("cai", 1, true, false),
        ];
        let offers: Vec<_> = viewer_entries(&viewers, &streams, Some(0), "me")
            .into_iter()
            .map(|entry| entry.control)
            .collect();
        assert_eq!(
            offers,
            [
                Some(ControlOffer { user_id: "ana".into(), in_control: false }),
                Some(ControlOffer { user_id: "bia".into(), in_control: true }),
                None,
                None,
            ]
        );
        let as_viewer = viewer_entries(&viewers, &streams, Some(0), "ana");
        assert!(as_viewer.iter().all(|entry| entry.control.is_none()));
    }

    #[test]
    fn stats_lines_match_the_overlay() {
        let lines = stats_lines(&StatsInput {
            audio: Some(AudioStats {
                peak_db: -12.4,
                lead_ms: 301.0,
                underruns: 2,
                catch_ups: 1,
            }),
            video: None,
            receiver: ReceiverStats::default(),
            layer: Some(1),
            auto_layer: true,
            capture: None,
        });
        assert_eq!(
            lines[0],
            "Áudio: nível -12 dB · folga 301 ms · velocidade 1,0000× · falhas 2 · saltos ao vivo 1"
        );
        assert_eq!(lines[1], "Vídeo: sem vídeo");
        assert_eq!(
            lines[2],
            "Rede: atraso de fila — · quadros perdidos 0 · avisos de congestionamento 0"
        );
        assert_eq!(lines[3], "Qualidade: camada 1 (automático)");
    }
}
