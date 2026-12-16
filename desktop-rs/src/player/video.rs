//! The picture's own thread (playback/videoDecodePipeline.ts): holds encoded chunks
//! until the clock reaches them, decodes them then, and leaves the newest picture for the
//! window to draw. Waiting happens on the small encoded chunks, not on decoded pictures,
//! which are 8 MB each at 1080p.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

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

    /// The newest decoded picture, if one arrived since the last call.
    pub fn take_picture(&self) -> Option<Picture> {
        self.shared.picture.lock().ok()?.take()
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

    fn start_over(&mut self, decoder: &mut H264Decoder) {
        self.held.clear();
        decoder.flush();
        self.awaiting_keyframe = true;
        self.ask_for_keyframe();
    }

    fn hold(&mut self, chunk: Chunk, decoder: &mut H264Decoder) {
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
            self.start_over(decoder);
        }
    }

    fn decode_due(&mut self, decoder: &mut H264Decoder) {
        while let Some(front) = self.held.front() {
            let now = self.clock.now_us();
            if now.is_some_and(|now| front.timestamp_us > now + DECODE_AHEAD_US) {
                return;
            }
            if now.is_some_and(|now| now - front.timestamp_us > MAX_LATE_US) {
                (self.hooks.overloaded)();
                self.start_over(decoder);
                return;
            }
            let Some(chunk) = self.held.pop_front() else {
                return;
            };
            match decoder.decode(&chunk.data, chunk.timestamp_us) {
                Ok(pictures) => self.show(pictures),
                Err(error) => {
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
        if let Ok(mut slot) = self.shared.picture.lock() {
            *slot = Some(newest);
        }
        (self.hooks.repaint)();
    }
}
