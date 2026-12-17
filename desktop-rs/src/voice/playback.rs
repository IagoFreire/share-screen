//! Hearing a voice room (voicePlayback.ts): each seat's Opus packets decoded into its own
//! queue, held 80 ms against uneven arrival, played at that person's volume, mixed, and
//! kept under a limiter so several people at 200 % don't clip. Deafening silences it all.

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, StreamTrait};

use super::devices::{self, DeviceKind};
use super::level::{db_of_rms, level_of_db, rms_of};
use super::protocol::SAMPLE_RATE;
use super::resample::Resampler;

/// `JITTER_BUFFER_SECONDS`.
const JITTER_SAMPLES: usize = SAMPLE_RATE as usize * 80 / 1000;
/// Queued past this, a voice skips back to the jitter buffer: it fell behind.
const MAX_QUEUED_SAMPLES: usize = SAMPLE_RATE as usize * 300 / 1000;
const MAX_PACKET_SAMPLES: usize = 5760;
/// The limiter (the DynamicsCompressor today): -3 dB, 20:1, 3 ms attack, 100 ms release.
const LIMIT_THRESHOLD: f32 = 0.708;
const LIMIT_RATIO: f32 = 20.0;
const ATTACK: f32 = 1.0 - 1.0 / (0.003 * SAMPLE_RATE as f32);
const RELEASE: f32 = 1.0 - 1.0 / (0.1 * SAMPLE_RATE as f32);

/// Something that writes 48 kHz mono for an output.
pub trait Source: Send {
    fn fill(&mut self, out: &mut [f32]);
}

struct Voice {
    decoder: opus::Decoder,
    queue: VecDeque<f32>,
    playing: bool,
    volume: f32,
    /// Of the last block played, before the volume: who is talking.
    level: f32,
}

impl Voice {
    fn new(volume: f32) -> Result<Self> {
        Ok(Self {
            decoder: opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).context("Opus")?,
            queue: VecDeque::new(),
            playing: false,
            volume,
            level: 0.0,
        })
    }

    fn push(&mut self, packet: &[u8]) {
        let mut pcm = [0f32; MAX_PACKET_SAMPLES];
        if let Ok(samples) = self.decoder.decode_float(packet, &mut pcm, false) {
            self.queue.extend(&pcm[..samples]);
        }
        let excess = self.queue.len().saturating_sub(MAX_QUEUED_SAMPLES);
        if excess > 0 {
            let keep = JITTER_SAMPLES.min(self.queue.len());
            self.queue.drain(..self.queue.len() - keep);
        }
    }

    /// Adds this voice into `mix`; quiet until the jitter buffer filled, again after it ran dry.
    fn mix_into(&mut self, mix: &mut [f32], block: &mut Vec<f32>) {
        if !self.playing && self.queue.len() >= JITTER_SAMPLES {
            self.playing = true;
        }
        block.clear();
        if self.playing {
            let take = mix.len().min(self.queue.len());
            block.extend(self.queue.drain(..take));
            if self.queue.is_empty() {
                self.playing = false;
            }
        }
        self.level = level_of_db(db_of_rms(rms_of(block)));
        for (target, sample) in mix.iter_mut().zip(block.iter()) {
            *target += sample * self.volume;
        }
    }
}

/// Every seat's voice, mixed.
pub struct Mixer {
    voices: BTreeMap<u8, Voice>,
    volumes: BTreeMap<u8, f32>,
    deafened: bool,
    envelope: f32,
    block: Vec<f32>,
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            voices: BTreeMap::new(),
            volumes: BTreeMap::new(),
            deafened: false,
            envelope: 0.0,
            block: Vec::new(),
        }
    }
}

impl Mixer {
    pub fn push(&mut self, slot: u8, packet: &[u8]) {
        if !self.voices.contains_key(&slot) {
            let volume = self.volumes.get(&slot).copied().unwrap_or(1.0);
            match Voice::new(volume) {
                Ok(voice) => {
                    self.voices.insert(slot, voice);
                }
                Err(error) => {
                    eprintln!("Voice decoder: {error}");
                    return;
                }
            }
        }
        if let Some(voice) = self.voices.get_mut(&slot) {
            voice.push(packet);
        }
    }

    pub fn level_of(&self, slot: u8) -> f32 {
        self.voices.get(&slot).map_or(0.0, |voice| voice.level)
    }

    pub fn set_volume(&mut self, slot: u8, volume: f32) {
        self.volumes.insert(slot, volume);
        if let Some(voice) = self.voices.get_mut(&slot) {
            voice.volume = volume;
        }
    }

    /// Forgets the seats nobody sits in any more.
    pub fn keep_only(&mut self, slots: &[u8]) {
        self.voices.retain(|slot, _| slots.contains(slot));
        self.volumes.retain(|slot, _| slots.contains(slot));
    }

    pub fn set_deafened(&mut self, deafened: bool) {
        self.deafened = deafened;
    }

    pub fn clear(&mut self) {
        self.voices.clear();
        self.volumes.clear();
    }

