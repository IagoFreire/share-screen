//! A voice session (voiceSession.ts): the /voice socket, which room you sit in, your
//! microphone and what you hear. The socket runs on the runtime; the rest lives with the
//! window, which calls `poll` every frame to take in what the server said.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

use super::devices::{self, AudioDevice, DeviceKind};
use super::mic::{Mic, MicOptions, MicSink, TestQueue};
use super::playback::{Mixer, Output};
use super::prefs::{VoicePrefs, clamp_sensitivity, clamp_volume};
use super::protocol::{self, ServerMessage, VoiceRoomInfo};
use super::tones;
use crate::relay::frame::{Frame, FrameType, decode, decode_control, encode, encode_control};

const RECONNECT_DELAY: Duration = Duration::from_millis(1500);
const MIC_FAILED: &str = "Não foi possível abrir o microfone.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicTest {
    Off,
    Starting,
    On,
}

/// What the rooms and the dock are drawn from.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomsState {
    pub connected: bool,
    pub user_id: Option<String>,
    pub is_admin: bool,
    /// Off until an admin turns voice rooms on.
    pub enabled: bool,
    pub rooms: Vec<VoiceRoomInfo>,
    pub room_id: Option<String>,
    /// Back from a dropped connection, on the way into the room you were in.
    pub rejoining: bool,
    pub slot: Option<u8>,
    pub muted: bool,
    pub deafened: bool,
    pub noise_suppression: bool,
    /// RNNoise is cleaning the microphone right now.
    pub noise_active: bool,
    pub input_gain: f32,
    pub sensitivity_db: f32,
    pub mic_test: MicTest,
    pub output_test: bool,
    pub mic_error: Option<String>,
    pub error: Option<String>,
}

impl RoomsState {
    pub fn room(&self) -> Option<&VoiceRoomInfo> {
        let id = self.room_id.as_deref()?;
        self.rooms.iter().find(|room| room.id == id)
    }
}

/// From the window to the socket.
enum Command {
    Control(Value),
    Audio(Vec<u8>),
}

/// From the socket to the window.
enum Event {
    Connected,
    Message(ServerMessage),
    Dropped,
}

pub struct Endpoints {
    pub url: String,
    pub session: String,
    pub name: String,
    pub avatar_url: Option<String>,
}

/// What `poll` reports for the app to act on.
pub enum Outcome {
    SessionInvalid,
    OpenTransmit {
        room_id: String,
        guild_id: Option<String>,
    },
}

pub struct VoiceSession {
    state: RoomsState,
    prefs: VoicePrefs,
    prefs_path: std::path::PathBuf,
    commands: UnboundedSender<Command>,
    events: Receiver<Event>,
    task: JoinHandle<()>,
    mixer: Arc<Mutex<Mixer>>,
    output: Option<Output>,
    mic: Option<Mic>,
    /// A microphone opening on a helper thread.
    mic_opening: Option<Receiver<anyhow::Result<Mic>>>,
    test: Option<(Mic, Output)>,
    test_opening: Option<Receiver<anyhow::Result<(Mic, Output)>>>,
    output_test: Option<Receiver<()>>,
    rejoin: Option<String>,
    muted_before_deafen: bool,
    packet_clock: Arc<AtomicU32>,
    /// What the device panels list: [microphones, outputs].
    devices: [Vec<AudioDevice>; 2],
    devices_listing: Option<Receiver<[Vec<AudioDevice>; 2]>>,
}

