//! The video thread: capture → one converter and encoder per simulcast version → encoded
//! frames out. Each version keeps its own frame rate, pauses when nobody watches it, and
//! answers keyframe requests, even on a still screen that sends no new frames.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use super::capture::{Capture, Captured, Signal, Target};
use super::clock::{now_100ns, to_ms};
use super::convert::{Converter, Nv12Texture};
use super::encoder::Encoder;
use super::gpu::Gpu;
use super::mft::{Settings, hardware_encoders};
use super::quality::{Preset, encode_size_for};

/// A capture quiet for this long is a still screen: keyframes asked for are made from
/// the last picture instead of waiting for a new one.
const STALLED_AFTER: Duration = Duration::from_millis(200);
const IDLE_TICK: Duration = Duration::from_millis(100);
/// A failed encoder is rebuilt after this; the second failure in a row goes software.
const REBUILD_AFTER: Duration = Duration::from_millis(500);
const FAILURES_BEFORE_SOFTWARE: u32 = 2;
const FAILURES_BEFORE_GIVING_UP: u32 = 6;
/// Frames may come this much early and still count for the frame rate (a 60 Hz screen
/// never delivers exactly every 16.67 ms).
const FRAME_SLACK: f64 = 0.85;
/// The upload never takes a version below this share of its bitrate.
const MIN_BITRATE_SCALE: f64 = 0.1;

pub struct EncodedVideo {
    pub layer: usize,
    pub data: Vec<u8>,
    pub keyframe: bool,
    pub time_ms: f64,
}

pub enum VideoOutput {
    Frame(EncodedVideo),
    /// The window was closed or the monitor went away.
    SourceClosed,
    Failed(String),
}

struct Control {
    keyframe: Vec<AtomicBool>,
    paused: Vec<AtomicBool>,
    /// The share of each version's bitrate the upload allows, as `f32` bits.
    bitrate_scale: AtomicU32,
    stop: AtomicBool,
}

/// The running video thread; dropping it stops it.
pub struct Video {
    control: Arc<Control>,
    wake: Sender<Signal>,
    thread: Option<JoinHandle<()>>,
}