    fn limit(&mut self, mix: &mut [f32]) {
        for sample in mix.iter_mut() {
            let peak = sample.abs();
            let coefficient = if peak > self.envelope {
                ATTACK
            } else {
                RELEASE
            };
            self.envelope = peak + coefficient * (self.envelope - peak);
            if self.envelope > LIMIT_THRESHOLD {
                let over_db = 20.0 * (self.envelope / LIMIT_THRESHOLD).log10();
                let reduction_db = over_db * (1.0 - 1.0 / LIMIT_RATIO);
                *sample *= 10f32.powf(-reduction_db / 20.0);
            }
        }
    }
}

impl Source for Mixer {
    fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let mut block = std::mem::take(&mut self.block);
        for voice in self.voices.values_mut() {
            voice.mix_into(out, &mut block);
        }
        self.block = block;
        if self.deafened {
            out.fill(0.0);
        }
        self.limit(out);
    }
}

/// A 48 kHz mono source played on an output device; dropping it stops.
pub struct Output {
    stop: std::sync::mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Output {
    /// `device` is a saved id from `devices::list`; a missing one falls back to Windows' default.
    pub fn start(device: Option<&str>, source: Arc<Mutex<dyn Source>>) -> Result<Self> {
        let device = device.map(str::to_owned);
        let (stop, stopped) = channel();
        let (ready, started) = channel();
        let thread = std::thread::Builder::new()
            .name("voice-output".into())
            .spawn(move || match open(device.as_deref(), source) {
                Ok(stream) => {
                    let _ = ready.send(Ok(()));
                    hold(&stream, &stopped);
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            })?;
        started.recv().context("a saída de som não começou")??;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Keeps the stream (which can't leave its thread) alive until told to stop.
fn hold(_stream: &cpal::Stream, stopped: &Receiver<()>) {
    let _ = stopped.recv();
}

fn open(device: Option<&str>, source: Arc<Mutex<dyn Source>>) -> Result<cpal::Stream> {
    let device =
        devices::open(DeviceKind::Output, device).ok_or_else(|| anyhow!("nenhuma saída de som"))?;
    let supported = device.default_output_config()?;
    let config: cpal::StreamConfig = supported.config();
    let channels = usize::from(config.channels.max(1));
    let mut resampler = Resampler::new(SAMPLE_RATE, config.sample_rate);
    let mut pending: VecDeque<f32> = VecDeque::new();
    let mut voice = Vec::new();
    let mut resampled = Vec::new();
    let mut fill = move |out: &mut [f32]| {
        let frames = out.len() / channels;
        while pending.len() < frames {
            voice.resize(480, 0.0);
            if let Ok(mut source) = source.lock() {
                source.fill(&mut voice);
            } else {
                voice.fill(0.0);
            }
            resampled.clear();
            resampler.process(&voice, &mut resampled);
            pending.extend(&resampled);
        }
        for frame in out.chunks_mut(channels) {
            let sample = pending.pop_front().unwrap_or(0.0);
            frame.fill(sample);
        }
    };
    let on_error = |error| eprintln!("janja: erro na saída de voz: {error}");
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_output_stream(
            config,
            move |out: &mut [f32], _| fill(out),
            on_error,
            None,
        )?,
        cpal::SampleFormat::I16 => {
            let mut scratch = Vec::new();
            device.build_output_stream(
                config,
                move |out: &mut [i16], _| {
                    scratch.resize(out.len(), 0.0);
                    fill(&mut scratch);
                    for (target, sample) in out.iter_mut().zip(&scratch) {
                        *target = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
                    }
                },
                on_error,
                None,
            )?
        }
        other => return Err(anyhow!("formato de som sem suporte: {other:?}")),
    };
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(value: f32) -> Vec<u8> {
        let mut encoder =
            opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
        let pcm = vec![value; 960];
        encoder.encode_vec_float(&pcm, 4000).unwrap()
    }

    #[test]
    fn waits_for_the_jitter_buffer_then_plays() {
        let mut mixer = Mixer::default();
        let mut out = [0f32; 480];
        mixer.push(1, &packet(0.3));
        mixer.fill(&mut out);
        assert_eq!(mixer.level_of(1), 0.0);
        for _ in 0..4 {
            mixer.push(1, &packet(0.3));
        }
        mixer.fill(&mut out);
        assert!(mixer.level_of(1) > 0.0);
        assert!(out.iter().any(|sample| sample.abs() > 0.01));
    }

    #[test]
    fn deafened_hears_nothing_and_gone_seats_are_forgotten() {
        let mut mixer = Mixer::default();
        for _ in 0..5 {
            mixer.push(1, &packet(0.3));
        }
        mixer.set_deafened(true);
        let mut out = [0f32; 480];
        mixer.fill(&mut out);
        assert!(out.iter().all(|sample| *sample == 0.0));
        mixer.keep_only(&[]);
        assert_eq!(mixer.level_of(1), 0.0);
    }

    #[test]
    fn the_limiter_holds_loud_mixes_down() {
        let mut mixer = Mixer::default();
        let mut loud = vec![1.8f32; 4800];
        mixer.limit(&mut loud);
        assert!(loud[4000] < 1.0, "{}", loud[4000]);
        let mut quiet = vec![0.3f32; 480];
        Mixer::default().limit(&mut quiet);
        assert!(quiet.iter().all(|sample| (*sample - 0.3).abs() < 1e-6));
    }
}
