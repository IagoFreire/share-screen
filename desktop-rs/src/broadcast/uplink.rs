//! Keeping the live inside the upload (session/uplinkGate.ts): probes the relay answers
//! at once, a watch on how long they take, and the bitrate scale that follows.

/// How often an `uplink-probe` goes out, and how long an unanswered one is kept.
pub const PROBE_EVERY_MS: f64 = 250.0;
const PROBE_FORGET_MS: f64 = 10_000.0;

const MIN_SCALE: f64 = 0.3;
const STEP_DOWN: f64 = 0.8;
const STEP_UP: f64 = 1.15;
const SETTLE_MS: f64 = 2000.0;
const HEALTHY_AFTER_MS: f64 = 10_000.0;
const STEP_UP_EVERY_MS: f64 = 5000.0;

/// Steps the bitrate down on congestion and slowly back up once the link stays clean.
pub struct BitrateController {
    scale: f64,
    last_change_at: f64,
    last_congestion_at: f64,
}

impl Default for BitrateController {
    fn default() -> Self {
        Self {
            scale: 1.0,
            last_change_at: f64::NEG_INFINITY,
            last_congestion_at: f64::NEG_INFINITY,
        }
    }
}

impl BitrateController {
    fn change(&mut self, next: f64, now: f64) -> Option<f64> {
        if next == self.scale {
            return None;
        }
        self.scale = next;
        self.last_change_at = now;
        Some(next)
    }

    /// The new scale, when it changes.
    pub fn on_congestion(&mut self, now: f64) -> Option<f64> {
        self.last_congestion_at = now;
        if now - self.last_change_at < SETTLE_MS {
            return None;
        }
        self.change((self.scale * STEP_DOWN).max(MIN_SCALE), now)
    }

    pub fn on_healthy(&mut self, now: f64) -> Option<f64> {
        if self.scale >= 1.0
            || now - self.last_congestion_at < HEALTHY_AFTER_MS
            || now - self.last_change_at < STEP_UP_EVERY_MS
        {
            return None;
        }
        self.change((self.scale * STEP_UP).min(1.0), now)
    }
}

const BASELINE_WINDOW_MS: f64 = 20_000.0;
const BASELINE_BUCKET_MS: f64 = 1000.0;

/// Arrival minus send time, less the smallest recent one: how long things sit in queues
/// (streamReceiver.ts's createQueueDelayMonitor, the part the uplink uses).
#[derive(Default)]
struct QueueDelay {
    /// (bucket start, smallest delay in it).
    buckets: Vec<(f64, f64)>,
}

impl QueueDelay {
    fn observe(&mut self, sent: f64, arrived: f64) -> f64 {
        let delay = arrived - sent;
        match self.buckets.last_mut() {
            Some((start, min)) if arrived - *start < BASELINE_BUCKET_MS => *min = min.min(delay),
            _ => {
                self.buckets
                    .retain(|(start, _)| arrived - start < BASELINE_WINDOW_MS);
                self.buckets.push((arrived, delay));
            }
        }
        let baseline = self
            .buckets
            .iter()
            .map(|(_, min)| *min)
            .fold(f64::INFINITY, f64::min);
        delay - baseline
    }
}

const QUEUE_LIMIT_MS: f64 = 80.0;
const QUEUE_SUSTAIN_MS: f64 = 500.0;

/// Says when probes keep coming back late: the upload has a queue, and the game's ping
/// goes up with it.
#[derive(Default)]
pub struct UplinkDelayWatch {
    delay: QueueDelay,
    queued_since: Option<f64>,
}

impl UplinkDelayWatch {
    pub fn observe(&mut self, sent: f64, acked: f64) -> bool {
        if self.delay.observe(sent, acked) <= QUEUE_LIMIT_MS {
            self.queued_since = None;
            return false;
        }
        let since = *self.queued_since.get_or_insert(acked);
        acked - since >= QUEUE_SUSTAIN_MS
    }
}

