//! The player (watchView.ts as the desktop app embeds it): which live plays, its
//! picture and sound, and the controls' state. Media frames reach the decoders through
//! `MediaRouter` straight from the network thread; everything else runs on the window's.

pub mod admin;
pub mod audio;
mod clock;
mod color;
mod extras;
pub(crate) mod h264;
pub mod live_audio;
pub mod muted;
mod receiver;
pub mod remote;
mod video;
pub mod watch;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{Value, json};

use crate::relay::ActiveBroadcast;
use crate::relay::frame::Frame;
use crate::relay::room::{ControlSender, RoomEvent, RoomTarget};
use admin::ReceiverStats;
use audio::{AudioFeeder, AudioPipeline};
use clock::{MediaClock, mono_us};
use extras::Extras;
pub use extras::HiddenWatch;
use live_audio::{LiveAudio, LiveVolumes};
use muted::MutedApps;
use receiver::{Media, Receiver};
use video::{Chunk, Hooks, PictureSource, VideoFeeder, VideoPipeline};
use watch::{IdleButton, Watch, request_keyframe};

/// Every player gets its own key: its picture's textures are kept under it.
static NEXT_KEY: AtomicU64 = AtomicU64::new(1);
/// Players dropped since the textures were last tidied.
static FORGOTTEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// The keys of players that are gone, whose textures can be freed.
pub fn take_forgotten() -> Vec<u64> {
    FORGOTTEN
        .lock()
        .map(|mut keys| std::mem::take(&mut *keys))
        .unwrap_or_default()
}

/// "Atualizar" can't be pressed again for this long (`JUMP_TO_LIVE_COOLDOWN_MS`).
const JUMP_TO_LIVE_COOLDOWN: Duration = Duration::from_millis(1500);

#[derive(Default)]
struct Route {
    watching: Option<u8>,
    receiver: Receiver,
    video: Option<VideoFeeder>,
    audio: Option<AudioFeeder>,
    clock: Option<Arc<MediaClock>>,
    control: Option<ControlSender>,
}

/// The picture the stage draws this frame.
pub struct Shown {
    pub width: usize,
    pub height: usize,
    /// Set when the picture is new: its planes, for the graphics card.
    pub upload: Option<Arc<h264::Picture>>,
}

/// A player's picture, for whichever window shows it: the main window's stage, or a
/// picture-in-picture window that draws on its own thread while the app is minimized.
pub struct Screen {
    key: u64,
    source: Mutex<Option<PictureSource>>,
    /// The size of the picture on the graphics card, once one has gone up.
    size: Mutex<Option<(usize, usize)>>,
    /// The picture-in-picture window showing it, which a new picture wakes.
    window: Mutex<Option<egui::ViewportId>>,
}

impl Screen {
    fn new() -> Self {
        Self {
            key: NEXT_KEY.fetch_add(1, Ordering::Relaxed),
            source: Mutex::new(None),
            size: Mutex::new(None),
            window: Mutex::new(None),
        }
    }

    /// Its textures' key (`ui/video_paint.rs`).
    pub fn key(&self) -> u64 {
        self.key
    }

    /// The picture to draw: its size, and its planes when a new one decoded since the last
    /// call (they go to the graphics card once).
    pub fn picture(&self) -> Option<Shown> {
        let upload = self
            .source
            .lock()
            .ok()
            .and_then(|source| source.as_ref().and_then(PictureSource::take));
        let mut size = self.size.lock().ok()?;
        if let Some(picture) = &upload {
            *size = Some((picture.width, picture.height));
        }
        let (width, height) = (*size)?;
        Some(Shown {
            width,
            height,
            upload: upload.map(Arc::new),
        })
    }

    fn has_picture(&self) -> bool {
        self.size.lock().is_ok_and(|size| size.is_some())
    }

    fn set_source(&self, source: Option<PictureSource>) {
        if source.is_none()
            && let Ok(mut size) = self.size.lock()
        {
            *size = None;
        }
        if let Ok(mut slot) = self.source.lock() {
            *slot = source;
        }
    }

    /// Which picture-in-picture window shows it, if any.
    pub fn set_window(&self, window: Option<egui::ViewportId>) {
        if let Ok(mut slot) = self.window.lock() {
            *slot = window;
        }
    }

    /// A new picture: the window showing it draws again.
    fn repaint(&self, ctx: &egui::Context) {
        let window = self.window.lock().ok().and_then(|window| *window);
        ctx.request_repaint_of(window.unwrap_or(egui::ViewportId::ROOT));
    }
}

/// Hands each media frame of the watched live to its decoder, on the network thread.
#[derive(Default)]
pub struct MediaRouter {
    route: Mutex<Route>,
}

