//! One live from start to end (desktop/broadcast.ts with the presenter session): its own
//! presenter-only connection, the video and sound, and what the relay says about them.
//! "Live" means the relay accepted it; when the connection drops or the relay ends it,
//! the live ends and says why instead of looking live while nobody receives anything.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use super::audio::{AppAudio, AudioOutput, CHANNELS, SAMPLE_RATE, is_exe_name};
use super::capture::Target;
use super::gate::{Decision, Gate, high_water_bytes};
use super::quality::{AudioQuality, Preset, plan_layers};
use super::video::{Video, VideoOutput};
use crate::relay::frame::{Frame, FrameType, encode};
use crate::relay::presenter::{Joining, PresenterEvent, PresenterLink, open};

pub const DROPPED_MESSAGE: &str = "A conexão com o servidor caiu e a transmissão foi encerrada.";
const CAPTURE_FAILED: &str = "Não foi possível iniciar a captura dessa fonte.";

pub struct AudioChoice {
    /// None: the live goes without sound.
    pub helper: Option<PathBuf>,
    pub quality: AudioQuality,
    pub exclude: Vec<String>,
}

pub struct LiveRequest {
    pub target: Target,
    pub quality: Preset,
    pub audio: AudioChoice,
    pub joining: Joining,
}

/// What the screen hears about a running live.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveStatus {
    /// Without hidden admins, as the panel shows them.
    Audience {
        watchers: u32,
        video_watchers: u32,
    },
    Alert(String),
    /// Ended by the relay, the network or the source; `None` when nothing needs saying.
    Ended(Option<String>),
}

pub type Notify = Arc<dyn Fn(LiveStatus) + Send + Sync>;

enum Input {
    Relay(PresenterEvent),
    Video(VideoOutput),
    Audio(AudioOutput),
    Stop,
}

/// A running live; `stop` (or dropping it) ends it.
pub struct Live {
    input: Sender<Input>,
    thread: Option<JoinHandle<()>>,
}

impl Live {
    /// Connects, starts capturing and goes live; blocks, so call it off the UI thread.
    pub fn start(runtime: &Handle, request: LiveRequest, notify: Notify) -> Result<Self> {
        let (input, inputs) = channel();
        let (relay_events, relay_inputs) = channel();
        forward(relay_inputs, input.clone(), Input::Relay);
        let user_id = request.joining.user_id.clone();
        let link = runtime.block_on(open(request.joining, relay_events))?;
        let layers = plan_layers(request.quality);
        let (video_out, video_inputs) = channel();
        forward(video_inputs, input.clone(), Input::Video);
        let video = Video::start(request.target, layers.clone(), video_out)
            .map_err(|_| anyhow!(CAPTURE_FAILED))?;
        let (audio_out, audio_inputs) = channel();
        forward(audio_inputs, input.clone(), Input::Audio);
        let preset = request.audio.quality.preset();
        let audio = match &request.audio.helper {
            Some(helper) => Some(
                AppAudio::start(helper, &request.audio.exclude, &preset, audio_out)
                    .map_err(|_| anyhow!(CAPTURE_FAILED))?,
            ),
            None => None,
        };
        let total_bits = layers
            .iter()
            .map(|layer| u64::from(layer.bitrate_kbps))
            .sum::<u64>()
            * 1000
            + u64::from(preset.bitrate_kbps) * 1000;
        let session = Session {
            gates: layers
                .iter()
                .map(|_| Gate::new(high_water_bytes(total_bits)))
                .collect(),
            clocks: vec![0; layers.len()],
            simulcast: layers.len() > 1,
            layers,
            link,
            video,
            audio,
            slot: 0,
            audio_clock: 0,
            video_paused: false,
            audio_paused: false,
            layers_in_use: None,
            paused: Vec::new(),
            audio_status: None,
            disabled_apps: Vec::new(),
            notify,
        };
        session.announce(&user_id);
        let thread = std::thread::Builder::new()
            .name("live".into())
            .spawn(move || session.run(&inputs))?;
        Ok(Self {
            input,
            thread: Some(thread),
        })
    }

    pub fn stop(mut self) {
        self.end();
    }

    fn end(&mut self) {
        let _ = self.input.send(Input::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.end();
    }
}

/// Moves one source's messages into the live's single inbox.
fn forward<T: Send + 'static>(from: Receiver<T>, to: Sender<Input>, wrap: fn(T) -> Input) {
    std::thread::spawn(move || {
        while let Ok(message) = from.recv() {
            if to.send(wrap(message)).is_err() {
                return;
            }
        }
    });
}

struct Session {
    layers: Vec<Preset>,
    gates: Vec<Gate>,
    clocks: Vec<u32>,
    simulcast: bool,
    link: PresenterLink,
    video: Video,
    audio: Option<AppAudio>,
    slot: u8,
    audio_clock: u32,
    video_paused: bool,
    audio_paused: bool,
    layers_in_use: Option<Vec<usize>>,
    paused: Vec<bool>,
    audio_status: Option<Value>,
    disabled_apps: Vec<String>,
    notify: Notify,
}

/// Why the live loop ended.
enum End {
    Stopped,
    Ended(Option<String>),
}

impl Session {
    fn announcement(&self, user_id: &str) -> Value {
        let audio = self
            .audio
            .as_ref()
            .map(|_| json!({"sampleRate": SAMPLE_RATE, "channels": CHANNELS}));
        let mut message = json!({
            "kind": "start-presenting",
            "presenterId": user_id,
            "audio": audio,
        });
        if self.simulcast {
            message["layers"] = self
                .layers
                .iter()
                .enumerate()
                .map(|(layer, preset)| {
                    json!({"layer": layer, "height": preset.height, "framerate": preset.fps})
                })
                .collect();
        }
        message
    }

