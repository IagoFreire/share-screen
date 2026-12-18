//! What a live is sent at: the presets the Transmitir dialog offers (shared/constants.ts),
//! the simulcast versions under the chosen one, the encode size a source gets, and the
//! upload estimate the dialog shows.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Resolution {
    #[serde(rename = "480p")]
    P480,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "1080p")]
    P1080,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BitrateLevel {
    Balanced,
    High,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioQuality {
    Light,
    Normal,
    High,
}

pub const RESOLUTIONS: [Resolution; 3] = [Resolution::P480, Resolution::P720, Resolution::P1080];
pub const FRAMERATES: [u32; 2] = [30, 60];
pub const BITRATE_LEVELS: [(BitrateLevel, &str); 3] = [
    (BitrateLevel::Balanced, "Equilibrada"),
    (BitrateLevel::High, "Alta"),
    (BitrateLevel::Max, "Máxima"),
];

impl Resolution {
    pub fn label(self) -> &'static str {
        match self {
            Self::P480 => "480p",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
        }
    }

    fn size(self) -> (u32, u32) {
        match self {
            Self::P480 => (854, 480),
            Self::P720 => (1280, 720),
            Self::P1080 => (1920, 1080),
        }
    }

    fn bitrate_kbps(self, fps: u32) -> u32 {
        let high_fps = fps >= 60;
        match (self, high_fps) {
            (Self::P480, false) => 1200,
            (Self::P480, true) => 1800,
            (Self::P720, false) => 2500,
            (Self::P720, true) => 3500,
            (Self::P1080, false) => 4000,
            (Self::P1080, true) => 6000,
        }
    }
}

impl BitrateLevel {
    fn multiplier(self) -> f64 {
        match self {
            Self::Balanced => 1.0,
            Self::High => 1.5,
            Self::Max => 2.0,
        }
    }
}

/// Opus settings for each "Qualidade do som" choice.
#[derive(Clone, Copy)]
pub struct AudioPreset {
    pub bitrate_kbps: u32,
    pub complexity: i32,
    pub label: &'static str,
    pub hint: &'static str,
}

impl AudioQuality {
    pub const ALL: [Self; 3] = [Self::Light, Self::Normal, Self::High];

    pub fn preset(self) -> AudioPreset {
        match self {
            Self::Light => AudioPreset {
                bitrate_kbps: 64,
                complexity: 5,
                label: "Leve",
                hint: "menos internet e processador, bom para PC mais fraco",
            },
            Self::Normal => AudioPreset {
                bitrate_kbps: 96,
                complexity: 10,
                label: "Normal",
                hint: "bom para voz e jogo",
            },
            Self::High => AudioPreset {
                bitrate_kbps: 160,
                complexity: 10,
                label: "Alta",
                hint: "melhor para música",
            },
        }
    }
}

/// One version of the live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    /// false sends this version alone: no lighter simulcast layers.
    pub simulcast: bool,
    /// Potato: the GPU encoder, kept as cheap as it gets.
    pub low_power: bool,
}

/// "Modo Potato": 720p30, one version, little bitrate.
pub const POTATO: Preset = Preset {
    width: 1280,
    height: 720,
    fps: 30,
    bitrate_kbps: 1500,
    simulcast: false,
    low_power: true,
};
/// The sound Potato always sends.
pub const POTATO_AUDIO: AudioQuality = AudioQuality::Light;

pub fn preset(resolution: Resolution, fps: u32, level: BitrateLevel) -> Preset {
    let (width, height) = resolution.size();
    Preset {
        width,
        height,
        fps,
        bitrate_kbps: (f64::from(resolution.bitrate_kbps(fps)) * level.multiplier()).round() as u32,
        simulcast: true,
        low_power: false,
    }
}

/// The chosen version on top, then 720p30 and 480p30 at the balanced bitrate when lower.
pub fn plan_layers(top: Preset) -> Vec<Preset> {
    if !top.simulcast {
        return vec![top];
    }
    let lower = [(Resolution::P720, 30), (Resolution::P480, 30)]
        .into_iter()
        .map(|(resolution, fps)| preset(resolution, fps, BitrateLevel::Balanced))
        .filter(|layer| layer.height < top.height);
    std::iter::once(top).chain(lower).collect()
}

const LEVEL_51_MAX_FRAME_MACROBLOCKS: u32 = 36_864;
const LEVEL_51_MAX_MACROBLOCKS_PER_SECOND: u32 = 983_040;
const SHRINK_STEP: f64 = 0.98;

fn to_even(value: f64) -> u32 {
    ((value / 2.0).round() as u32 * 2).max(2)
}

fn macroblocks(width: u32, height: u32) -> u32 {
    width.div_ceil(16) * height.div_ceil(16)
}

