//! The live's sound (playback/audioDecodePipeline.ts): Opus packets are decoded as they
//! arrive, queued `LEAD` deep against uneven arrivals, and played through the default
//! output device. What is being played is reported to the clock, which the picture
//! follows.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::admin::AudioStats;
use super::clock::{LEAD_US, MediaClock};
#[cfg(test)]
use super::clock::CONTROL_LEAD_US;

/// Opus always decodes at 48 kHz here; the device's own rate is reached by resampling.
const DECODE_RATE: u32 = 48_000;
/// `AUDIO_MAX_DRIFT_SECONDS`: queued past this, the sound skips back to the lead. 500 ms
/// past the usual 300 ms lead, and in proportion to a shorter one.
fn max_queued_us(lead_us: i64) -> i64 {
    lead_us * 8 / 3
}
/// The longest Opus packet (120 ms) at 48 kHz, per channel.
const MAX_PACKET_FRAMES: usize = 5760;
/// `MAX_VOLUME`: the slider goes to 200 %.
pub const MAX_VOLUME: f32 = 2.0;

/// Decoded sound waiting to be played, interleaved at `channels`.
pub struct PcmQueue {
    channels: usize,
    samples: VecDeque<f32>,
    /// Timestamp of the first queued frame.
    head_us: i64,
    playing: bool,
    /// Fraction of a frame already played, for resampling.
    position: f64,
    /// For "Estatísticas": times it ran dry, times it skipped back to live, and the
    /// loudest sample of the last block played.
    underruns: u32,
    catch_ups: u32,
    peak: f32,
    /// How much it holds before playing (the clock's lead).
    lead_us: i64,
}

fn frames_to_us(frames: usize) -> i64 {
    (frames as i64) * 1_000_000 / i64::from(DECODE_RATE)
}

fn us_to_frames(us: i64) -> usize {
    (us.max(0) * i64::from(DECODE_RATE) / 1_000_000) as usize
}

impl PcmQueue {
    pub fn new(channels: usize) -> Self {
        Self {
            channels: channels.max(1),
            samples: VecDeque::new(),
            head_us: 0,
            playing: false,
            position: 0.0,
            underruns: 0,
            catch_ups: 0,
            peak: 0.0,
            lead_us: LEAD_US,
        }
    }

    pub fn stats(&self) -> AudioStats {
        AudioStats {
            peak_db: 20.0 * self.peak.max(1e-30).log10(),
            lead_ms: self.queued_us() as f32 / 1000.0,
            underruns: self.underruns,
            catch_ups: self.catch_ups,
        }
    }

    fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    pub fn queued_us(&self) -> i64 {
        frames_to_us(self.frames())
    }

    pub fn push(&mut self, timestamp_us: i64, samples: &[f32]) {
        if self.samples.is_empty() {
            self.head_us = timestamp_us;
            self.position = 0.0;
        }
        self.samples.extend(samples);
        self.catch_up();
    }

    /// A new lead; a shorter one skips ahead at once.
    pub fn set_lead(&mut self, lead_us: i64) {
        if lead_us != self.lead_us {
            self.lead_us = lead_us;
            self.catch_up();
        }
    }

    fn catch_up(&mut self) {
        if self.queued_us() > max_queued_us(self.lead_us) {
            // Fell behind (a stall, a sleeping device): skip ahead rather than lag.
            let excess = self.frames() - us_to_frames(self.lead_us);
            self.drop_frames(excess);
            self.catch_ups += 1;
        }
    }

    fn drop_frames(&mut self, frames: usize) {
        let frames = frames.min(self.frames());
        self.samples.drain(..frames * self.channels);
        self.head_us += frames_to_us(frames);
    }

    /// Fills `out` (interleaved at `out_channels`, `out_rate`); silence while
    /// (re)buffering. Returns the timestamp now being played, if any.
    pub fn pull(
        &mut self,
        out: &mut [f32],
        out_channels: usize,
        out_rate: u32,
        gain: f32,
    ) -> Option<i64> {
        out.fill(0.0);
        if !self.playing && self.queued_us() >= self.lead_us {
            self.playing = true;
        }
        if !self.playing {
            return None;
        }
        let playing_at =
            self.head_us + (self.position * 1_000_000.0 / f64::from(DECODE_RATE)) as i64;
        let step = f64::from(DECODE_RATE) / f64::from(out_rate.max(1));
        for frame in out.chunks_exact_mut(out_channels.max(1)) {
            let index = self.position as usize;
            if index + 1 >= self.frames() {
                // Ran dry: wait for a full queue again instead of stuttering.
                self.playing = false;
                self.underruns += 1;
                break;
            }
            let fraction = (self.position - index as f64) as f32;
            for (channel, sample) in frame.iter_mut().enumerate() {
                let source = channel.min(self.channels - 1);
                let a = self.samples[index * self.channels + source];
                let b = self.samples[(index + 1) * self.channels + source];
                *sample = (a + (b - a) * fraction) * gain;
            }
            self.position += step;
        }
        self.peak = out.iter().fold(0.0, |peak, sample| peak.max(sample.abs()));
        let played = self.position as usize;
        self.drop_frames(played);
        self.position -= played as f64;
        Some(playing_at)
    }
}

/// Volume and the admin's per-live gain, read by the device callback.
#[derive(Default)]
struct Levels {
    volume: AtomicU32,
    gain: AtomicU32,
}

impl Levels {
    fn product(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
            * f32::from_bits(self.gain.load(Ordering::Relaxed))
    }
}

pub struct AudioPipeline {
    queue: Arc<Mutex<PcmQueue>>,
    levels: Arc<Levels>,
    decoder: Arc<Mutex<opus::Decoder>>,
    channels: usize,
    clock: Arc<MediaClock>,
    // Dropped last: stops the device callback.
    _stream: cpal::Stream,
}