/// Probes sent and not yet answered.
#[derive(Default)]
pub struct Probes {
    next_id: u64,
    waiting: Vec<(u64, f64)>,
    last_sent: Option<f64>,
}

impl Probes {
    /// The id of a probe to send now, if one is due.
    pub fn due(&mut self, now: f64) -> Option<u64> {
        if self.last_sent.is_some_and(|at| now - at < PROBE_EVERY_MS) {
            return None;
        }
        self.waiting
            .retain(|(_, sent)| now - sent <= PROBE_FORGET_MS);
        self.next_id += 1;
        self.waiting.push((self.next_id, now));
        self.last_sent = Some(now);
        Some(self.next_id)
    }

    /// When the answered probe went out.
    pub fn answered(&mut self, id: u64) -> Option<f64> {
        let index = self
            .waiting
            .iter()
            .position(|(waiting, _)| *waiting == id)?;
        Some(self.waiting.swap_remove(index).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(value: Option<f64>, expected: f64) -> bool {
        value.is_some_and(|value| (value - expected).abs() < 1e-9)
    }

    #[test]
    fn lowers_the_bitrate_at_most_once_per_settling_period() {
        let mut controller = BitrateController::default();
        assert!(close(controller.on_congestion(1000.0), 0.8));
        assert_eq!(controller.on_congestion(2000.0), None);
        assert!(close(controller.on_congestion(3000.0), 0.64));
    }

    #[test]
    fn never_goes_below_30_percent() {
        let mut controller = BitrateController::default();
        let mut scale = 1.0;
        for step in 0..30 {
            scale = controller
                .on_congestion(f64::from(step) * 2000.0)
                .unwrap_or(scale);
        }
        assert_eq!(scale, 0.3);
    }

    #[test]
    fn climbs_back_slowly_once_the_link_stays_clean() {
        let mut controller = BitrateController::default();
        controller.on_congestion(1000.0);
        assert_eq!(controller.on_healthy(5000.0), None);
        assert!(close(controller.on_healthy(11_000.0), 0.92));
        assert_eq!(controller.on_healthy(12_000.0), None);
        assert!(close(controller.on_healthy(16_000.0), 1.0));
        assert_eq!(controller.on_healthy(30_000.0), None);
    }

    /// Probes every 250 ms, each answered after `rtt`; the last verdict.
    fn probe(watch: &mut UplinkDelayWatch, from: f64, until: f64, rtt: f64) -> bool {
        let mut filling = false;
        let mut sent = from;
        while sent < until {
            filling = watch.observe(sent, sent + rtt);
            sent += 250.0;
        }
        filling
    }

    #[test]
    fn a_steady_round_trip_is_an_empty_queue() {
        assert!(!probe(
            &mut UplinkDelayWatch::default(),
            0.0,
            10_000.0,
            180.0
        ));
    }

    #[test]
    fn flags_an_upload_whose_queue_stays_long() {
        let mut watch = UplinkDelayWatch::default();
        probe(&mut watch, 0.0, 5000.0, 40.0);
        assert!(probe(&mut watch, 5000.0, 6000.0, 200.0));
    }

    #[test]
    fn lets_a_single_spike_pass() {
        let mut watch = UplinkDelayWatch::default();
        probe(&mut watch, 0.0, 5000.0, 40.0);
        assert!(!watch.observe(5000.0, 5250.0));
        assert!(!probe(&mut watch, 5250.0, 7000.0, 40.0));
    }

    #[test]
    fn probes_go_out_every_250_ms_and_match_their_answers() {
        let mut probes = Probes::default();
        let first = probes.due(0.0).expect("first probe");
        assert_eq!(probes.due(100.0), None);
        let second = probes.due(250.0).expect("second probe");
        assert_eq!(probes.answered(second), Some(250.0));
        assert_eq!(probes.answered(second), None);
        assert_eq!(probes.answered(first), Some(0.0));
    }
}
