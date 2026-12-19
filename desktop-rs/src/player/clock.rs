//! When each frame should be seen and heard (playback/mediaClock.ts and the jitter
//! buffers around it).
//!
//! Frame timestamps are the presenter's wall clock. Arrival minus timestamp is the trip
//! plus an unknown offset between the two machines; the smallest recent value is the
//! fastest trip, and playing everything `LEAD` after that absorbs uneven arrivals. Sound
//! keeps its own queue of the same depth and reports what it is playing; the picture
//! follows that when there is sound, so the two stay together.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// `VIDEO_JITTER_BUFFER_SECONDS` / `AUDIO_JITTER_BUFFER_SECONDS`.
pub const LEAD_US: i64 = 300_000;
/// While this viewer controls the presenter's PC: what they do shows up sooner, at the
/// cost of a stutter now and then on an uneven connection.
pub const CONTROL_LEAD_US: i64 = 80_000;
/// `AV_SYNC_PLAUSIBILITY_WINDOW_US`: a sound clock this far from the arrivals is broken.
const PLAUSIBLE_US: i64 = 5_000_000;
/// The sound clock counts only while the sound keeps reporting.
const AUDIO_STALE_US: i64 = 500_000;
const BASELINE_WINDOW_US: i64 = 20_000_000;
const BASELINE_BUCKET_US: i64 = 1_000_000;

/// Microseconds on this machine's monotonic clock.
pub fn mono_us() -> i64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_micros() as i64
}

/// The smallest value seen over the last 20 s, in 1 s buckets, so a changed route
/// resets it (playback/streamReceiver.ts's baseline).
#[derive(Default)]
pub struct MinWindow {
    buckets: Vec<(i64, i64)>,
}

impl MinWindow {
    pub fn observe(&mut self, value: i64, at_us: i64) -> i64 {
        match self.buckets.last_mut() {
            Some((start, min)) if at_us - *start < BASELINE_BUCKET_US => *min = (*min).min(value),
            _ => {
                self.buckets
                    .retain(|(start, _)| at_us - start < BASELINE_WINDOW_US);
                self.buckets.push((at_us, value));
            }
        }
        self.min().unwrap_or(value)
    }

    pub fn min(&self) -> Option<i64> {
        self.buckets.iter().map(|(_, min)| *min).min()
    }

    pub fn clear(&mut self) {
        self.buckets.clear();
    }
}

#[derive(Default)]
struct State {
    /// Arrival (mono µs) minus timestamp (µs), smallest recently.
    trip: MinWindow,
    /// Timestamp of the sound being played, and when that was said.
    audio: Option<(i64, i64)>,
}

pub struct MediaClock {
    state: Mutex<State>,
    /// How far behind the fastest trip things play: `LEAD_US`, or `CONTROL_LEAD_US`.
    lead_us: AtomicI64,
}

impl Default for MediaClock {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            lead_us: AtomicI64::new(LEAD_US),
        }
    }
}

impl MediaClock {
    pub fn lead_us(&self) -> i64 {
        self.lead_us.load(Ordering::Relaxed)
    }

    pub fn set_lead_us(&self, lead_us: i64) {
        self.lead_us.store(lead_us, Ordering::Relaxed);
    }

    pub fn observe_arrival(&self, timestamp_us: i64) {
        self.observe_arrival_at(timestamp_us, mono_us());
    }

    fn observe_arrival_at(&self, timestamp_us: i64, now_us: i64) {
        if let Ok(mut state) = self.state.lock() {
            state.trip.observe(now_us - timestamp_us, now_us);
        }
    }

    pub fn set_audio_position(&self, timestamp_us: i64) {
        if let Ok(mut state) = self.state.lock() {
            state.audio = Some((timestamp_us, mono_us()));
        }
    }

    pub fn clear_audio(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.audio = None;
        }
    }

    pub fn reset(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = State::default();
        }
    }

    /// The presenter timestamp that should be on screen now; `None` before any frame.
    pub fn now_us(&self) -> Option<i64> {
        self.now_at(mono_us())
    }

    fn now_at(&self, now_us: i64) -> Option<i64> {
        let state = self.state.lock().ok()?;
        let wall = now_us - state.trip.min()? - self.lead_us();
        let audio = state.audio.and_then(|(position, said_at)| {
            let age = now_us - said_at;
            let estimate = position + age;
            (age < AUDIO_STALE_US && (estimate - wall).abs() < PLAUSIBLE_US).then_some(estimate)
        });
        Some(audio.unwrap_or(wall))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_the_lead_behind_the_fastest_trip() {
        let clock = MediaClock::default();
        // Sent at 1 000 000, arrived 40 ms later; another took 90 ms.
        clock.observe_arrival_at(1_000_000, 5_040_000);
        clock.observe_arrival_at(1_016_000, 5_106_000);
        assert_eq!(clock.now_at(5_340_000), Some(1_000_000));
    }

    #[test]
    fn a_shorter_lead_plays_closer_to_live() {
        let clock = MediaClock::default();
        clock.observe_arrival_at(1_000_000, 5_040_000);
        clock.set_lead_us(CONTROL_LEAD_US);
        assert_eq!(clock.now_at(5_340_000), Some(1_220_000));
    }

    #[test]
    fn nothing_to_play_before_the_first_frame() {
        assert_eq!(MediaClock::default().now_at(1), None);
    }

    #[test]
    fn the_baseline_forgets_old_minimums() {
        let mut window = MinWindow::default();
        window.observe(10, 0);
        window.observe(50, 21_000_000);
        assert_eq!(window.min(), Some(50));
    }
}
