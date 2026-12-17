//! What a presenter hears: the alerts a moderator plays at them (alertSounds.ts) and the
//! chime when someone opens their live (joinChime.ts).

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    PlaySoundW, SND_ASYNC, SND_FILENAME, SND_MEMORY, SND_NODEFAULT,
};
use windows::Win32::Media::Multimedia::mciSendStringW;
use windows::core::{HSTRING, PCWSTR};

/// The knock the current app plays, bundled into the executable.
const DOOR_KNOCK: &[u8] = include_bytes!("../../assets/DoorKnock.mp3");

/// Plays one of the alert sounds (`knock`, `usb-in`, `usb-out`); anything else knocks.
pub fn play_alert(sound: &str) {
    let device = match sound {
        "usb-in" => Some("Windows Hardware Insert.wav"),
        "usb-out" => Some("Windows Hardware Remove.wav"),
        _ => None,
    };
    match device.and_then(device_sound) {
        Some(path) => play_file(&path),
        None => play_knock(),
    }
}

/// Windows' own device sound, as this PC has it.
fn device_sound(file: &str) -> Option<String> {
    let root = std::env::var("SystemRoot").ok()?;
    let path = std::path::Path::new(&root).join("Media").join(file);
    path.is_file().then(|| path.to_string_lossy().into_owned())
}

fn play_file(path: &str) {
    // SAFETY: plays a file by name; the string lives through the call.
    unsafe {
        let _ = PlaySoundW(
            &HSTRING::from(path),
            None,
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

/// The urna's end-of-vote beep (votePoll.ts), at a fifth of its recorded loudness.
const URNA: &[u8] = include_bytes!("../../assets/urna.mp3");
/// MCI volume runs 0..=1000; the poll plays the urna at 0.2.
const URNA_VOLUME: u32 = 200;
const FULL_VOLUME: u32 = 1000;

fn play_knock() {
    play_mp3(DOOR_KNOCK, "knock", FULL_VOLUME);
}

pub fn play_urna() {
    play_mp3(URNA, "urna", URNA_VOLUME);
}

/// MP3 goes through MCI, on a thread of its own (it waits for the end, then closes).
fn play_mp3(bytes: &'static [u8], name: &'static str, volume: u32) {
    std::thread::spawn(move || {
        let path = std::env::temp_dir().join(format!("janja-rs-{name}.mp3"));
        if std::fs::write(&path, bytes).is_err() {
            return;
        }
        let alias = format!("janja_{name}_{}", std::process::id());
        let commands = [
            format!("open \"{}\" type mpegvideo alias {alias}", path.display()),
            format!("setaudio {alias} volume to {volume}"),
            format!("play {alias} wait"),
            format!("close {alias}"),
        ];
        for command in commands {
            // SAFETY: a plain MCI command string.
            unsafe { mciSendStringW(&HSTRING::from(command), None, None) };
        }
    });
}

const SAMPLE_RATE: u32 = 44_100;
const NOTES_HZ: [f64; 2] = [660.0, 990.0];
const NOTE_SECONDS: f64 = 0.11;
const PEAK_GAIN: f64 = 0.12;
const ATTACK_SECONDS: f64 = 0.015;
const SILENT_GAIN: f64 = 0.0001;

/// Two short sine notes, each fading out (playJoinChime), as a WAV in memory.
fn chime_wav() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let total = NOTE_SECONDS * (NOTES_HZ.len() as f64 - 1.0) + NOTE_SECONDS * 2.0;
        let count = (total * f64::from(SAMPLE_RATE)) as usize;
        let samples: Vec<i16> = (0..count)
            .map(|index| {
                let time = index as f64 / f64::from(SAMPLE_RATE);
                let value: f64 = NOTES_HZ
                    .iter()
                    .enumerate()
                    .map(|(note, hz)| note_sample(time - note as f64 * NOTE_SECONDS, *hz))
                    .sum();
                (value * f64::from(i16::MAX)) as i16
            })
            .collect();
        wav(&samples)
    })
}

fn note_sample(time: f64, hz: f64) -> f64 {
    if !(0.0..NOTE_SECONDS * 2.0).contains(&time) {
        return 0.0;
    }
    let decay_end = NOTE_SECONDS * 1.8;
    let gain = if time < ATTACK_SECONDS {
        PEAK_GAIN * time / ATTACK_SECONDS
    } else if time < decay_end {
        let progress = (time - ATTACK_SECONDS) / (decay_end - ATTACK_SECONDS);
        PEAK_GAIN * (SILENT_GAIN / PEAK_GAIN).powf(progress)
    } else {
        SILENT_GAIN
    };
    gain * (std::f64::consts::TAU * hz * time).sin()
}

/// A mono 16-bit PCM WAV.
fn wav(samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn play_chime() {
    let bytes = chime_wav();
    // SAFETY: the WAV is static, so it outlives the asynchronous playback.
    unsafe {
        let _ = PlaySoundW(
            PCWSTR(bytes.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

/// Chimes when the audience grows, at most every 1.5 s.
#[derive(Default)]
pub struct JoinChime {
    watchers: u32,
    last_played: Option<Instant>,
}

const MIN_INTERVAL: Duration = Duration::from_millis(1500);

impl JoinChime {
    /// Whether this audience change chimes (and records it).
    pub fn should_chime(&mut self, watchers: u32, now: Instant) -> bool {
        let joined = watchers > self.watchers;
        self.watchers = watchers;
        if !joined || self.last_played.is_some_and(|at| now - at < MIN_INTERVAL) {
            return false;
        }
        self.last_played = Some(now);
        true
    }

    pub fn on_audience(&mut self, watchers: u32) {
        if self.should_chime(watchers, Instant::now()) {
            play_chime();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chimes_when_someone_joins_but_not_too_often() {
        let start = Instant::now();
        let mut chime = JoinChime::default();
        assert!(chime.should_chime(1, start));
        assert!(!chime.should_chime(2, start + Duration::from_millis(500)));
        assert!(!chime.should_chime(1, start + Duration::from_secs(3)));
        assert!(chime.should_chime(2, start + Duration::from_secs(4)));
    }

    #[test]
    fn the_chime_is_a_valid_wav() {
        let wav = chime_wav();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert!(wav.len() > 44 + 1000);
    }
}
