//! "Testar saída" (micTest.ts's playOutputTest): two short notes on the chosen output.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;

use super::playback::{Output, Source};
use super::protocol::SAMPLE_RATE;

/// (start in seconds, pitch).
const NOTES: [(f32, f32); 2] = [(0.05, 660.0), (0.27, 880.0)];
const PEAK: f32 = 0.25;
const NOTE_SECONDS: f32 = 0.6;
const ATTACK_SECONDS: f32 = 0.02;
const TOTAL: Duration = Duration::from_millis(1100);

#[derive(Default)]
struct Chime {
    /// Samples played so far.
    at: usize,
}

/// One note's loudness `since` seconds after it began: a quick rise, then an exponential fall.
fn envelope(since: f32) -> f32 {
    if !(0.0..NOTE_SECONDS).contains(&since) {
        0.0
    } else if since < ATTACK_SECONDS {
        PEAK * since / ATTACK_SECONDS
    } else {
        let fall = (since - ATTACK_SECONDS) / (NOTE_SECONDS - ATTACK_SECONDS);
        PEAK * (0.001f32 / PEAK).powf(fall)
    }
}

fn sample_at(seconds: f32) -> f32 {
    NOTES
        .iter()
        .map(|(start, hz)| {
            let since = seconds - start;
            envelope(since) * (std::f32::consts::TAU * hz * since).sin()
        })
        .sum()
}

impl Source for Chime {
    fn fill(&mut self, out: &mut [f32]) {
        for target in out.iter_mut() {
            *target = sample_at(self.at as f32 / SAMPLE_RATE as f32);
            self.at += 1;
        }
    }
}

/// Plays the chime and returns once it's over.
pub fn play_output_test(device: Option<&str>) -> Result<()> {
    let output = Output::start(device, Arc::new(Mutex::new(Chime::default())))?;
    std::thread::sleep(TOTAL);
    drop(output);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_notes_then_silence() {
        assert_eq!(sample_at(0.0), 0.0);
        assert!(envelope(0.02) > 0.24);
        assert!(envelope(0.59) < 0.002);
        assert_eq!(sample_at(1.0), 0.0);
        let mut chime = Chime::default();
        let mut out = vec![0.0; SAMPLE_RATE as usize / 2];
        chime.fill(&mut out);
        assert!(out.iter().any(|sample| sample.abs() > 0.2));
    }
}