impl Drop for VoiceSession {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl VoiceSession {
    pub fn start(
        runtime: &Handle,
        endpoints: Endpoints,
        prefs_path: std::path::PathBuf,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let prefs = VoicePrefs::load(&prefs_path);
        let mixer = Arc::new(Mutex::new(Mixer::default()));
        let (commands, receiver) = unbounded_channel();
        let (events_out, events) = channel();
        let task = runtime.spawn(run(endpoints, receiver, events_out, mixer.clone(), repaint));
        Self {
            state: RoomsState {
                connected: false,
                user_id: None,
                is_admin: false,
                enabled: false,
                rooms: Vec::new(),
                room_id: None,
                rejoining: false,
                slot: None,
                muted: false,
                deafened: false,
                noise_suppression: prefs.noise_suppression,
                noise_active: false,
                input_gain: prefs.input_gain,
                sensitivity_db: prefs.sensitivity_db,
                mic_test: MicTest::Off,
                output_test: false,
                mic_error: None,
                error: None,
            },
            prefs,
            prefs_path,
            commands,
            events,
            task,
            mixer,
            output: None,
            mic: None,
            mic_opening: None,
            test: None,
            test_opening: None,
            output_test: None,
            rejoin: None,
            muted_before_deafen: false,
            packet_clock: Arc::new(AtomicU32::new(0)),
            devices: [Vec::new(), Vec::new()],
            devices_listing: None,
        }
    }

    pub fn state(&self) -> &RoomsState {
        &self.state
    }

    /// The device in use, as the panel's list shows it (`chooseDevice`).
    pub fn chosen_device(&self, kind: DeviceKind) -> Option<String> {
        let saved = match kind {
            DeviceKind::Input => self.prefs.input_device.as_deref(),
            DeviceKind::Output => self.prefs.output_device.as_deref(),
        };
        devices::choose(self.devices(kind), saved)
    }

    pub fn devices(&self, kind: DeviceKind) -> &[AudioDevice] {
        match kind {
            DeviceKind::Input => &self.devices[0],
            DeviceKind::Output => &self.devices[1],
        }
    }

    /// Lists the devices again, off the window's thread; a panel opening asks for this.
    pub fn list_devices(&mut self) {
        if self.devices_listing.is_some() {
            return;
        }
        let (done, listing) = channel();
        self.devices_listing = Some(listing);
        std::thread::spawn(move || {
            let _ = done.send([
                devices::list(DeviceKind::Input),
                devices::list(DeviceKind::Output),
            ]);
        });
    }

    fn send(&self, message: Value) {
        let _ = self.commands.send(Command::Control(message));
    }

    fn send_state(&self) {
        self.send(protocol::set_state(self.state.muted, self.state.deafened));
    }

    /// Takes in what the server said and what finished opening; returns what the app
    /// itself must do.
    pub fn poll(&mut self) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(Event::Connected) => {
                    self.state.connected = true;
                }
                Ok(Event::Message(message)) => {
                    if let Some(outcome) = self.on_message(message) {
                        outcomes.push(outcome);
                    }
                }
                Ok(Event::Dropped) => self.on_dropped(),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        self.finish_openings();
        outcomes
    }

    fn on_message(&mut self, message: ServerMessage) -> Option<Outcome> {
        match message {
            ServerMessage::Welcome { user_id, is_admin } => {
                self.state.user_id = Some(user_id);
                self.state.is_admin = is_admin;
            }
            ServerMessage::Rooms { rooms, enabled } => {
                self.state.rooms = rooms;
                self.state.enabled = enabled;
                self.apply_volumes();
                if let Some(target) = self.rejoin.take() {
                    if self.state.rooms.iter().any(|room| room.id == target) {
                        self.send(protocol::join_room(&target));
                    } else {
                        // The room closed while this was away.
                        self.state.rejoining = false;
                    }
                }
            }
            ServerMessage::InRoom { room_id, slot } => {
                let entering = room_id.is_some();
                self.state.room_id = room_id;
                self.state.slot = slot;
                self.state.rejoining = false;
                if entering {
                    self.enter_room();
                    self.send_state();
                } else {
                    self.exit_room();
                }
            }
            ServerMessage::OpenTransmit { room_id, guild_id } => {
                return Some(Outcome::OpenTransmit { room_id, guild_id });
            }
            ServerMessage::Error {
                message,
                session_invalid,
            } => {
                if session_invalid {
                    self.close();
                    return Some(Outcome::SessionInvalid);
                }
                self.state.error = Some(message);
                self.state.rejoining = false;
            }
        }
        None
    }

    fn on_dropped(&mut self) {
        self.rejoin = self.state.room_id.take();
        self.exit_room();
        self.state.connected = false;
        self.state.slot = None;
        self.state.rejoining = self.rejoin.is_some();
    }

