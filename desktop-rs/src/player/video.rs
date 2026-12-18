//! The picture's own thread (playback/videoDecodePipeline.ts): holds encoded chunks
//! until the clock reaches them, decodes them then, and leaves the newest picture for the
//! window to draw. Waiting happens on the small encoded chunks, not on decoded pictures,
//! which are 8 MB each at 1080p.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::admin::VideoStats;
use super::clock::{MediaClock, mono_us};
use super::h264::{H264Decoder, Picture};

/// A chunk is decoded this long before its moment, to be ready on time.
const DECODE_AHEAD_US: i64 = 20_000;
/// Chunks this late mean this machine can't keep up: start over on a keyframe.
const MAX_LATE_US: i64 = 2_000_000;
/// Held chunks spanning more than this mean the clock is broken (`MAX_BUFFERED_SPAN_US`).
const MAX_SPAN_US: i64 = 6_000_000;
/// While a keyframe is awaited, it is asked for again this often (`KEYFRAME_REASK_EVERY_MS`).
const KEYFRAME_REASK_US: i64 = 2_000_000;
const TICK: Duration = Duration::from_millis(4);

pub struct Chunk {
    pub key_frame: bool,
    pub timestamp_us: i64,
    pub data: Vec<u8>,
    pub lost_before: bool,
}

enum Input {
    Chunk(Chunk),
    /// "Atualizar": drop everything and restart on a fresh keyframe.
    Restart,
}

/// What the thread needs from outside.
pub struct Hooks {
    /// The picture can't go on without a keyframe; ask the presenter for one.
    pub keyframe_needed: Box<dyn Fn() + Send>,
    /// This machine can't decode in real time.
    pub overloaded: Box<dyn Fn() + Send>,
    /// A new picture is ready.
    pub repaint: Box<dyn Fn() + Send>,
}

#[derive(Default)]
struct Shared {
    picture: Mutex<Option<Picture>>,
    counters: Mutex<Counters>,
}

/// Running totals for "Estatísticas"; the frame rates come from two readings apart.
#[derive(Debug, Clone, Copy, Default)]
pub struct Counters {
    pub received: u64,
    pub shown: u64,
    pub held: u32,
    pub dropped: u32,
    pub decode_lag_ms: f32,
    pub overloads: u32,
    pub catch_ups: u32,
    pub waiting_for_keyframe: bool,
    pub resolution: Option<(usize, usize)>,
    pub errors: u32,
}

impl Counters {
    /// The rates between an earlier reading and this one.
    pub fn stats(&self, earlier: Option<(Counters, Instant)>, now: Instant) -> VideoStats {
        let rate = |now_count: u64, then_count: u64, then: Instant| {
            let seconds = now.duration_since(then).as_secs_f32();
            if seconds > 0.0 {
                now_count.saturating_sub(then_count) as f32 / seconds
            } else {
                0.0
            }
        };
        let (shown_fps, received_fps) = earlier.map_or((0.0, 0.0), |(then, at)| {
            (
                rate(self.shown, then.shown, at),
                rate(self.received, then.received, at),
            )
        });
        VideoStats {
            shown_fps,
            received_fps,
            buffered_chunks: self.held,
            dropped_frames: self.dropped,
            decode_lag_ms: self.decode_lag_ms,
            overloads: self.overloads,
            catch_ups: self.catch_ups,
            waiting_for_keyframe: self.waiting_for_keyframe,
            resolution: self.resolution,
            decoder_errors: self.errors,
        }
    }
}

pub struct VideoPipeline {
    sender: Option<Sender<Input>>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl VideoPipeline {
    pub fn start(clock: Arc<MediaClock>, hooks: Hooks) -> Self {
        let (sender, inputs) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let worker = Worker {
            inputs,
            clock,
            hooks,
            shared: Arc::clone(&shared),
            held: VecDeque::new(),
            awaiting_keyframe: true,
            last_ask: None,
        };
        let thread = std::thread::Builder::new()
            .name("janja-video".into())
            .spawn(move || worker.run())
            .ok();
        Self {
            sender: Some(sender),
            shared,
            thread,
        }
    }

    /// A sender for the network side; chunks go straight to the thread.
    pub fn feeder(&self) -> Option<VideoFeeder> {
        self.sender.clone().map(VideoFeeder)
    }

    pub fn restart(&self) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(Input::Restart);
        }
    }

    pub fn counters(&self) -> Counters {
        self.shared
            .counters
            .lock()
            .map(|counters| *counters)
            .unwrap_or_default()
    }

    /// The newest decoded picture, if one arrived since the last call.
    /// The newest picture, for a window drawing on its own (picture-in-picture).
    pub fn source(&self) -> PictureSource {
        PictureSource(Arc::clone(&self.shared))
    }
}

