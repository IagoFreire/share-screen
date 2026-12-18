//! A live's sound: every app except the ones left out, captured by the bundled
//! audio-helper (the same one the current app ships), stamped on the video's clock and
//! encoded to Opus. The helper hands each app's sound apart, so besides the full mix the
//! live makes the mixes viewers asked for without some apps (`mixes`).

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use super::clock::{now_100ns, to_ms};
use super::mixes::{Mixes, read_record};
use super::quality::AudioPreset;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;
/// The helper writes 10 ms blocks of interleaved f32 stereo.
pub(super) const BLOCK_FRAMES: usize = 480;
/// Opus packets of 20 ms: two blocks.
const PACKET_SAMPLES: usize = BLOCK_FRAMES * 2 * CHANNELS as usize;
const MAX_PACKET_BYTES: usize = 4000;
/// How far behind the speakers the helper's blocks arrive.
const HELPER_LATENCY_MS: f64 = 40.0;
const BLOCK_MS: f64 = 10.0;
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_GRACE: Duration = Duration::from_secs(1);
const MAX_STATUS_APPS: usize = 32;
const APP_STATES: [&str; 7] = [
    "ok", "covered", "quiet", "muted", "silent", "failed", "disabled",
];
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// One app playing sound, for the dialog's list.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioApp {
    pub exe: String,
    pub name: String,
    pub peak: f32,
}

pub struct EncodedAudio {
    pub data: Vec<u8>,
    pub time_ms: f64,
    /// Which mix it is (AudioVariant): 0 has every app.
    pub variant: u8,
}

pub enum AudioOutput {
    Packet(EncodedAudio),
    /// Which apps the helper captures, for admins (`presenter-audio-status`).
    Status(Value),
    /// The apps in the sound now, which viewers may mute (`presenter-audio-apps`).
    Apps(Vec<String>),
    /// The helper stopped on its own.
    Ended,
}

/// The helper next to janja.exe, or the one built in this repository.
pub fn helper_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let beside = exe.with_file_name("audio-helper.exe");
    if beside.is_file() {
        return Some(beside);
    }
    exe.ancestors()
        .map(|folder| folder.join("desktop/native/audio-helper/target/release/audio-helper.exe"))
        .find(|candidate| candidate.is_file())
}

fn command(helper: &PathBuf) -> Command {
    let mut command = Command::new(helper);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[derive(Deserialize)]
struct Session {
    exe: Option<String>,
    peak: Option<f32>,
}

/// `audio-helper sessions`' JSON, one entry per exe (loudest wins), sorted by name.
pub fn parse_apps(json: &str) -> Result<Vec<AudioApp>> {
    let sessions: Vec<Session> = serde_json::from_str(json)?;
    let mut apps: Vec<AudioApp> = Vec::new();
    for session in sessions {
        let Some(exe) = session.exe.filter(|exe| !exe.is_empty()) else {
            continue;
        };
        let peak = session.peak.unwrap_or(0.0);
        match apps
            .iter_mut()
            .find(|app| app.exe.eq_ignore_ascii_case(&exe))
        {
            Some(app) => app.peak = app.peak.max(peak),
            None => apps.push(AudioApp {
                name: strip_exe(&exe).to_owned(),
                exe,
                peak,
            }),
        }
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    Ok(apps)
}

fn strip_exe(exe: &str) -> &str {
    let cut = exe.len().saturating_sub(4);
    if exe.len() > 4 && exe[cut..].eq_ignore_ascii_case(".exe") {
        &exe[..cut]
    } else {
        exe
    }
}

/// Which apps play sound now, this app's own excluded.
pub fn list_apps(helper: &PathBuf) -> Result<Vec<AudioApp>> {
    let mut child = command(helper)
        .args(["sessions", "--exclude-pid", &std::process::id().to_string()])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .context("audio-helper")?;
    let mut stdout = child.stdout.take().context("audio-helper sem saída")?;
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut output = String::new();
        let read = stdout.read_to_string(&mut output).map(|_| output);
        let _ = done.send(read);
    });
    let output = match finished.recv_timeout(LIST_TIMEOUT) {
        Ok(read) => read?,
        Err(_) => {
            let _ = child.kill();
            bail!("audio-helper não respondeu");
        }
    };
    if !child.wait()?.success() {
        bail!("audio-helper sessions falhou");
    }
    parse_apps(&output)
}

/// A name the helper accepts: `something.exe`, no separators.
pub fn is_exe_name(value: &str) -> bool {
    let forbidden = ['\\', '/', ':', '*', '?', '"', '<', '>', '|', ','];
    (5..=104).contains(&value.len())
        && value.to_lowercase().ends_with(".exe")
        && !value.contains(forbidden)
        && !value.contains(['\n', '\r'])
}