impl MediaRouter {
    pub fn route(&self, frame: &Frame<'_>) {
        let Ok(mut route) = self.route.lock() else {
            return;
        };
        let watching = route.watching;
        let (media, requests) = route.receiver.route(frame, watching, mono_us());
        if let Some(control) = &route.control {
            if requests.keyframe {
                control.send(request_keyframe());
            }
            if requests.congestion {
                control.send(json!({"kind": "report-congestion"}));
            }
        }
        let Some(media) = media else {
            return;
        };
        match media {
            Media::Audio { timestamp_us, data } => {
                if let Some(clock) = &route.clock {
                    clock.observe_arrival(timestamp_us);
                }
                if let Some(audio) = &route.audio {
                    audio.push(timestamp_us, data);
                }
            }
            Media::Video {
                key_frame,
                timestamp_us,
                data,
                lost_before,
            } => {
                if let Some(clock) = &route.clock {
                    clock.observe_arrival(timestamp_us);
                }
                if let Some(video) = &route.video {
                    video.push(Chunk {
                        key_frame,
                        timestamp_us,
                        data: data.to_vec(),
                        lost_before,
                    });
                }
            }
        }
    }

    /// The decoder needs a keyframe: asked for at most every half second.
    fn keyframe_needed(&self) {
        let Ok(mut route) = self.route.lock() else {
            return;
        };
        if route.receiver.keyframe_due(mono_us())
            && let Some(control) = &route.control
        {
            control.send(request_keyframe());
        }
    }

    fn receiver_stats(&self) -> ReceiverStats {
        self.route
            .lock()
            .map(|route| route.receiver.stats())
            .unwrap_or_default()
    }

    fn update(&self, change: impl FnOnce(&mut Route)) {
        if let Ok(mut route) = self.route.lock() {
            change(&mut route);
        }
    }
}

pub struct Player {
    pub watch: Watch,
    control: ControlSender,
    router: Arc<MediaRouter>,
    clock: Arc<MediaClock>,
    ctx: egui::Context,
    /// The live the decoders below were built for.
    playing: Option<u8>,
    video: Option<VideoPipeline>,
    audio: Option<AudioPipeline>,
    audio_channels: Option<u8>,
    screen: Arc<Screen>,
    volume: f32,
    volume_before_mute: f32,
    /// Each live's sound as it was left, by presenter.
    volumes: LiveVolumes,
    /// Whose live the volume above belongs to.
    volume_owner: Option<String>,
    live_cooldown_until: Option<Instant>,
    extras: Extras,
    pub remote: remote::RemoteSession,
}

impl Player {
    pub fn new(
        ctx: &egui::Context,
        user_id: &str,
        control: ControlSender,
        router: Arc<MediaRouter>,
        hidden: HiddenWatch,
        settings: (MutedApps, LiveVolumes),
    ) -> Self {
        let watch = Watch::new(user_id);
        Self::with_watch(ctx, watch, (control, router), hidden, settings)
    }

    /// An extra live in the grid: only `slot` of the room it connects to, ever.
    pub fn pinned(
        ctx: &egui::Context,
        user_id: &str,
        slot: u8,
        own: bool,
        connection: (ControlSender, Arc<MediaRouter>),
        settings: (HiddenWatch, MutedApps, LiveVolumes),
    ) -> Self {
        let (hidden, muted, volumes) = settings;
        let watch = Watch::pinned(user_id, slot, own);
        Self::with_watch(ctx, watch, connection, hidden, (muted, volumes))
    }

    fn with_watch(
        ctx: &egui::Context,
        watch: Watch,
        (control, router): (ControlSender, Arc<MediaRouter>),
        hidden: HiddenWatch,
        (muted, volumes): (MutedApps, LiveVolumes),
    ) -> Self {
        let clock = Arc::new(MediaClock::default());
        let control_for_router = control.clone();
        let clock_for_router = Arc::clone(&clock);
        router.update(move |route| {
            route.control = Some(control_for_router);
            route.clock = Some(clock_for_router);
        });
        Self {
            watch,
            control,
            router,
            clock,
            ctx: ctx.clone(),
            playing: None,
            video: None,
            audio: None,
            audio_channels: None,
            screen: Arc::new(Screen::new()),
            volume: 1.0,
            volume_before_mute: 1.0,
            volumes,
            volume_owner: None,
            live_cooldown_until: None,
            extras: Extras::new(hidden, muted),
            remote: remote::RemoteSession::default(),
        }
    }

    fn send(&self, messages: Vec<Value>) {
        for message in messages {
            self.control.send(message);
        }
    }