    fn apply_volumes(&mut self) {
        let Some(room) = self.state.room() else {
            return;
        };
        let slots: Vec<u8> = room.members.iter().map(|member| member.slot).collect();
        let volumes: Vec<(u8, f32)> = room
            .members
            .iter()
            .filter(|member| Some(member.slot) != self.state.slot)
            .map(|member| (member.slot, self.prefs.user_volume(&member.user_id)))
            .collect();
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.keep_only(&slots);
            for (slot, volume) in volumes {
                mixer.set_volume(slot, volume);
            }
        }
    }

    fn enter_room(&mut self) {
        if self.output.is_none() {
            if let Ok(mut mixer) = self.mixer.lock() {
                mixer.clear();
                mixer.set_deafened(self.state.deafened);
            }
            match Output::start(self.prefs.output_device.as_deref(), self.mixer.clone()) {
                Ok(output) => self.output = Some(output),
                Err(error) => eprintln!("Voice output: {error}"),
            }
        }
        self.apply_volumes();
        self.start_mic();
    }

    fn exit_room(&mut self) {
        self.mic = None;
        self.mic_opening = None;
        self.output = None;
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.clear();
        }
    }

    fn mic_options(&self) -> MicOptions {
        MicOptions {
            device: self.prefs.input_device.clone(),
            noise_suppression: self.state.noise_suppression,
            gain: self.state.input_gain,
            sensitivity_db: self.state.sensitivity_db,
        }
    }

    fn start_mic(&mut self) {
        if self.mic.is_some() || self.mic_opening.is_some() {
            return;
        }
        let options = self.mic_options();
        let commands = self.commands.clone();
        let clock = self.packet_clock.clone();
        let deliver = Box::new(move |packet: Vec<u8>, captured_ms: f64| {
            let clock = clock.fetch_add(1, Ordering::Relaxed) + 1;
            let bytes = encode(&Frame {
                slot: 0,
                kind: FrameType::Audio,
                timestamp: captured_ms,
                clock,
                key_frame: false,
                layer: 0,
                variant: 0,
                payload: &packet,
            });
            let _ = commands.send(Command::Audio(bytes));
        });
        let (done, opening) = channel();
        self.mic_opening = Some(opening);
        std::thread::spawn(move || {
            let _ = done.send(Mic::start(options, MicSink::Send(deliver)));
        });
    }

    fn restart_mic(&mut self) {
        if self.mic.is_none() && self.mic_opening.is_none() {
            return;
        }
        self.mic = None;
        self.mic_opening = None;
        self.start_mic();
    }

    fn finish_openings(&mut self) {
        if let Some(opening) = &self.mic_opening
            && let Ok(result) = opening.try_recv()
        {
            self.mic_opening = None;
            match result {
                // Left while the microphone was opening.
                Ok(_) if self.state.room_id.is_none() => {}
                Ok(mic) => {
                    mic.set_muted(self.state.muted || self.state.deafened);
                    self.state.noise_active = self.state.noise_suppression;
                    self.state.mic_error = None;
                    self.mic = Some(mic);
                }
                Err(error) => {
                    eprintln!("Failed to open the microphone: {error}");
                    self.state.mic_error = Some(MIC_FAILED.to_owned());
                }
            }
        }
        if let Some(opening) = &self.test_opening
            && let Ok(result) = opening.try_recv()
        {
            self.test_opening = None;
            match result {
                Ok(test) => {
                    self.test = Some(test);
                    self.state.mic_test = MicTest::On;
                }
                Err(error) => {
                    eprintln!("Failed to start the microphone test: {error}");
                    self.state.mic_test = MicTest::Off;
                    self.state.mic_error = Some(MIC_FAILED.to_owned());
                }
            }
        }
        if let Some(listing) = &self.devices_listing
            && let Ok(found) = listing.try_recv()
        {
            self.devices_listing = None;
            self.devices = found;
        }
        if let Some(done) = &self.output_test
            && !matches!(done.try_recv(), Err(TryRecvError::Empty))
        {
            self.output_test = None;
            self.state.output_test = false;
        }
    }

    fn save(&self) {
        self.prefs.save(&self.prefs_path);
    }

    pub fn create_room(&mut self, name: &str) {
        self.state.error = None;
        self.send(protocol::create_room(name));
    }

    pub fn join_room(&mut self, room_id: &str) {
        self.state.error = None;
        self.send(protocol::join_room(room_id));
    }

    pub fn leave_room(&mut self) {
        self.send(protocol::leave_room());
    }

    pub fn delete_room(&mut self, room_id: &str) {
        self.state.error = None;
        self.send(protocol::delete_room(room_id));
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.state.error = None;
        self.send(protocol::set_enabled(enabled));
    }

    fn apply_mute(&mut self) {
        if let Some(mic) = &self.mic {
            mic.set_muted(self.state.muted || self.state.deafened);
        }
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.set_deafened(self.state.deafened);
        }
        self.send_state();
    }

    /// Unmuting while deafened undeafens too, as in Discord.
    pub fn toggle_mute(&mut self) {
        if self.state.deafened {
            self.state.deafened = false;
            self.state.muted = false;
        } else {
            self.state.muted = !self.state.muted;
        }
        self.apply_mute();
    }

    /// Deafening mutes; undeafening brings back the mute you had before.
    pub fn toggle_deafen(&mut self) {
        if self.state.deafened {
            self.state.deafened = false;
            self.state.muted = self.muted_before_deafen;
        } else {
            self.muted_before_deafen = self.state.muted;
            self.state.deafened = true;
        }
        self.apply_mute();
    }

    pub fn set_noise_suppression(&mut self, on: bool) {
        self.prefs.noise_suppression = on;
        self.save();
        self.state.noise_suppression = on;
        self.state.noise_active = on && self.mic.is_some();
        self.restart_mic();
        self.restart_test();
    }

    pub fn set_device(&mut self, kind: DeviceKind, id: &str) {
        match kind {
            DeviceKind::Input => {
                self.prefs.input_device = Some(id.to_owned());
                self.save();
                self.restart_mic();
            }
            DeviceKind::Output => {
                self.prefs.output_device = Some(id.to_owned());
                self.save();
                if self.output.is_some() {
                    self.output = None;
                    match Output::start(Some(id), self.mixer.clone()) {
                        Ok(output) => self.output = Some(output),
                        Err(error) => eprintln!("Output device: {error}"),
                    }
                }
            }
        }
        self.restart_test();
    }

    pub fn set_input_gain(&mut self, gain: f32) {
        let value = clamp_volume(gain);
        self.prefs.input_gain = value;
        self.save();
        if let Some(mic) = &self.mic {
            mic.set_gain(value);
        }
        if let Some((test, _)) = &self.test {
            test.set_gain(value);
        }
        self.state.input_gain = value;
    }

    pub fn set_sensitivity(&mut self, db: f32) {
        let value = clamp_sensitivity(db);
        self.prefs.sensitivity_db = value;
        self.save();
        if let Some(mic) = &self.mic {
            mic.set_sensitivity(value);
        }
        if let Some((test, _)) = &self.test {
            test.set_sensitivity(value);
        }
        self.state.sensitivity_db = value;
    }

    pub fn user_volume(&self, user_id: &str) -> f32 {
        self.prefs.user_volume(user_id)
    }

    pub fn set_user_volume(&mut self, user_id: &str, volume: f32) {
        self.prefs.set_user_volume(user_id, volume);
        self.save();
        let slot = self.state.room().and_then(|room| {
            room.members
                .iter()
                .find(|member| member.user_id == user_id)
                .map(|member| member.slot)
        });
        if let (Some(slot), Ok(mut mixer)) = (slot, self.mixer.lock()) {
            mixer.set_volume(slot, self.prefs.user_volume(user_id));
        }
    }

    pub fn toggle_mic_test(&mut self) {
        if self.state.mic_test == MicTest::Off {
            self.start_test();
        } else {
            self.stop_test();
        }
    }

    fn start_test(&mut self) {
        self.state.mic_test = MicTest::Starting;
        self.state.mic_error = None;
        let options = self.mic_options();
        let output_device = self.prefs.output_device.clone();
        let (done, opening) = channel();
        self.test_opening = Some(opening);
        std::thread::spawn(move || {
            let queue = Arc::new(Mutex::new(TestQueue::default()));
            let opened = Mic::start(options, MicSink::Test(queue.clone())).and_then(|mic| {
                Output::start(output_device.as_deref(), queue).map(|output| (mic, output))
            });
            let _ = done.send(opened);
        });
    }

    pub fn stop_test(&mut self) {
        self.test = None;
        self.test_opening = None;
        self.state.mic_test = MicTest::Off;
    }

    fn restart_test(&mut self) {
        if self.state.mic_test == MicTest::Off {
            return;
        }
        self.stop_test();
        self.start_test();
    }

    pub fn test_output(&mut self) {
        if self.state.output_test {
            return;
        }
        self.state.output_test = true;
        let device = self.prefs.output_device.clone();
        let (done, finished) = channel();
        self.output_test = Some(finished);
        std::thread::spawn(move || {
            if let Err(error) = tones::play_output_test(device.as_deref()) {
                eprintln!("Output test failed: {error}");
            }
            let _ = done.send(());
        });
    }

    /// How loud a seat is right now; your own seat lights up while you transmit.
    pub fn level_of(&self, slot: u8) -> f32 {
        if Some(slot) == self.state.slot {
            return if self.mic.as_ref().is_some_and(Mic::transmitting) {
                1.0
            } else {
                0.0
            };
        }
        self.mixer.lock().map_or(0.0, |mixer| mixer.level_of(slot))
    }

    /// The meter under the sensitivity mark: the test's microphone, else the room's.
    pub fn input_level(&self) -> f32 {
        self.test
            .as_ref()
            .map(|(mic, _)| mic.input_level())
            .or_else(|| self.mic.as_ref().map(Mic::input_level))
            .unwrap_or(0.0)
    }

    /// Signing out: no reconnecting.
    pub fn close(&mut self) {
        self.stop_test();
        self.exit_room();
        self.task.abort();
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

fn control(message: &Value) -> Message {
    Message::Binary(encode_control(0, message, now_ms()).into())
}

/// The socket: connects, says hello, and passes things along both ways; reconnects
/// after a drop until the window closes it.
async fn run(
    endpoints: Endpoints,
    mut commands: UnboundedReceiver<Command>,
    events: Sender<Event>,
    mixer: Arc<Mutex<Mixer>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let tell = |event: Event| {
        let alive = events.send(event).is_ok();
        repaint();
        alive
    };
    loop {
        if let Ok((socket, _)) = tokio_tungstenite::connect_async(endpoints.url.as_str()).await {
            let (mut sink, mut stream) = socket.split();
            let hello = protocol::hello(
                &endpoints.session,
                &endpoints.name,
                endpoints.avatar_url.as_deref(),
            );
            if sink.send(control(&hello)).await.is_ok() {
                if !tell(Event::Connected) {
                    return;
                }
                loop {
                    tokio::select! {
                        command = commands.recv() => {
                            let message = match command {
                                Some(Command::Control(message)) => control(&message),
                                Some(Command::Audio(bytes)) => Message::Binary(bytes.into()),
                                None => return,
                            };
                            if sink.send(message).await.is_err() {
                                break;
                            }
                        }
                        incoming = stream.next() => {
                            let bytes = match incoming {
                                Some(Ok(Message::Binary(bytes))) => bytes,
                                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                                Some(Ok(_)) => continue,
                            };
                            let Some(frame) = decode(&bytes) else {
                                continue;
                            };
                            if frame.kind == FrameType::Audio {
                                if let Ok(mut mixer) = mixer.lock() {
                                    mixer.push(frame.slot, frame.payload);
                                }
                                continue;
                            }
                            let message = decode_control(&bytes);
                            if let Some(message) = message.as_ref().and_then(protocol::interpret)
                                && !tell(Event::Message(message))
                            {
                                return;
                            }
                        }
                    }
                }
            }
        }
        if !tell(Event::Dropped) {
            return;
        }
        // Whatever was queued for the old socket is stale.
        while commands.try_recv().is_ok() {}
        tokio::time::sleep(RECONNECT_DELAY).await;
    }
}
