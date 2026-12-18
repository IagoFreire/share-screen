//! The player (watchView.ts as the desktop app embeds it): which live plays, its
//! picture and sound, and the controls' state. Media frames reach the decoders through
//! `MediaRouter` straight from the network thread; everything else runs on the window's.

pub mod admin;
pub mod audio;
mod clock;
mod color;
mod extras;
pub(crate) mod h264;
pub mod muted;
mod receiver;
mod video;
pub mod watch;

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
use muted::MutedApps;
use receiver::{Media, Receiver};
use video::{Chunk, Hooks, VideoFeeder, VideoPipeline};
use watch::{IdleButton, Watch, request_keyframe};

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
    /// The size of the picture on the graphics card, once one has gone up.
    picture_size: Option<(usize, usize)>,
    volume: f32,
    volume_before_mute: f32,
    live_cooldown_until: Option<Instant>,
    extras: Extras,
}

impl Player {
    pub fn new(
        ctx: &egui::Context,
        user_id: &str,
        control: ControlSender,
        router: Arc<MediaRouter>,
        hidden: HiddenWatch,
        muted: MutedApps,
    ) -> Self {
        let clock = Arc::new(MediaClock::default());
        let control_for_router = control.clone();
        let clock_for_router = Arc::clone(&clock);
        router.update(move |route| {
            route.control = Some(control_for_router);
            route.clock = Some(clock_for_router);
        });
        Self {
            watch: Watch::new(user_id),
            control,
            router,
            clock,
            ctx: ctx.clone(),
            playing: None,
            video: None,
            audio: None,
            audio_channels: None,
            picture_size: None,
            volume: 1.0,
            volume_before_mute: 1.0,
            live_cooldown_until: None,
            extras: Extras::new(hidden, muted),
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
        self.volume = volume.clamp(0.0, audio::MAX_VOLUME);
        if self.volume > 0.0 {
            self.volume_before_mute = self.volume;
        }
        if let Some(audio) = &self.audio {
            audio.set_volume(self.volume);
        }
    }

    pub fn toggle_mute(&mut self) {
        let next = if self.volume == 0.0 {
            self.volume_before_mute
        } else {
            0.0
        };
        let remembered = self.volume_before_mute;
        self.set_volume(next);
        self.volume_before_mute = remembered;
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
        self.video.is_some() && self.picture_size.is_none() && self.watch.idle().is_none()
    }

    /// The picture to draw: its size, and its planes when a new one decoded since the last
    /// call (they go to the graphics card once, see `ui/video_paint.rs`).
    pub fn picture(&mut self) -> Option<Shown> {
        let upload = self.video.as_ref().and_then(VideoPipeline::take_picture);
        if let Some(picture) = &upload {
            self.picture_size = Some((picture.width, picture.height));
        }
        let (width, height) = self.picture_size?;
        Some(Shown {
            width,
            height,
            upload: upload.map(Arc::new),
        })
    }

    /// Builds or tears down the decoders to match what is watched.
    fn sync(&mut self) {
        let watching = self.watch.is_watching() && !self.watch.paused_here;
        let slot = if watching { self.watch.selected } else { None };
        if slot != self.playing {
            self.video = None;
            self.audio = None;
            self.audio_channels = None;
            self.picture_size = None;
            self.clock.reset();
            self.extras.live_changed();
            self.playing = slot;
            self.router.update(|route| {
                route.watching = slot;
                route.video = None;
                route.audio = None;
            });
        }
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
            self.picture_size = None;
            self.router.update(|route| route.video = None);
            return;
        }
        let router = Arc::clone(&self.router);
        let control = self.control.clone();
        let ctx = self.ctx.clone();
        let pipeline = VideoPipeline::start(
            Arc::clone(&self.clock),
            Hooks {
                keyframe_needed: Box::new(move || router.keyframe_needed()),
                overloaded: Box::new(move || control.send(json!({"kind": "report-congestion"}))),
                repaint: Box::new(move || ctx.request_repaint()),
            },
        );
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
    }
}
