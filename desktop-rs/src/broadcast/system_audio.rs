//! A live's sound without the audio-helper: the whole computer's mix, as today's app
//! takes it from Chromium's loopback, but leaving out Janja's own sound.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat, initialize_mta};

use super::audio::{AudioOutput, BLOCK_FRAMES, CHANNELS, Packer, SAMPLE_RATE, opus_encoder};
use super::quality::AudioPreset;

/// Windows' loopback runs a little behind the speakers.
const LOOPBACK_LATENCY_MS: f64 = 20.0;
const EVENT_TIMEOUT_MS: u32 = 10;
const BLOCK_SAMPLES: usize = BLOCK_FRAMES * CHANNELS as usize;
/// A silent computer delivers nothing: past this many blocks behind the clock, the gap
/// is filled with silence so the sound keeps its pace.
const SILENCE_AFTER_BLOCKS: u64 = 3;
/// More than this queued means the encoder fell behind: the oldest goes.
const MAX_QUEUED_SAMPLES: usize = SAMPLE_RATE as usize * CHANNELS as usize / 2;

/// The running capture; dropping it stops the sound.
pub struct SystemAudio {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SystemAudio {
    /// Returns once the capture runs, or why it can't.
    pub fn start(preset: &AudioPreset, out: Sender<AudioOutput>) -> Result<Self> {
        let packer = Packer::new(opus_encoder(preset)?, LOOPBACK_LATENCY_MS);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let (ready, started) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("live-system-audio".into())
            .spawn(move || {
                let client = match open_loopback() {
                    Ok(client) => client,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let _ = ready.send(Ok(()));
                if let Err(error) = capture(client, packer, &thread_stop, &out) {
                    eprintln!("The computer's sound stopped: {error}");
                }
                let _ = out.send(AudioOutput::Ended);
            })?;
        started
            .recv()
            .context("o som do computador não começou")??;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for SystemAudio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Everything playing on the computer except this process and its children.
fn open_loopback() -> Result<AudioClient> {
    initialize_mta()
        .ok()
        .map_err(|error| anyhow!("COM: {error}"))?;
    let format = WaveFormat::new(
        32,
        32,
        &SampleType::Float,
        SAMPLE_RATE as usize,
        CHANNELS as usize,
        None,
    );
    let mut client = AudioClient::new_application_loopback_client(std::process::id(), false)
        .map_err(|error| anyhow!("loopback: {error}"))?;
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: 0,
    };
    client
        .initialize_client(&format, &Direction::Capture, &mode)
        .map_err(|error| anyhow!("loopback: {error}"))?;
    Ok(client)
}

fn capture(
    client: AudioClient,
    mut packer: Packer,
    stop: &AtomicBool,
    out: &Sender<AudioOutput>,
) -> Result<()> {
    let fail = |error: wasapi::WasapiError| anyhow!("loopback: {error}");
    let event = client.set_get_eventhandle().map_err(fail)?;
    let reader = client.get_audiocaptureclient().map_err(fail)?;
    client.start_stream().map_err(fail)?;
    let started = Instant::now();
    let mut bytes = VecDeque::new();
    let mut samples: VecDeque<f32> = VecDeque::new();
    let mut sent_blocks: u64 = 0;
    let mut block = Vec::with_capacity(BLOCK_SAMPLES);
    while !stop.load(Ordering::Relaxed) {
        // A timeout only means nothing is playing right now.
        let _ = event.wait_for_event(EVENT_TIMEOUT_MS);
        while reader.get_next_packet_size().map_err(fail)?.unwrap_or(0) > 0 {
            reader.read_from_device_to_deque(&mut bytes).map_err(fail)?;
        }
        take_samples(&mut bytes, &mut samples);
        let overflow = samples.len().saturating_sub(MAX_QUEUED_SAMPLES);
        samples.drain(..overflow);

        let due = blocks_due(started.elapsed().as_secs_f64());
        while samples.len() >= BLOCK_SAMPLES || due > sent_blocks + SILENCE_AFTER_BLOCKS {
            block.clear();
            if samples.len() >= BLOCK_SAMPLES {
                block.extend(samples.drain(..BLOCK_SAMPLES));
            } else {
                block.resize(BLOCK_SAMPLES, 0.0);
            }
            sent_blocks += 1;
            if let Some(packet) = packer.block(&block)
                && out.send(AudioOutput::Packet(packet)).is_err()
            {
                return Ok(());
            }
        }
    }
    client.stop_stream().map_err(fail)?;
    Ok(())
}

/// How many 10 ms blocks the clock says should have gone out by now.
fn blocks_due(elapsed_seconds: f64) -> u64 {
    (elapsed_seconds * f64::from(SAMPLE_RATE) / BLOCK_FRAMES as f64) as u64
}

/// Whole f32 samples out of the device's bytes; a partial one waits for the rest.
fn take_samples(bytes: &mut VecDeque<u8>, samples: &mut VecDeque<f32>) {
    let whole = bytes.len() / 4 * 4;
    let drained: Vec<u8> = bytes.drain(..whole).collect();
    samples.extend(
        drained
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_blocks_on_the_clock() {
        assert_eq!(blocks_due(0.0), 0);
        assert_eq!(blocks_due(0.0105), 1);
        assert_eq!(blocks_due(1.0), 100);
    }

    #[test]
    fn keeps_a_partial_sample_for_later() {
        let mut bytes: VecDeque<u8> = 1.5f32.to_le_bytes().into_iter().chain([0, 0]).collect();
        let mut samples = VecDeque::new();
        take_samples(&mut bytes, &mut samples);
        assert_eq!(samples, VecDeque::from([1.5]));
        assert_eq!(bytes.len(), 2);
    }

    /// Plays nothing; just checks Windows opens the loopback on this PC.
    #[test]
    #[ignore = "needs a sound device"]
    fn opens_the_loopback() {
        open_loopback().expect("loopback");
    }

    /// A second of the computer's sound, silent or not, comes out as 20 ms packets.
    #[test]
    #[ignore = "needs a sound device"]
    fn sends_a_packet_every_20_ms() {
        let (out, packets) = std::sync::mpsc::channel();
        let preset = crate::broadcast::quality::AudioQuality::High.preset();
        let audio = SystemAudio::start(&preset, out).expect("start");
        std::thread::sleep(std::time::Duration::from_secs(1));
        drop(audio);
        let times: Vec<f64> = packets
            .try_iter()
            .filter_map(|output| match output {
                AudioOutput::Packet(packet) => Some(packet.time_ms),
                _ => None,
            })
            .collect();
        assert!((45..=55).contains(&times.len()), "{} packets", times.len());
        assert!(
            times
                .windows(2)
                .all(|pair| (pair[1] - pair[0] - 20.0).abs() < 1.0)
        );
    }
}