/// The helper's `status {"apps":[…]}` stderr line, kept to known states.
pub fn parse_status(line: &str) -> Option<Value> {
    let parsed: Value = serde_json::from_str(line.strip_prefix("status ")?).ok()?;
    let apps: Vec<Value> = parsed["apps"]
        .as_array()?
        .iter()
        .filter_map(|app| {
            let exe = app["exe"].as_str()?;
            let state = app["state"]
                .as_str()
                .filter(|state| APP_STATES.contains(state))?;
            Some(json!({"exe": exe, "state": state}))
        })
        .take(MAX_STATUS_APPS)
        .collect();
    Some(json!({ "apps": apps }))
}

/// Stamps blocks on an even timeline (appAudio.ts): each block follows the last, unless
/// the real time stays more than 50 ms off for 300 ms, then it jumps.
#[derive(Default)]
pub struct Timeline {
    next: Option<f64>,
    off: Option<(f64, bool)>,
}

const RESYNC_THRESHOLD_MS: f64 = 50.0;
const RESYNC_AFTER_MS: f64 = 300.0;

impl Timeline {
    pub fn stamp(&mut self, estimated_ms: f64, block_ms: f64) -> f64 {
        let mut stamped = self.next.unwrap_or(estimated_ms);
        if let Some(next) = self.next {
            let off_by = estimated_ms - next;
            let late = off_by > 0.0;
            if off_by.abs() <= RESYNC_THRESHOLD_MS {
                self.off = None;
            } else {
                match self.off {
                    Some((since, was_late)) if was_late == late => {
                        if estimated_ms - since >= RESYNC_AFTER_MS {
                            stamped = estimated_ms;
                            self.off = None;
                        }
                    }
                    _ => self.off = Some((estimated_ms, late)),
                }
            }
        }
        self.next = Some(stamped + block_ms);
        stamped
    }
}

/// The mixes the relay asked for, handed to the encoding thread: (variant id, muted exes).
type VariantRequest = Arc<Mutex<Option<Vec<(u8, Vec<String>)>>>>;

/// The running helper; dropping it stops the sound.
pub struct AppAudio {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    variants: VariantRequest,
}

impl AppAudio {
    pub fn start(
        helper: &PathBuf,
        exclude: &[String],
        preset: &AudioPreset,
        out: Sender<AudioOutput>,
    ) -> Result<Self> {
        let mixes = Mixes::new(*preset, HELPER_LATENCY_MS)?;
        let mut arguments = vec![
            "capture".to_owned(),
            "--split".to_owned(),
            "--exclude-pid".to_owned(),
            std::process::id().to_string(),
        ];
        let exclude: Vec<&String> = exclude.iter().filter(|exe| is_exe_name(exe)).collect();
        if !exclude.is_empty() {
            arguments.push("--exclude".into());
            arguments.push(
                exclude
                    .iter()
                    .map(|exe| exe.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        let mut child = command(helper)
            .args(&arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("audio-helper")?;
        let stdout = child.stdout.take().context("audio-helper sem saída")?;
        let stderr = child.stderr.take().context("audio-helper sem status")?;
        let stdin = child.stdin.take();
        let status_out = out.clone();
        std::thread::Builder::new()
            .name("live-audio-status".into())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Some(status) = parse_status(line.trim_end()) {
                        let _ = status_out.send(AudioOutput::Status(status));
                    }
                }
            })?;
        let variants = VariantRequest::default();
        let requested = Arc::clone(&variants);
        std::thread::Builder::new()
            .name("live-audio".into())
            .spawn(move || encode_records(stdout, mixes, &requested, &out))?;
        Ok(Self {
            child: Arc::new(Mutex::new(child)),
            stdin,
            variants,
        })
    }

    /// The mixes viewers need now besides the full one (the relay's `audio-variants`).
    pub fn set_variants(&self, variants: Vec<(u8, Vec<String>)>) {
        if let Ok(mut request) = self.variants.lock() {
            *request = Some(variants);
        }
    }

    /// Takes these apps out of the mix (an admin's set-app-audio-disabled).
    pub fn set_disabled(&mut self, exes: &[String]) {
        let line = if exes.is_empty() {
            "disable\n".to_owned()
        } else {
            format!("disable {}\n", exes.join(","))
        };
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = stdin.write_all(line.as_bytes());
            let _ = stdin.flush();
        }
    }
}

impl Drop for AppAudio {
    fn drop(&mut self) {
        // Closing stdin is the helper's cue to stop; it gets a moment before the kill.
        drop(self.stdin.take());
        let child = self.child.clone();
        std::thread::spawn(move || {
            std::thread::sleep(STOP_GRACE);
            if let Ok(mut child) = child.lock()
                && matches!(child.try_wait(), Ok(None))
            {
                let _ = child.kill();
                let _ = child.wait();
            }
        });
    }
}

