//! One live from start to end (desktop/broadcast.ts with the presenter session): its own
//! presenter-only connection, the video and sound, and what the relay says about them.
//! "Live" means the relay accepted it; when the connection drops or the relay ends it,
//! the live ends and says why instead of looking live while nobody receives anything.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use super::audio::{AppAudio, AudioOutput, CHANNELS, SAMPLE_RATE, is_exe_name};
use super::capture::Target;
use super::gate::{Decision, Gate, high_water_bytes};
use super::quality::{AudioQuality, Preset, plan_layers};
use super::system_audio::SystemAudio;
use super::uplink::{BitrateController, PROBE_EVERY_MS, Probes, UplinkDelayWatch};
use super::video::{Video, VideoOutput};
use crate::relay::frame::{Frame, FrameType, encode};
use crate::relay::presenter::{Joining, PresenterEvent, PresenterLink, open};
use crate::remote::area::ScreenRect;
use crate::remote::injector::{Area, Injector};
use crate::remote::consent::Consent;
use crate::remote::panic_key::{self, PanicKey};
use crate::remote::ControlState;

pub const DROPPED_MESSAGE: &str = "A conexão com o servidor caiu e a transmissão foi encerrada.";
const CAPTURE_FAILED: &str = "Não foi possível iniciar a captura dessa fonte.";

/// Where a live's sound comes from.
pub enum AudioSource {
    /// Every app but the left-out ones, mixed by the audio-helper.
    Apps {
        helper: PathBuf,
        exclude: Vec<String>,
    },
    /// No helper on this PC: the whole computer's sound, Janja's own left out.
    System,
}

pub struct AudioChoice {
    /// None: the live goes without sound.
    pub source: Option<AudioSource>,
    pub quality: AudioQuality,
}

/// The running sound, from either source.
enum Sound {
    Apps(AppAudio),
    System(#[allow(dead_code)] SystemAudio),
}

impl Sound {
    fn set_disabled(&mut self, exes: &[String]) {
        if let Self::Apps(audio) = self {
            audio.set_disabled(exes);
        }
    }

    /// Only the per-app sound can leave apps out of a mix.
    fn makes_variants(&self) -> bool {
        matches!(self, Self::Apps(_))
    }

    fn set_variants(&self, variants: Vec<(u8, Vec<String>)>) {
        if let Self::Apps(audio) = self {
            audio.set_variants(variants);
        }
    }
}

/// Mix variants a frame's flags can carry (0 to 31).
const VARIANT_SLOTS: usize = 32;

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
    /// Where the control stands; `area` is what is shared, for the bar.
    RemoteState {
        state: ControlState,
        user_id: String,
        area: Area,
    },
}

pub type Notify = Arc<dyn Fn(LiveStatus) + Send + Sync>;

enum Input {
    Relay(PresenterEvent),
    Video(VideoOutput),
    Audio(AudioOutput),
    Remote(RemoteCommand),
    Stop,
}

/// What the presenter (or Ctrl+Alt+Esc) decides about remote control.
enum RemoteCommand {
    Grant { user_id: String },
    Release,
    Blocked(Option<ScreenRect>),
}

/// The viewer in control, if any, and what keeps them inside the rules.
struct Remote {
    area: Area,
    injector: Injector,
    controller: Option<String>,
    panic_key: Option<PanicKey>,
    consent: Consent,
    /// For Ctrl+Alt+Esc, which arrives on the hook's thread.
    inbox: Sender<Input>,
}