/// Where a decoded picture waits, readable from any thread.
#[derive(Clone)]
pub struct PictureSource(Arc<Shared>);

impl PictureSource {
    pub fn take(&self) -> Option<Picture> {
        self.0.picture.lock().ok()?.take()
    }
}

impl Drop for VideoPipeline {
    fn drop(&mut self) {
        // Closing the channel ends the thread once the feeders are gone too; it holds
        // nothing worth waiting for, so it is not joined.
        self.sender = None;
        drop(self.thread.take());
    }
}

#[derive(Clone)]
pub struct VideoFeeder(Sender<Input>);

impl VideoFeeder {
    pub fn push(&self, chunk: Chunk) {
        let _ = self.0.send(Input::Chunk(chunk));
    }
}

struct Worker {
    inputs: Receiver<Input>,
    clock: Arc<MediaClock>,
    hooks: Hooks,
    shared: Arc<Shared>,
    held: VecDeque<Chunk>,
    awaiting_keyframe: bool,
    last_ask: Option<i64>,
}

impl Worker {
    fn run(mut self) {
        let mut decoder = match H264Decoder::new() {
            Ok(decoder) => decoder,
            Err(error) => {
                eprintln!("janja: sem decodificador de vídeo: {error:#}");
                return;
            }
        };
        self.ask_for_keyframe();
        loop {
            match self.inputs.recv_timeout(TICK) {
                Ok(Input::Chunk(chunk)) => self.hold(chunk, &mut decoder),
                Ok(Input::Restart) => self.start_over(&mut decoder),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.decode_due(&mut decoder);
            if self.awaiting_keyframe
                && self
                    .last_ask
                    .is_none_or(|at| mono_us() - at >= KEYFRAME_REASK_US)
            {
                self.ask_for_keyframe();
            }
        }
    }

    fn ask_for_keyframe(&mut self) {
        self.last_ask = Some(mono_us());
        (self.hooks.keyframe_needed)();
    }

    fn count(&self, change: impl FnOnce(&mut Counters)) {
        if let Ok(mut counters) = self.shared.counters.lock() {
            change(&mut counters);
            counters.held = self.held.len() as u32;
            counters.waiting_for_keyframe = self.awaiting_keyframe;
        }
    }

    fn start_over(&mut self, decoder: &mut H264Decoder) {
        let dropped = self.held.len() as u32;
        self.count(|c| c.dropped += dropped);
        self.held.clear();
        decoder.flush();
        self.awaiting_keyframe = true;
        self.ask_for_keyframe();
    }

    fn hold(&mut self, chunk: Chunk, decoder: &mut H264Decoder) {
        self.count(|c| c.received += 1);
        if chunk.lost_before && !self.awaiting_keyframe {
            // Every delta after a lost one would decode into corruption.
            self.held.clear();
            decoder.flush();
            self.awaiting_keyframe = true;
        }
        if self.awaiting_keyframe {
            if !chunk.key_frame {
                return;
            }
            self.awaiting_keyframe = false;
            self.held.clear();
        }
        self.held.push_back(chunk);
        let span = match (self.held.front(), self.held.back()) {
            (Some(first), Some(last)) => last.timestamp_us - first.timestamp_us,
            _ => 0,
        };
        if span > MAX_SPAN_US {
            self.count(|c| c.catch_ups += 1);
            self.start_over(decoder);
        }
        self.count(|_| {});
    }

    fn decode_due(&mut self, decoder: &mut H264Decoder) {
        while let Some(front) = self.held.front() {
            let now = self.clock.now_us();
            if now.is_some_and(|now| front.timestamp_us > now + DECODE_AHEAD_US) {
                return;
            }
            if now.is_some_and(|now| now - front.timestamp_us > MAX_LATE_US) {
                (self.hooks.overloaded)();
                self.count(|c| c.overloads += 1);
                self.start_over(decoder);
                return;
            }
            let Some(chunk) = self.held.pop_front() else {
                return;
            };
            let started = Instant::now();
            let decoded = decoder.decode(&chunk.data, chunk.timestamp_us);
            let lag = started.elapsed().as_secs_f32() * 1000.0;
            self.count(|c| c.decode_lag_ms = lag);
            match decoded {
                Ok(pictures) => self.show(pictures),
                Err(error) => {
                    self.count(|c| c.errors += 1);
                    eprintln!("janja: erro ao decodificar vídeo: {error:#}");
                    self.start_over(decoder);
                    return;
                }
            }
        }
    }

    fn show(&self, pictures: Vec<Picture>) {
        let Some(newest) = pictures.into_iter().last() else {
            return;
        };
        let size = (newest.width, newest.height);
        self.count(|c| {
            c.shown += 1;
            c.resolution = Some(size);
        });
        if let Ok(mut slot) = self.shared.picture.lock() {
            *slot = Some(newest);
        }
        (self.hooks.repaint)();
    }
}