fn encode_records(
    stdout: impl Read,
    mut mixes: Mixes,
    requested: &VariantRequest,
    out: &Sender<AudioOutput>,
) {
    let mut stdout = std::io::BufReader::new(stdout);
    while let Ok(blocks) = read_record(&mut stdout) {
        if let Some(variants) = requested.lock().ok().and_then(|mut request| request.take()) {
            mixes.set_variants(&variants);
        }
        let (packets, apps) = mixes.block(&blocks);
        let outputs = apps
            .map(AudioOutput::Apps)
            .into_iter()
            .chain(packets.into_iter().map(AudioOutput::Packet));
        for output in outputs {
            if out.send(output).is_err() {
                return;
            }
        }
    }
    let _ = out.send(AudioOutput::Ended);
}

/// Opus for a live: the preset's bitrate and complexity, no DTX or FEC (as today).
pub(super) fn opus_encoder(preset: &AudioPreset) -> Result<opus::Encoder> {
    let mut encoder = opus::Encoder::new(
        SAMPLE_RATE,
        opus::Channels::Stereo,
        opus::Application::Audio,
    )
    .context("Opus")?;
    encoder.set_bitrate(opus::Bitrate::Bits(preset.bitrate_kbps as i32 * 1000))?;
    encoder.set_complexity(preset.complexity)?;
    encoder.set_dtx(false)?;
    encoder.set_inband_fec(false)?;
    Ok(encoder)
}

/// Turns 10 ms blocks into 20 ms Opus packets stamped on the video's clock.
pub(super) struct Packer {
    encoder: opus::Encoder,
    timeline: Timeline,
    /// How far behind the speakers the blocks arrive.
    latency_ms: f64,
    pcm: Vec<f32>,
    packet_time: f64,
    packet: Vec<u8>,
}

impl Packer {
    pub(super) fn new(encoder: opus::Encoder, latency_ms: f64) -> Self {
        Self {
            encoder,
            timeline: Timeline::default(),
            latency_ms,
            pcm: Vec::with_capacity(PACKET_SAMPLES),
            packet_time: 0.0,
            packet: vec![0u8; MAX_PACKET_BYTES],
        }
    }

    /// One 10 ms block of interleaved stereo; a packet every second block.
    pub(super) fn block(&mut self, samples: &[f32]) -> Option<EncodedAudio> {
        let stamped = self
            .timeline
            .stamp(to_ms(now_100ns()) - self.latency_ms, BLOCK_MS);
        if self.pcm.is_empty() {
            self.packet_time = stamped;
        }
        self.pcm.extend_from_slice(samples);
        if self.pcm.len() < PACKET_SAMPLES {
            return None;
        }
        let encoded = self.encoder.encode_float(&self.pcm, &mut self.packet);
        self.pcm.clear();
        encoded.ok().map(|size| EncodedAudio {
            data: self.packet[..size].to_vec(),
            time_ms: self.packet_time,
            variant: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_merge_by_exe_and_sort_by_name() {
        let apps = parse_apps(
            r#"[{"pid":1,"exe":"Spotify.exe","peak":0.1},{"pid":2,"exe":"chrome.exe","peak":0.3},
                {"pid":3,"exe":"spotify.exe","peak":0.5},{"pid":4,"exe":""}]"#,
        )
        .expect("parse");
        assert_eq!(
            apps,
            vec![
                AudioApp {
                    exe: "chrome.exe".into(),
                    name: "chrome".into(),
                    peak: 0.3
                },
                AudioApp {
                    exe: "Spotify.exe".into(),
                    name: "Spotify".into(),
                    peak: 0.5
                },
            ]
        );
    }

    #[test]
    fn only_plain_exe_names_reach_the_helper() {
        assert!(is_exe_name("discord.exe"));
        assert!(!is_exe_name("a,b.exe"));
        assert!(!is_exe_name("C:\\x.exe"));
        assert!(!is_exe_name("notes.txt"));
    }

    #[test]
    fn status_lines_keep_known_states() {
        let status = parse_status(
            r#"status {"apps":[{"exe":"a.exe","state":"ok"},{"exe":"b.exe","state":"weird"}]}"#,
        );
        assert_eq!(
            status,
            Some(json!({"apps": [{"exe": "a.exe", "state": "ok"}]}))
        );
        assert_eq!(parse_status("something else"), None);
    }

    #[test]
    fn the_timeline_stays_even_and_resyncs_only_after_a_while() {
        let mut timeline = Timeline::default();
        assert_eq!(timeline.stamp(1000.0, 10.0), 1000.0);
        // Jitter is ignored: blocks follow each other.
        assert_eq!(timeline.stamp(1013.0, 10.0), 1010.0);
        assert_eq!(timeline.stamp(1019.0, 10.0), 1020.0);
        // Far off, but not for long enough yet.
        assert_eq!(timeline.stamp(1200.0, 10.0), 1030.0);
        assert_eq!(timeline.stamp(1400.0, 10.0), 1040.0);
        // Off the same way for 300 ms: jump.
        assert_eq!(timeline.stamp(1500.0, 10.0), 1500.0);
        assert_eq!(timeline.stamp(1510.0, 10.0), 1510.0);
    }
}