fn area_of(target: Target) -> Area {
    match target {
        Target::Monitor(handle) => Area::Monitor(handle),
        Target::Window(handle) => Area::Window(handle),
    }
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
        let area = area_of(request.target);
        let video = Video::start(request.target, layers.clone(), video_out)
            .map_err(|_| anyhow!(CAPTURE_FAILED))?;
        let (audio_out, audio_inputs) = channel();
        forward(audio_inputs, input.clone(), Input::Audio);
        let preset = request.audio.quality.preset();
        let audio = match &request.audio.source {
            Some(AudioSource::Apps { helper, exclude }) => Some(Sound::Apps(
                AppAudio::start(helper, exclude, &preset, audio_out)
                    .map_err(|_| anyhow!(CAPTURE_FAILED))?,
            )),
            Some(AudioSource::System) => Some(Sound::System(
                SystemAudio::start(&preset, audio_out).map_err(|_| anyhow!(CAPTURE_FAILED))?,
            )),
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
            audio_clocks: [0; VARIANT_SLOTS],
            video_paused: false,
            audio_paused: false,
            layers_in_use: None,
            paused: Vec::new(),
            audio_status: None,
            audio_apps: None,
            disabled_apps: Vec::new(),
            notify,
            probing: false,
            probes: Probes::default(),
            uplink_delay: UplinkDelayWatch::default(),
            bitrate: BitrateController::default(),
            started_at: Instant::now(),
            remote: Remote {
                area,
                injector: Injector::start(area),
                controller: None,
                panic_key: None,
                consent: Consent::default(),
                inbox: input.clone(),
            },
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

    /// "Dar controle": hands `user_id` the mouse and keyboard over the shared area.
    pub fn grant_remote(&self, user_id: &str) {
        let _ = self.input.send(Input::Remote(RemoteCommand::Grant { user_id: user_id.to_owned() }));
    }

    /// "Tomar de volta".
    pub fn release_remote(&self) {
        let _ = self.input.send(Input::Remote(RemoteCommand::Release));
    }

    /// Where the control bar sits, so the controller can't click it.
    pub fn set_remote_blocked(&self, rect: Option<ScreenRect>) {
        let _ = self.input.send(Input::Remote(RemoteCommand::Blocked(rect)));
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
    audio: Option<Sound>,
    slot: u8,
    /// Each mix variant's frame counter.
    audio_clocks: [u32; VARIANT_SLOTS],
    video_paused: bool,
    audio_paused: bool,
    layers_in_use: Option<Vec<usize>>,
    paused: Vec<bool>,
    audio_status: Option<Value>,
    /// The apps in the sound, last told to the relay; sent again once it has the live.
    audio_apps: Option<Vec<String>>,
    disabled_apps: Vec<String>,
    notify: Notify,
    /// Probing starts once the relay has the live: it only answers presenters.
    probing: bool,
    probes: Probes,
    uplink_delay: UplinkDelayWatch,
    bitrate: BitrateController,
    started_at: Instant,
    remote: Remote,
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
        let mut message = start_presenting(user_id, audio);
        if self.audio.as_ref().is_some_and(Sound::makes_variants) {
            message["audioVariants"] = json!(true);
        }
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
        let tick = Duration::from_secs_f64(PROBE_EVERY_MS / 1000.0);
        let end = loop {
            self.probe();
            let input = match inputs.recv_timeout(tick) {
                Ok(input) => input,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break End::Stopped,
            };
            let outcome = match input {
                Input::Stop => Some(End::Stopped),
                Input::Relay(event) => self.on_relay(event),
                Input::Video(output) => self.on_video(output),
                Input::Audio(output) => {
                    self.on_audio(output);
                    None
                }
                Input::Remote(command) => {
                    self.on_remote(command);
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

    fn remote_state(&mut self, state: ControlState, user_id: String, admin: bool) {
        // An admin may take control without this presenter clicking "Dar controle" (the person
        // being helped often can't find it). The relay vouches for the admin, so record consent
        // here and let the usual checks pass.
        if state == ControlState::Active && admin {
            self.remote.consent.allowed(&user_id);
        }
        if state == ControlState::Active && !self.remote.consent.permits(&user_id) {
            // Not who this presenter allowed here: refuse it, whatever the relay says.
            self.stop_remote();
            self.link.control(json!({"kind": "release-remote-control"}));
            return;
        }
        if state == ControlState::Active {
            self.remote.injector.activate(&user_id);
            self.remote.controller = Some(user_id.clone());
            let inbox = self.remote.inbox.clone();
            // Drop the old hook first: its Drop clears the shared callback.
            self.remote.panic_key = None;
            self.remote.panic_key = Some(panic_key::install(move || {
                let _ = inbox.send(Input::Remote(RemoteCommand::Release));
            }));
        } else {
            self.remote.consent.ended_for(&user_id);
            // Moving control to someone else ends it for the one before first: only stop
            // the injector when it was theirs.
            if self.remote.controller.as_deref().is_none_or(|controller| controller == user_id) {
                self.stop_remote();
            }
        }
        let area = self.remote.area;
        (self.notify)(LiveStatus::RemoteState { state, user_id, area });
    }

    /// Ends control here right away, without waiting for the relay to confirm it.
    fn stop_remote(&mut self) {
        self.remote.injector.deactivate();
        self.remote.controller = None;
        self.remote.panic_key = None;
    }

    fn on_remote(&mut self, command: RemoteCommand) {
        match command {
            RemoteCommand::Grant { user_id } => {
                self.remote.consent.allowed(&user_id);
                self.link.control(json!({"kind": "grant-remote-control", "userId": user_id}));
            }
            RemoteCommand::Release => {
                self.stop_remote();
                self.link.control(json!({"kind": "release-remote-control"}));
            }
            RemoteCommand::Blocked(rect) => self.remote.injector.set_blocked(rect),
        }
    }

    fn now_ms(&self) -> f64 {
        self.started_at.elapsed().as_secs_f64() * 1000.0
    }

    fn probe(&mut self) {
        if !self.probing {
            return;
        }
        if let Some(id) = self.probes.due(self.now_ms()) {
            self.link.control(json!({"kind": "uplink-probe", "id": id}));
        }
    }

    /// A probe came back: a queue building on the upload costs bitrate before it costs
    /// the game's ping.
    fn probe_answered(&mut self, id: u64) {
        let Some(sent) = self.probes.answered(id) else {
            return;
        };
        let now = self.now_ms();
        if self.uplink_delay.observe(sent, now) {
            let scale = self.bitrate.on_congestion(now);
            self.apply_bitrate(scale);
        }
    }

    fn apply_bitrate(&self, scale: Option<f64>) {
        if let Some(scale) = scale {
            self.video.set_bitrate_scale(scale);
        }
    }

    fn announce(&self, user_id: &str) {
        self.link.control(self.announcement(user_id));
    }

    fn on_relay(&mut self, event: PresenterEvent) -> Option<End> {
        match event {
            PresenterEvent::Started { slot } => {
                self.slot = slot;
                self.probing = true;
                if let Some(status) = &self.audio_status {
                    self.link
                        .control(json!({"kind": "presenter-audio-status", "status": status}));
                }
                if let Some(apps) = &self.audio_apps {
                    self.link
                        .control(json!({"kind": "presenter-audio-apps", "apps": apps}));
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
            PresenterEvent::AudioVariants(variants) => {
                if let Some(audio) = &self.audio {
                    audio.set_variants(variants);
                }
            }
            PresenterEvent::Error(message) => {
                return Some(End::Ended(Some(format!(
                    "A transmissão foi encerrada: {message}"
                ))));
            }
            PresenterEvent::ProbeAnswered(id) => self.probe_answered(id),
            PresenterEvent::Dropped => return Some(End::Ended(Some(DROPPED_MESSAGE.into()))),
            PresenterEvent::RemoteControlState { state, user_id, admin } => {
                self.remote_state(state, user_id, admin)
            }
            PresenterEvent::RemoteInput(event) => {
                if let Some(controller) = &self.remote.controller {
                    self.remote.injector.push(controller, event);
                }
            }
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
        let now = self.now_ms();
        match self.gates[index].admit(frame.keyframe, self.link.queued_bytes()) {
            Decision::Send => {
                let scale = self.bitrate.on_healthy(now);
                self.apply_bitrate(scale);
            }
            Decision::Congested => {
                let scale = self.bitrate.on_congestion(now);
                self.apply_bitrate(scale);
                return None;
            }
            Decision::DropAndRequestKeyframe => {
                self.video.request_keyframe(Some(index));
                return None;
            }
            Decision::Drop => return None,
        }
        self.clocks[index] += 1;
        self.link.media(encode(&Frame {
            slot: self.slot,
            kind: FrameType::Video,
            timestamp: frame.time_ms,
            clock: self.clocks[index],
            key_frame: frame.keyframe,
            layer: if self.simulcast { index as u8 } else { 0 },
            variant: 0,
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
                let variant = usize::from(packet.variant).min(VARIANT_SLOTS - 1);
                self.audio_clocks[variant] += 1;
                self.link.media(encode(&Frame {
                    slot: self.slot,
                    kind: FrameType::Audio,
                    timestamp: packet.time_ms,
                    clock: self.audio_clocks[variant],
                    key_frame: false,
                    layer: 0,
                    variant: variant as u8,
                    payload: &packet.data,
                }));
            }
            AudioOutput::Apps(apps) => {
                self.link
                    .control(json!({"kind": "presenter-audio-apps", "apps": apps}));
                self.audio_apps = Some(apps);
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

/// What every desktop live announces; a desktop presenter can always be controlled
/// remotely (only after the presenter allows it, see crate::remote).
fn start_presenting(user_id: &str, audio: Option<Value>) -> Value {
    json!({
        "kind": "start-presenting",
        "presenterId": user_id,
        "audio": audio,
        "remoteControl": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_live_takes_remote_control_requests() {
        let message = start_presenting("7", None);
        assert_eq!(message["kind"], "start-presenting");
        assert_eq!(message["remoteControl"], true);
    }
}