    /// The room's news; the player redraws from its state.
    pub fn on_event(&mut self, event: &RoomEvent) {
        let extra = self.extras_on_event(event);
        let mut messages = match event {
            RoomEvent::Joined {
                is_admin,
                viewer_count,
                streams,
            } => self.watch.joined(*is_admin, *viewer_count, streams.clone()),
            RoomEvent::StreamsChanged(streams) => self.watch.streams_changed(streams.clone()),
            RoomEvent::ViewerCount(count) => {
                self.watch.viewer_count = *count;
                Vec::new()
            }
            RoomEvent::ViewingPaused => {
                self.watch.paused_here = true;
                Vec::new()
            }
            RoomEvent::ViewingResumed => {
                self.watch.paused_here = false;
                vec![request_keyframe()]
            }
            RoomEvent::RemoteControl { slot, state } => {
                let watching = self.watch.current().map(|stream| stream.slot);
                self.remote.on_state(*slot, state, watching, Instant::now());
                Vec::new()
            }
            _ => Vec::new(),
        };
        messages.extend(extra);
        self.send(messages);
        self.sync();
    }

    pub fn pick(&mut self, slot: u8) {
        let messages = self.watch.pick(slot);
        self.send(messages);
        self.sync();
    }

    /// A live in another room (admins): the same socket joins that room.
    pub fn hop(&mut self, broadcast: &ActiveBroadcast, own: bool) {
        self.watch.hop(broadcast.slot, own);
        self.control.hop(RoomTarget {
            room_id: broadcast.room_id.clone(),
            guild_id: broadcast.guild_id.clone(),
        });
        self.sync();
    }

    pub fn leave(&mut self) {
        let messages = self.watch.leave();
        self.send(messages);
        self.sync();
    }

    pub fn press_idle_button(&mut self, button: IdleButton) {
        let messages = self.watch.idle_button_pressed(button);
        self.send(messages);
        self.sync();
    }

    pub fn toggle_video(&mut self) {
        let messages = self.watch.toggle_video();
        self.send(messages);
        self.sync();
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.apply_volume(volume);
        self.remember_volume();
    }

    pub fn toggle_mute(&mut self) {
        let next = if self.volume == 0.0 {
            self.volume_before_mute
        } else {
            0.0
        };
        let remembered = self.volume_before_mute;
        self.apply_volume(next);
        self.volume_before_mute = remembered;
        self.remember_volume();
    }