    fn run(mut self, inputs: &Receiver<Input>) {
        self.paused = vec![false; self.layers.len()];
        let end = loop {
            let Ok(input) = inputs.recv() else {
                break End::Stopped;
            };
            let outcome = match input {
                Input::Stop => Some(End::Stopped),
                Input::Relay(event) => self.on_relay(event),
                Input::Video(output) => self.on_video(output),
                Input::Audio(output) => {
                    self.on_audio(output);
                    None
                }
            };
            if let Some(end) = outcome {
                break end;
            }
        };
        // Dropping the link sends stop-presenting; video and sound stop with the session.
        if let End::Ended(message) = end {
            (self.notify)(LiveStatus::Ended(message));
        }
    }

    fn announce(&self, user_id: &str) {
        self.link.control(self.announcement(user_id));
    }

    fn on_relay(&mut self, event: PresenterEvent) -> Option<End> {
        match event {
            PresenterEvent::Started { slot } => {
                self.slot = slot;
                if let Some(status) = &self.audio_status {
                    self.link
                        .control(json!({"kind": "presenter-audio-status", "status": status}));
                }
            }
            PresenterEvent::KeyframeRequested { layer } => self.video.request_keyframe(layer),
            PresenterEvent::StopRequested => return Some(End::Ended(None)),
            PresenterEvent::Audience {
                watchers,
                video_watchers,
                shown_watchers,
                shown_video_watchers,
            } => {
                self.audio_paused = watchers == 0;
                self.video_paused = video_watchers == 0;
                self.apply_pauses();
                (self.notify)(LiveStatus::Audience {
                    watchers: shown_watchers,
                    video_watchers: shown_video_watchers,
                });
            }
            PresenterEvent::LayersInUse(layers) => {
                self.layers_in_use = Some(layers);
                self.apply_pauses();
            }
            PresenterEvent::Alert(sound) => (self.notify)(LiveStatus::Alert(sound)),
            PresenterEvent::AppAudioDisabled { exe, disabled } => {
                self.set_app_disabled(exe, disabled)
            }
            PresenterEvent::Error(message) => {
                return Some(End::Ended(Some(format!(
                    "A transmissão foi encerrada: {message}"
                ))));
            }
            PresenterEvent::Dropped => return Some(End::Ended(Some(DROPPED_MESSAGE.into()))),
        }
        None
    }

    fn apply_pauses(&mut self) {
        for index in 0..self.layers.len() {
            let unused = self
                .layers_in_use
                .as_ref()
                .is_some_and(|in_use| !in_use.contains(&index));
            let pause = self.video_paused || unused;
            if pause != self.paused[index] {
                self.paused[index] = pause;
                self.video.set_paused(index, pause);
            }
        }
    }

    /// Lives and dies with this live: a new one starts with every app back.
    fn set_app_disabled(&mut self, exe: String, disabled: bool) {
        let Some(audio) = self.audio.as_mut() else {
            return;
        };
        if !is_exe_name(&exe) {
            return;
        }
        self.disabled_apps
            .retain(|name| !name.eq_ignore_ascii_case(&exe));
        if disabled {
            self.disabled_apps.push(exe);
        }
        audio.set_disabled(&self.disabled_apps);
    }

    fn on_video(&mut self, output: VideoOutput) -> Option<End> {
        let frame = match output {
            VideoOutput::Frame(frame) => frame,
            VideoOutput::SourceClosed => return Some(End::Ended(None)),
            VideoOutput::Failed(reason) => {
                eprintln!("The live's video failed: {reason}");
                return Some(End::Ended(Some(
                    "A captura parou e a transmissão foi encerrada.".into(),
                )));
            }
        };
        let index = frame.layer;
        // Still in the encoder when the pause came.
        if self.paused.get(index).copied().unwrap_or(true) {
            return None;
        }
        match self.gates[index].admit(frame.keyframe, self.link.queued_bytes()) {
            Decision::Send => {}
            Decision::DropAndRequestKeyframe => {
                self.video.request_keyframe(Some(index));
                return None;
            }
            Decision::Congested | Decision::Drop => return None,
        }
        self.clocks[index] += 1;
        self.link.media(encode(&Frame {
            slot: self.slot,
            kind: FrameType::Video,
            timestamp: frame.time_ms,
            clock: self.clocks[index],
            key_frame: frame.keyframe,
            layer: if self.simulcast { index as u8 } else { 0 },
            payload: &frame.data,
        }));
        None
    }

    fn on_audio(&mut self, output: AudioOutput) {
        match output {
            AudioOutput::Packet(packet) => {
                if self.audio_paused {
                    return;
                }
                self.audio_clock += 1;
                self.link.media(encode(&Frame {
                    slot: self.slot,
                    kind: FrameType::Audio,
                    timestamp: packet.time_ms,
                    clock: self.audio_clock,
                    key_frame: false,
                    layer: 0,
                    payload: &packet.data,
                }));
            }
            AudioOutput::Status(status) => {
                self.link
                    .control(json!({"kind": "presenter-audio-status", "status": status}));
                self.audio_status = Some(status);
            }
            // The helper stopped: the live goes on without sound.
            AudioOutput::Ended => self.audio = None,
        }
    }
}
