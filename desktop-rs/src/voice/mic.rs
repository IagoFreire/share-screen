//! The microphone (micInput.ts + micCapture.ts + micTest.ts): captured, turned mono at
//! 48 kHz, cleaned by RNNoise when it's on, set to its volume and measured; the gate lets
//! through only what's at least the sensitivity. In a room that goes out as 20 ms Opus
//! packets; in the test it plays back on your own output.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, StreamTrait};
use nnnoiseless::DenoiseState;

use super::devices::{self, DeviceKind};
use super::level::{VoiceGate, db_of_rms, level_of_db, rms_of};
use super::playback::Source;
use super::protocol::{BITRATE_KBPS, SAMPLE_RATE};
use super::resample::Resampler;

/// RNNoise works on 10 ms frames, which is also the meter's and the gate's pace.
const FRAME: usize = DenoiseState::FRAME_SIZE;
const PACKET_SAMPLES: usize = FRAME * 2;
const MAX_PACKET_BYTES: usize = 4000;
/// RNNoise expects 16-bit sample values.
const PCM_SCALE: f32 = 32_768.0;
/// The test's gate opens and closes over ~10 ms instead of clicking.
const TEST_FADE: f32 = 1.0 / (0.01 * SAMPLE_RATE as f32);
/// The test plays back no more than this behind.
const TEST_MAX_QUEUED: usize = SAMPLE_RATE as usize / 5;
const POLL: Duration = Duration::from_millis(50);

pub struct MicOptions {
    pub device: Option<String>,
    pub noise_suppression: bool,
    pub gain: f32,
    pub sensitivity_db: f32,
}

/// Where the gated sound goes.
pub enum MicSink {
    /// Opus packets for the room, with the time they were captured (ms since 1970).
    Send(Box<dyn FnMut(Vec<u8>, f64) + Send>),
    /// The microphone test: you hear yourself as the others would.
    Test(Arc<Mutex<TestQueue>>),
}

#[derive(Default)]
struct Controls {
    muted: AtomicBool,
    gain: AtomicU32,
    sensitivity: AtomicU32,
    level: AtomicU32,
    transmitting: AtomicBool,
}

fn load(value: &AtomicU32) -> f32 {
    f32::from_bits(value.load(Ordering::Relaxed))
}

fn store(target: &AtomicU32, value: f32) {
    target.store(value.to_bits(), Ordering::Relaxed);
}