    fn apply_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, audio::MAX_VOLUME);
        if self.volume > 0.0 {
            self.volume_before_mute = self.volume;
        }
        if let Some(audio) = &self.audio {
            audio.set_volume(self.volume);
        }
    }

    /// Keeps this live's sound for the next time it is opened.
    fn remember_volume(&self) {
        if let Some(owner) = &self.volume_owner {
            let audio = LiveAudio {
                volume: self.volume,
                before_mute: self.volume_before_mute,
            };
            self.volumes.set(owner, audio);
        }
    }

    /// Another live on screen: its sound as it was left there, else full volume.
    fn follow_volume_owner(&mut self, playing: bool) {
        let owner = self
            .watch
            .current()
            .filter(|_| playing)
            .and_then(|stream| stream.presenter_id.clone());
        if owner.is_none() || owner == self.volume_owner {
            return;
        }
        let audio = owner
            .as_deref()
            .and_then(|id| self.volumes.get(id))
            .unwrap_or(LiveAudio {
                volume: 1.0,
                before_mute: 1.0,
            });
        self.volume_owner = owner;
        self.apply_volume(audio.volume);
        self.volume_before_mute = audio.before_mute;
    }

    /// "Atualizar": restart the picture from a fresh keyframe.
    pub fn jump_to_live(&mut self) {
        if !self.can_jump_to_live() {
            return;
        }
        self.live_cooldown_until = Some(Instant::now() + JUMP_TO_LIVE_COOLDOWN);
        if let Some(video) = &self.video {
            video.restart();
        }
        self.control.send(request_keyframe());
    }

    pub fn shows_live_button(&self) -> bool {
        self.watch.is_watching() && !self.watch.paused_here && !self.watch.video_disabled
    }

    pub fn can_jump_to_live(&self) -> bool {
        self.live_cooldown_until
            .is_none_or(|until| Instant::now() >= until)
    }

    /// Sound and the slider are off while there is nothing to hear.
    pub fn sound_disabled(&self) -> bool {
        self.watch.is_self() || self.watch.paused_here || !self.watch.is_watching()
    }

    /// A live is opening and its first picture hasn't arrived ("Carregando a live…").
    pub fn loading(&self) -> bool {
        self.video.is_some() && !self.screen.has_picture() && self.watch.idle().is_none()
    }

    /// The picture to draw: its size, and its planes when a new one decoded since the last
    /// call (they go to the graphics card once, see `ui/video_paint.rs`).
    pub fn picture(&mut self) -> Option<Shown> {
        self.screen.picture()
    }

    /// Its picture, shareable with a picture-in-picture window.
    pub fn screen(&self) -> Arc<Screen> {
        Arc::clone(&self.screen)
    }

    pub fn key(&self) -> u64 {
        self.screen.key()
    }

    /// "Soltar controle": gives control back to whoever transmits.
    pub fn release_remote(&mut self) {
        if self.remote.status == remote::RemoteStatus::Active {
            self.remote.reset();
            self.control.send(json!({"kind": "release-remote-control"}));
        }
        self.follow_latency();
    }

    /// In control, the picture and sound play closer to live so a click shows up sooner.
    fn follow_latency(&self) {
        let lead_us = match self.remote.status {
            remote::RemoteStatus::Active => clock::CONTROL_LEAD_US,
            remote::RemoteStatus::Idle => clock::LEAD_US,
        };
        self.clock.set_lead_us(lead_us);
    }

    /// The viewer list's "Dar controle" / "Tirar controle", once.
    pub fn take_control_choice(&mut self) -> Option<remote::ControlChoice> {
        self.remote.choice.take()
    }

    /// An admin watching a live that offers remote control and not already in control of it.
    pub fn can_take_remote(&self) -> bool {
        self.remote.status == remote::RemoteStatus::Idle
            && self.can_moderate()
            && self.watch.current().is_some_and(|stream| stream.remote_control)
    }

    /// An admin takes control at once, with no "Dar controle" from whoever transmits.
    pub fn take_remote(&self) {
        if self.can_take_remote() {
            self.control.send(json!({"kind": "take-remote-control"}));
        }
    }

    pub fn send_remote(&self, event: &crate::remote::RemoteInputEvent) {
        if self.remote.status == remote::RemoteStatus::Active {
            self.control.send(json!({"kind": "remote-input", "event": event.to_json()}));
        }
    }

    /// Builds or tears down the decoders to match what is watched.
    fn sync(&mut self) {
        self.remote.follow(self.watch.selected);
        self.follow_latency();
        let watching = self.watch.is_watching() && !self.watch.paused_here;
        let slot = if watching { self.watch.selected } else { None };
        if slot != self.playing {
            self.video = None;
            self.audio = None;
            self.audio_channels = None;
            self.screen.set_source(None);
            self.clock.reset();
            self.extras.live_changed();
            self.playing = slot;
            self.router.update(|route| {
                route.watching = slot;
                route.video = None;
                route.audio = None;
            });
        }
        self.follow_volume_owner(slot.is_some());
        self.sync_video(slot.is_some() && !self.watch.video_disabled);
        let channels = self
            .watch
            .current()
            .and_then(|stream| stream.audio)
            .map(|audio| audio.channels)
            .filter(|_| slot.is_some() && !self.watch.is_self());
        self.sync_audio(channels);
        if let Some(audio) = &self.audio {
            let gain = self.watch.current().and_then(|s| s.gain).unwrap_or(1.0);
            audio.set_gain(gain);
        }
    }

    fn sync_video(&mut self, wanted: bool) {
        if wanted == self.video.is_some() {
            return;
        }
        if !wanted {
            self.video = None;
            self.screen.set_source(None);
            self.router.update(|route| route.video = None);
            return;
        }
        let router = Arc::clone(&self.router);
        let control = self.control.clone();
        let ctx = self.ctx.clone();
        let screen = Arc::clone(&self.screen);
        let pipeline = VideoPipeline::start(
            Arc::clone(&self.clock),
            Hooks {
                keyframe_needed: Box::new(move || router.keyframe_needed()),
                overloaded: Box::new(move || control.send(json!({"kind": "report-congestion"}))),
                repaint: Box::new(move || screen.repaint(&ctx)),
            },
        );
        self.screen.set_source(Some(pipeline.source()));
        let feeder = pipeline.feeder();
        self.router.update(|route| route.video = feeder);
        self.video = Some(pipeline);
    }

    fn sync_audio(&mut self, channels: Option<u8>) {
        if channels == self.audio_channels {
            return;
        }
        self.audio = None;
        self.audio_channels = channels;
        let pipeline = channels.and_then(|channels| {
            AudioPipeline::start(channels, self.volume, Arc::clone(&self.clock))
                .inspect_err(|error| eprintln!("janja: sem som: {error:#}"))
                .ok()
        });
        let feeder = pipeline.as_ref().map(AudioPipeline::feeder);
        self.router.update(|route| route.audio = feeder);
        self.audio = pipeline;
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.router.update(|route| *route = Route::default());
        self.screen.set_source(None);
        if let Ok(mut keys) = FORGOTTEN.lock() {
            keys.push(self.screen.key());
        }
    }
}