impl AudioPipeline {
    pub fn start(channels: u8, volume: f32, clock: Arc<MediaClock>) -> Result<Self> {
        let channels = usize::from(channels.clamp(1, 2));
        let opus_channels = if channels == 1 {
            opus::Channels::Mono
        } else {
            opus::Channels::Stereo
        };
        let decoder = opus::Decoder::new(DECODE_RATE, opus_channels).context("Opus")?;
        let queue = Arc::new(Mutex::new(PcmQueue::new(channels)));
        let levels = Arc::new(Levels::default());
        levels.volume.store(volume.to_bits(), Ordering::Relaxed);
        levels.gain.store(1.0f32.to_bits(), Ordering::Relaxed);
        let stream = open_output(Arc::clone(&queue), Arc::clone(&levels), Arc::clone(&clock))?;
        Ok(Self {
            queue,
            levels,
            decoder: Arc::new(Mutex::new(decoder)),
            channels,
            clock,
            _stream: stream,
        })
    }

    pub fn feeder(&self) -> AudioFeeder {
        AudioFeeder {
            queue: Arc::clone(&self.queue),
            decoder: Arc::clone(&self.decoder),
            channels: self.channels,
        }
    }

    pub fn set_volume(&self, volume: f32) {
        self.levels
            .volume
            .store(volume.to_bits(), Ordering::Relaxed);
    }

    pub fn set_gain(&self, gain: f32) {
        self.levels.gain.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn stats(&self) -> Option<AudioStats> {
        self.queue.lock().ok().map(|queue| queue.stats())
    }
}

impl Drop for AudioPipeline {
    fn drop(&mut self) {
        self.clock.clear_audio();
    }
}

/// Decodes on the network side as packets arrive (a fraction of a millisecond each).
#[derive(Clone)]
pub struct AudioFeeder {
    queue: Arc<Mutex<PcmQueue>>,
    decoder: Arc<Mutex<opus::Decoder>>,
    channels: usize,
}

impl AudioFeeder {
    pub fn push(&self, timestamp_us: i64, packet: &[u8]) {
        let mut pcm = vec![0f32; MAX_PACKET_FRAMES * self.channels];
        let decoded = match self.decoder.lock() {
            Ok(mut decoder) => decoder.decode_float(packet, &mut pcm, false),
            Err(_) => return,
        };
        let Ok(frames) = decoded else {
            return;
        };
        if let Ok(mut queue) = self.queue.lock() {
            queue.push(timestamp_us, &pcm[..frames * self.channels]);
        }
    }
}

fn open_output(
    queue: Arc<Mutex<PcmQueue>>,
    levels: Arc<Levels>,
    clock: Arc<MediaClock>,
) -> Result<cpal::Stream> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| anyhow!("nenhuma saída de som"))?;
    let supported = device.default_output_config()?;
    let config: cpal::StreamConfig = supported.config();
    let out_channels = usize::from(config.channels);
    let out_rate = config.sample_rate;
    let mut scratch = Vec::new();
    let fill = move |out: &mut [f32]| {
        let playing = queue.lock().ok().and_then(|mut queue| {
            queue.set_lead(clock.lead_us());
            queue.pull(out, out_channels, out_rate, levels.product())
        });
        match playing {
            Some(timestamp_us) => clock.set_audio_position(timestamp_us),
            None => clock.clear_audio(),
        }
    };
    let on_error = |error| eprintln!("janja: erro na saída de som: {error}");
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_output_stream(
            config,
            move |out: &mut [f32], _| fill(out),
            on_error,
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_output_stream(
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
        )?,
        other => return Err(anyhow!("formato de som sem suporte: {other:?}")),
    };
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEN_MS: usize = 480;

    fn queue_with(ms: usize) -> PcmQueue {
        let mut queue = PcmQueue::new(1);
        for step in 0..ms / 10 {
            let samples: Vec<f32> = (0..TEN_MS).map(|i| (step * TEN_MS + i) as f32).collect();
            queue.push((step * 10_000) as i64, &samples);
        }
        queue
    }

    #[test]
    fn stays_silent_until_the_lead_is_queued() {
        let mut queue = queue_with(200);
        let mut out = [1.0f32; 64];
        assert_eq!(queue.pull(&mut out, 1, DECODE_RATE, 1.0), None);
        assert!(out.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn plays_in_order_and_says_what_it_plays() {
        let mut queue = queue_with(400);
        let mut out = [0f32; 480];
        assert_eq!(queue.pull(&mut out, 1, DECODE_RATE, 1.0), Some(0));
        assert_eq!(out[0], 0.0);
        assert_eq!(out[479], 479.0);
        assert_eq!(queue.pull(&mut out, 1, DECODE_RATE, 1.0), Some(10_000));
        assert_eq!(out[0], 480.0);
    }

    #[test]
    fn a_backlog_skips_back_to_the_lead() {
        let queue = queue_with(1000);
        assert!(queue.queued_us() <= max_queued_us(LEAD_US));
        assert!(queue.head_us > 0);
    }

    #[test]
    fn a_shorter_lead_skips_ahead_at_once() {
        let mut queue = queue_with(500);
        queue.set_lead(CONTROL_LEAD_US);
        assert_eq!(queue.queued_us(), CONTROL_LEAD_US);
        let mut out = [0f32; 64];
        assert!(queue.pull(&mut out, 1, DECODE_RATE, 1.0).is_some());
    }

    #[test]
    fn mono_reaches_both_speakers_and_gain_applies() {
        let mut queue = queue_with(400);
        let mut out = [0f32; 8];
        queue.pull(&mut out, 2, DECODE_RATE, 2.0);
        assert_eq!(&out[2..4], &[2.0, 2.0]);
    }
}