impl Video {
    /// Starts capturing `target`; returns once the capture runs, or why it can't.
    pub fn start(target: Target, layers: Vec<Preset>, out: Sender<VideoOutput>) -> Result<Self> {
        let control = Arc::new(Control {
            keyframe: layers.iter().map(|_| AtomicBool::new(true)).collect(),
            paused: layers.iter().map(|_| AtomicBool::new(false)).collect(),
            bitrate_scale: AtomicU32::new(1.0f32.to_bits()),
            stop: AtomicBool::new(false),
        });
        let (wake, signals) = channel();
        let (ready, started) = channel();
        let thread_control = control.clone();
        let thread_wake = wake.clone();
        let thread = std::thread::Builder::new()
            .name("live-video".into())
            .spawn(move || {
                let pipeline = Pipeline::new(target, layers, thread_wake, thread_control, out);
                match pipeline {
                    Ok(pipeline) => {
                        let _ = ready.send(Ok(()));
                        pipeline.run(&signals);
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
            })?;
        let video = Self {
            control,
            wake,
            thread: Some(thread),
        };
        started
            .recv()
            .context("a captura não começou")?
            .map(|()| video)
    }

    /// `None` asks every version.
    pub fn request_keyframe(&self, layer: Option<usize>) {
        for (index, flag) in self.control.keyframe.iter().enumerate() {
            if layer.is_none_or(|layer| layer == index) {
                flag.store(true, Ordering::Relaxed);
            }
        }
        let _ = self.wake.send(Signal::Wake);
    }

    /// Every version at this share of its bitrate (0.1 to 1).
    pub fn set_bitrate_scale(&self, scale: f64) {
        let scale = scale.clamp(MIN_BITRATE_SCALE, 1.0) as f32;
        self.control
            .bitrate_scale
            .store(scale.to_bits(), Ordering::Relaxed);
    }

    pub fn set_paused(&self, layer: usize, paused: bool) {
        if let Some(flag) = self.control.paused.get(layer) {
            let was = flag.swap(paused, Ordering::Relaxed);
            // Back from a pause: viewers need a keyframe to start on.
            if was && !paused {
                self.request_keyframe(Some(layer));
            }
        }
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
        let _ = self.wake.send(Signal::Wake);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Layer {
    preset: Preset,
    converter: Converter,
    encoder: Option<Encoder>,
    failures: u32,
    retry_at: Option<Instant>,
    last_sent_at: Option<Instant>,
    last_picture: Option<Nv12Texture>,
}

struct Pipeline {
    gpu: Gpu,
    capture: Capture,
    layers: Vec<Layer>,
    control: Arc<Control>,
    out: Sender<VideoOutput>,
    last_capture: Instant,
}

impl Pipeline {
    fn new(
        target: Target,
        presets: Vec<Preset>,
        wake: Sender<Signal>,
        control: Arc<Control>,
        out: Sender<VideoOutput>,
    ) -> Result<Self> {
        let adapter = hardware_encoders()
            .first()
            .and_then(|choice| choice.adapter);
        let gpu = Gpu::new(adapter)?;
        let capture = Capture::start(&gpu, target, wake)?;
        let layers = presets
            .into_iter()
            .map(|preset| {
                Ok(Layer {
                    preset,
                    converter: Converter::new(&gpu)?,
                    encoder: None,
                    failures: 0,
                    retry_at: None,
                    last_sent_at: None,
                    last_picture: None,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            gpu,
            capture,
            layers,
            control,
            out,
            last_capture: Instant::now(),
        })
    }

    fn run(mut self, signals: &Receiver<Signal>) {
        while !self.control.stop.load(Ordering::Relaxed) {
            let outcome = match signals.recv_timeout(IDLE_TICK) {
                Ok(Signal::FrameReady) => self.on_frame(),
                Ok(Signal::SourceClosed) => {
                    let _ = self.out.send(VideoOutput::SourceClosed);
                    return;
                }
                Ok(Signal::Wake) | Err(RecvTimeoutError::Timeout) => self.on_idle(),
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if let Err(error) = outcome {
                let _ = self.out.send(VideoOutput::Failed(format!("{error:#}")));
                return;
            }
        }
    }

    fn on_frame(&mut self) -> Result<()> {
        let Some(captured) = self.capture.latest().context("captura")? else {
            return Ok(());
        };
        self.last_capture = Instant::now();
        for index in 0..self.layers.len() {
            if self.control.paused[index].load(Ordering::Relaxed) || !self.due(index) {
                continue;
            }
            self.encode_captured(index, &captured)?;
        }
        Ok(())
    }

    /// Whether this version's frame rate allows another frame now.
    fn due(&self, index: usize) -> bool {
        let layer = &self.layers[index];
        let interval = Duration::from_secs_f64(FRAME_SLACK / f64::from(layer.preset.fps.max(1)));
        layer
            .last_sent_at
            .is_none_or(|sent| sent.elapsed() >= interval)
    }

    fn encode_captured(&mut self, index: usize, captured: &Captured) -> Result<()> {
        let source = (captured.width, captured.height);
        let preset = self.layers[index].preset;
        let (width, height) = encode_size_for(source, preset.height, preset.fps);
        let scale = f32::from_bits(self.control.bitrate_scale.load(Ordering::Relaxed));
        let settings = Settings {
            width,
            height,
            fps: preset.fps,
            bitrate_kbps: ((preset.bitrate_kbps as f32 * scale).round() as u32).max(1),
        };
        if !self.ready_encoder(index, settings)? {
            return Ok(());
        }
        let layer = &mut self.layers[index];
        let picture = layer
            .converter
            .convert(&captured.texture, source, (width, height))?;
        layer.last_picture = Some(picture.clone());
        self.encode(index, &picture, captured.time_100ns)
    }

    /// Makes sure the version has a working encoder of these settings that takes a
    /// picture now; false skips this frame.
    fn ready_encoder(&mut self, index: usize, settings: Settings) -> Result<bool> {
        let layer = &mut self.layers[index];
        // Only the bitrate moved: the running encoder takes it, where it can.
        if let Some(encoder) = layer.encoder.as_mut() {
            let current = encoder.settings();
            let same_shape = Settings {
                bitrate_kbps: settings.bitrate_kbps,
                ..current
            } == settings;
            if same_shape && current.bitrate_kbps != settings.bitrate_kbps {
                let _ = encoder.set_bitrate(settings.bitrate_kbps);
            }
        }
        if layer
            .encoder
            .as_ref()
            .is_some_and(|encoder| encoder.settings() != settings)
        {
            layer.encoder = None;
            self.control.keyframe[index].store(true, Ordering::Relaxed);
        }
        if layer.encoder.is_none() {
            if layer.retry_at.is_some_and(|at| Instant::now() < at) {
                return Ok(false);
            }
            let software = layer.failures >= FAILURES_BEFORE_SOFTWARE;
            match new_encoder(&self.gpu, settings, software) {
                Ok(encoder) => layer.encoder = Some(encoder),
                Err(error) => return self.failed(index, error).map(|()| false),
            }
        }
        let accepting = layer.encoder.as_mut().map(Encoder::can_accept);
        match accepting {
            Some(Ok(accepting)) => {
                self.forward(index);
                Ok(accepting)
            }
            Some(Err(error)) => self.failed(index, error).map(|()| false),
            None => Ok(false),
        }
    }

    fn encode(&mut self, index: usize, picture: &Nv12Texture, time_100ns: i64) -> Result<()> {
        let keyframe = self.control.keyframe[index].swap(false, Ordering::Relaxed);
        let layer = &mut self.layers[index];
        let Some(encoder) = layer.encoder.as_mut() else {
            return Ok(());
        };
        if let Err(error) = encoder.encode(&self.gpu, picture, time_100ns, keyframe) {
            if keyframe {
                self.control.keyframe[index].store(true, Ordering::Relaxed);
            }
            return self.failed(index, error);
        }
        layer.last_sent_at = Some(Instant::now());
        layer.failures = 0;
        self.forward(index);
        Ok(())
    }

    /// An encoder that failed is dropped and rebuilt a moment later; one that keeps
    /// failing ends the live.
    fn failed(&mut self, index: usize, error: anyhow::Error) -> Result<()> {
        let layer = &mut self.layers[index];
        layer.encoder = None;
        layer.failures += 1;
        layer.retry_at = Some(Instant::now() + REBUILD_AFTER);
        self.control.keyframe[index].store(true, Ordering::Relaxed);
        if layer.failures >= FAILURES_BEFORE_GIVING_UP {
            return Err(error.context("o codificador de vídeo falhou"));
        }
        Ok(())
    }

    fn forward(&mut self, index: usize) {
        let Some(encoder) = self.layers[index].encoder.as_mut() else {
            return;
        };
        for frame in encoder.take() {
            let _ = self.out.send(VideoOutput::Frame(EncodedVideo {
                layer: index,
                data: frame.data,
                keyframe: frame.keyframe,
                time_ms: to_ms(frame.time_100ns),
            }));
        }
    }

    /// Between frames: collects late output, and on a still screen answers keyframe
    /// requests from the last picture.
    fn on_idle(&mut self) -> Result<()> {
        let stalled = self.last_capture.elapsed() >= STALLED_AFTER;
        for index in 0..self.layers.len() {
            let paused = self.control.paused[index].load(Ordering::Relaxed);
            let wants_key = self.control.keyframe[index].load(Ordering::Relaxed);
            let layer = &mut self.layers[index];
            if let Some(encoder) = layer.encoder.as_mut() {
                match encoder.can_accept() {
                    Ok(accepting) => {
                        self.forward(index);
                        let layer = &self.layers[index];
                        if accepting
                            && stalled
                            && wants_key
                            && !paused
                            && let Some(picture) = layer.last_picture.clone()
                        {
                            self.encode(index, &picture, now_100ns())?;
                        }
                    }
                    Err(error) => self.failed(index, error)?,
                }
            }
        }
        Ok(())
    }
}

/// The GPU's encoder on the device's adapter, or Windows' software one.
fn new_encoder(gpu: &Gpu, settings: Settings, software: bool) -> Result<Encoder> {
    if !software {
        let choice = hardware_encoders()
            .into_iter()
            .find(|choice| gpu.adapter.is_none() || choice.adapter == gpu.adapter);
        if let Some(choice) = choice
            && let Ok(encoder) = Encoder::hardware(&choice, gpu, settings)
        {
            return Ok(encoder);
        }
    }
    Encoder::software(settings)
}