/// A running microphone; dropping it closes it.
pub struct Mic {
    controls: Arc<Controls>,
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Mic {
    pub fn start(options: MicOptions, sink: MicSink) -> Result<Self> {
        let controls = Arc::new(Controls::default());
        store(&controls.gain, options.gain);
        store(&controls.sensitivity, options.sensitivity_db);
        let thread_controls = controls.clone();
        let (stop, stopped) = channel();
        let (ready, started) = channel();
        let thread = std::thread::Builder::new()
            .name("voice-mic".into())
            .spawn(move || {
                let (samples_out, samples) = channel::<Vec<f32>>();
                let (stream, rate) = match open(options.device.as_deref(), samples_out) {
                    Ok(opened) => opened,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let _ = ready.send(Ok(()));
                let mut processor =
                    Processor::new(rate, options.noise_suppression, thread_controls, sink);
                loop {
                    match samples.recv_timeout(POLL) {
                        Ok(chunk) => processor.push(&chunk),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    if stopped.try_recv().is_ok() {
                        break;
                    }
                }
                drop(stream);
            })?;
        started.recv().context("o microfone não abriu")??;
        Ok(Self {
            controls,
            stop,
            thread: Some(thread),
        })
    }

    pub fn set_muted(&self, muted: bool) {
        self.controls.muted.store(muted, Ordering::Relaxed);
        if muted {
            self.controls.transmitting.store(false, Ordering::Relaxed);
        }
    }

    pub fn set_gain(&self, gain: f32) {
        store(&self.controls.gain, gain);
    }

    pub fn set_sensitivity(&self, db: f32) {
        store(&self.controls.sensitivity, db);
    }

    /// 0 to 1, after the volume: the meter under the sensitivity mark.
    pub fn input_level(&self) -> f32 {
        load(&self.controls.level)
    }

    /// Sound is going out right now: your own ring lights up.
    pub fn transmitting(&self) -> bool {
        self.controls.transmitting.load(Ordering::Relaxed)
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The input stream, delivering mono chunks at the device's rate.
fn open(device: Option<&str>, out: Sender<Vec<f32>>) -> Result<(cpal::Stream, u32)> {
    let device =
        devices::open(DeviceKind::Input, device).ok_or_else(|| anyhow!("nenhum microfone"))?;
    let supported = device.default_input_config()?;
    let config: cpal::StreamConfig = supported.config();
    let rate = config.sample_rate;
    let channels = usize::from(config.channels.max(1));
    let mono = move |frames: &mut dyn Iterator<Item = f32>| -> Vec<f32> {
        let all: Vec<f32> = frames.collect();
        all.chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
            .collect()
    };
    let on_error = |error| eprintln!("janja: erro no microfone: {error}");
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _| {
                let _ = out.send(mono(&mut data.iter().copied()));
            },
            on_error,
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _| {
                let _ = out.send(mono(
                    &mut data.iter().map(|sample| f32::from(*sample) / PCM_SCALE),
                ));
            },
            on_error,
            None,
        )?,
        other => return Err(anyhow!("formato de som sem suporte: {other:?}")),
    };
    stream.play()?;
    Ok((stream, rate))
}

struct Processor {
    resampler: Resampler,
    resampled: Vec<f32>,
    pending: VecDeque<f32>,
    denoise: Option<Box<DenoiseState<'static>>>,
    frame: Vec<f32>,
    cleaned: Vec<f32>,
    gate: VoiceGate,
    started: Instant,
    controls: Arc<Controls>,
    sink: Sink,
}

enum Sink {
    Send {
        encoder: opus::Encoder,
        pcm: Vec<f32>,
        captured_ms: f64,
        packet: Vec<u8>,
        deliver: Box<dyn FnMut(Vec<u8>, f64) + Send>,
    },
    Test {
        queue: Arc<Mutex<TestQueue>>,
        open: f32,
    },
}

fn epoch_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

impl Processor {
    fn new(rate: u32, noise_suppression: bool, controls: Arc<Controls>, sink: MicSink) -> Self {
        let sink = match sink {
            MicSink::Send(deliver) => {
                let mut encoder =
                    opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Audio)
                        .expect("Opus encoder");
                let _ = encoder.set_bitrate(opus::Bitrate::Bits(BITRATE_KBPS * 1000));
                Sink::Send {
                    encoder,
                    pcm: Vec::with_capacity(PACKET_SAMPLES),
                    captured_ms: 0.0,
                    packet: vec![0; MAX_PACKET_BYTES],
                    deliver,
                }
            }
            MicSink::Test(queue) => Sink::Test { queue, open: 0.0 },
        };
        Self {
            resampler: Resampler::new(rate, SAMPLE_RATE),
            resampled: Vec::new(),
            pending: VecDeque::new(),
            denoise: noise_suppression.then(DenoiseState::new),
            frame: vec![0.0; FRAME],
            cleaned: vec![0.0; FRAME],
            gate: VoiceGate::default(),
            started: Instant::now(),
            controls,
            sink,
        }
    }

    fn push(&mut self, chunk: &[f32]) {
        self.resampled.clear();
        self.resampler.process(chunk, &mut self.resampled);
        self.pending.extend(&self.resampled);
        while self.pending.len() >= FRAME {
            for (target, sample) in self.frame.iter_mut().zip(self.pending.drain(..FRAME)) {
                *target = sample;
            }
            self.process_frame();
        }
    }

    fn process_frame(&mut self) {
        if let Some(denoise) = self.denoise.as_mut() {
            for sample in &mut self.frame {
                *sample *= PCM_SCALE;
            }
            denoise.process_frame(&mut self.cleaned, &self.frame);
            for (target, sample) in self.frame.iter_mut().zip(&self.cleaned) {
                *target = sample / PCM_SCALE;
            }
        }
        let gain = load(&self.controls.gain);
        for sample in &mut self.frame {
            *sample *= gain;
        }
        let db = db_of_rms(rms_of(&self.frame));
        store(&self.controls.level, level_of_db(db));
        let now = self.started.elapsed().as_secs_f64() * 1000.0;
        let open = self.gate.pass(db, load(&self.controls.sensitivity), now);
        let muted = self.controls.muted.load(Ordering::Relaxed);
        let sending = open && !muted;
        self.controls.transmitting.store(sending, Ordering::Relaxed);
        match &mut self.sink {
            Sink::Send {
                encoder,
                pcm,
                captured_ms,
                packet,
                deliver,
            } => {
                if !sending {
                    pcm.clear();
                    return;
                }
                if pcm.is_empty() {
                    *captured_ms = epoch_ms();
                }
                pcm.extend_from_slice(&self.frame);
                if pcm.len() < PACKET_SAMPLES {
                    return;
                }
                if let Ok(size) = encoder.encode_float(pcm, packet) {
                    deliver(packet[..size].to_vec(), *captured_ms);
                }
                pcm.clear();
            }
            Sink::Test { queue, open: shown } => {
                let target = if open { 1.0 } else { 0.0 };
                let Ok(mut queue) = queue.lock() else {
                    return;
                };
                for sample in &self.frame {
                    *shown += (target - *shown) * TEST_FADE;
                    queue.push(sample * *shown);
                }
            }
        }
    }
}

/// The microphone test's sound on its way to the output.
#[derive(Default)]
pub struct TestQueue {
    samples: VecDeque<f32>,
}

impl TestQueue {
    fn push(&mut self, sample: f32) {
        self.samples.push_back(sample);
        if self.samples.len() > TEST_MAX_QUEUED {
            self.samples.pop_front();
        }
    }
}

impl Source for TestQueue {
    fn fill(&mut self, out: &mut [f32]) {
        for target in out.iter_mut() {
            *target = self.samples.pop_front().unwrap_or(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn processor(sensitivity_db: f32, sink: MicSink) -> Processor {
        let controls = Arc::new(Controls::default());
        store(&controls.gain, 1.0);
        store(&controls.sensitivity, sensitivity_db);
        Processor::new(SAMPLE_RATE, false, controls, sink)
    }

    fn tone(amplitude: f32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|i| amplitude * (i as f32 * 0.05).sin())
            .collect()
    }

    #[test]
    fn speech_above_the_mark_goes_out_as_20_ms_packets() {
        let packets = Arc::new(Mutex::new(Vec::new()));
        let seen = packets.clone();
        let mut mic = processor(
            -50.0,
            MicSink::Send(Box::new(move |packet, _| seen.lock().unwrap().push(packet))),
        );
        mic.push(&tone(0.3, 4800));
        assert_eq!(packets.lock().unwrap().len(), 5);
        assert!(mic.controls.transmitting.load(Ordering::Relaxed));
        assert!(load(&mic.controls.level) > 0.5);
    }

    #[test]
    fn quiet_or_muted_sends_nothing() {
        let packets = Arc::new(Mutex::new(0));
        let seen = packets.clone();
        let mut mic = processor(
            -20.0,
            MicSink::Send(Box::new(move |_, _| *seen.lock().unwrap() += 1)),
        );
        mic.push(&tone(0.001, 4800));
        mic.controls.muted.store(true, Ordering::Relaxed);
        mic.push(&tone(0.5, 4800));
        assert_eq!(*packets.lock().unwrap(), 0);
    }

    #[test]
    fn the_test_plays_back_what_passes_the_gate() {
        let queue = Arc::new(Mutex::new(TestQueue::default()));
        let mut mic = processor(-50.0, MicSink::Test(queue.clone()));
        mic.push(&tone(0.3, 4800));
        let mut out = vec![0.0; 4800];
        queue.lock().unwrap().fill(&mut out);
        assert!(out[2000..].iter().any(|sample| sample.abs() > 0.1));
    }

    #[test]
    fn rnnoise_runs_on_10_ms_frames() {
        assert_eq!(FRAME, 480);
        let controls = Arc::new(Controls::default());
        store(&controls.gain, 1.0);
        store(&controls.sensitivity, -80.0);
        let mut mic = Processor::new(
            SAMPLE_RATE,
            true,
            controls,
            MicSink::Send(Box::new(|_, _| {})),
        );
        mic.push(&tone(0.3, 4800));
        assert!(load(&mic.controls.level) >= 0.0);
    }

    #[test]
    #[ignore = "needs a microphone"]
    fn opens_this_pcs_microphone() {
        let mic = Mic::start(
            MicOptions {
                device: None,
                noise_suppression: true,
                gain: 1.0,
                sensitivity_db: -50.0,
            },
            MicSink::Send(Box::new(|_, _| {})),
        )
        .expect("microphone");
        std::thread::sleep(Duration::from_millis(500));
        println!("level {}", mic.input_level());
    }
}