/// The source's aspect kept, no taller than `max_height`, within H.264 level 5.1.
pub fn encode_size_for(source: (u32, u32), max_height: u32, fps: u32) -> (u32, u32) {
    let (source_width, source_height) = (f64::from(source.0.max(2)), f64::from(source.1.max(2)));
    let max_macroblocks =
        LEVEL_51_MAX_FRAME_MACROBLOCKS.min(LEVEL_51_MAX_MACROBLOCKS_PER_SECOND / fps.max(1));
    let level_scale = (f64::from(max_macroblocks) * 256.0 / (source_width * source_height)).sqrt();
    let mut scale = 1f64
        .min(f64::from(max_height) / source_height)
        .min(level_scale);
    loop {
        let size = (
            to_even(source_width * scale),
            to_even(source_height * scale),
        );
        if macroblocks(size.0, size.1) <= max_macroblocks {
            return size;
        }
        scale *= SHRINK_STEP;
    }
}

/// "~9,2 Mbps de upload · quem assiste escolhe entre 1080p60, 720p30 e 480p30".
pub fn upload_estimate(quality: Preset, audio_kbps: u32) -> String {
    let layers = plan_layers(quality);
    let total_kbps: u32 = layers.iter().map(|layer| layer.bitrate_kbps).sum::<u32>() + audio_kbps;
    let mbps = format_mbps(total_kbps);
    let versions: Vec<String> = layers
        .iter()
        .map(|layer| format!("{}p{}", layer.height, layer.fps))
        .collect();
    let choice = match versions.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            format!("quem assiste escolhe entre {} e {last}", rest.join(", "))
        }
        _ => format!(
            "uma versão só ({})",
            versions.first().map_or("", String::as_str)
        ),
    };
    format!("~{mbps} Mbps de upload · {choice}")
}

/// pt-BR, at most one decimal: 9.2 → "9,2", 6.0 → "6".
fn format_mbps(kbps: u32) -> String {
    let tenths = (f64::from(kbps) / 100.0).round() as u32;
    let (whole, decimal) = (tenths / 10, tenths % 10);
    let whole = whole.to_string();
    let grouped = group_thousands(&whole);
    if decimal == 0 {
        grouped
    } else {
        format!("{grouped},{decimal}")
    }
}

fn group_thousands(digits: &str) -> String {
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_follow_the_table_and_multipliers() {
        let top = preset(Resolution::P1080, 60, BitrateLevel::High);
        assert_eq!(
            (top.width, top.height, top.fps, top.bitrate_kbps),
            (1920, 1080, 60, 9000)
        );
        assert_eq!(
            preset(Resolution::P480, 30, BitrateLevel::Max).bitrate_kbps,
            2400
        );
    }

    #[test]
    fn layers_add_only_lower_balanced_versions() {
        let heights = |top| {
            plan_layers(top)
                .iter()
                .map(|l| l.height)
                .collect::<Vec<_>>()
        };
        let layers = plan_layers(preset(Resolution::P1080, 60, BitrateLevel::High));
        assert_eq!(
            layers.iter().map(|l| l.bitrate_kbps).collect::<Vec<_>>(),
            [9000, 2500, 1200]
        );
        assert_eq!(
            heights(preset(Resolution::P720, 30, BitrateLevel::Balanced)),
            [720, 480]
        );
        assert_eq!(
            heights(preset(Resolution::P480, 60, BitrateLevel::Balanced)),
            [480]
        );
        assert_eq!(plan_layers(POTATO), [POTATO]);
    }

    #[test]
    fn encode_size_keeps_aspect_and_level() {
        assert_eq!(encode_size_for((1920, 1080), 1080, 60), (1920, 1080));
        assert_eq!(encode_size_for((2560, 1440), 1080, 60), (1920, 1080));
        assert_eq!(encode_size_for((1920, 1080), 720, 30), (1280, 720));
        // An ultrawide at 60 fps has to fit 16384 macroblocks a frame.
        let (width, height) = encode_size_for((3440, 1440), 1080, 60);
        assert!(macroblocks(width, height) <= 16_384);
        assert!(width % 2 == 0 && height % 2 == 0);
        // A small window is never scaled up.
        assert_eq!(encode_size_for((801, 601), 1080, 60), (802, 602));
    }

    #[test]
    fn the_estimate_reads_like_the_current_app() {
        assert_eq!(
            upload_estimate(preset(Resolution::P1080, 60, BitrateLevel::Balanced), 160),
            "~9,9 Mbps de upload · quem assiste escolhe entre 1080p60, 720p30 e 480p30"
        );
        assert_eq!(
            upload_estimate(POTATO, 64),
            "~1,6 Mbps de upload · uma versão só (720p30)"
        );
        assert_eq!(
            upload_estimate(preset(Resolution::P720, 30, BitrateLevel::Balanced), 0),
            "~3,7 Mbps de upload · quem assiste escolhe entre 720p30 e 480p30"
        );
        assert_eq!(format_mbps(6000), "6");
    }
}
