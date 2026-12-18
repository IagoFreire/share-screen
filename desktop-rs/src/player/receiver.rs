//! What the player does with each media frame before decoding it
//! (playback/streamReceiver.ts): drops another broadcast's frames still in flight after a
//! switch, notices a lost video frame by its sequence number (the picture then waits for
//! a keyframe, which is asked for), and notices frames queuing up on the way (congestion,
//! reported so "auto" quality steps down).

use super::admin::ReceiverStats;
use super::clock::MinWindow;
use crate::relay::frame::{Frame, FrameType};

/// A frame this much later than the best recent one means a growing backlog…
const CONGESTION_DELAY_US: i64 = 250_000;
/// …and only when that lasts this long.
const CONGESTION_SUSTAIN_US: i64 = 1_000_000;
const CONGESTION_REPORT_EVERY_US: i64 = 3_000_000;
const KEYFRAME_REQUEST_EVERY_US: i64 = 500_000;

pub enum Media<'a> {
    Audio {
        timestamp_us: i64,
        data: &'a [u8],
    },
    Video {
        key_frame: bool,
        timestamp_us: i64,
        data: &'a [u8],
        /// A frame went missing: decode nothing until the next keyframe.
        lost_before: bool,
    },
}

#[derive(Default, Debug, PartialEq)]
pub struct Requests {
    pub keyframe: bool,
    pub congestion: bool,
}

#[derive(Default)]
pub struct Receiver {
    last_slot: Option<u8>,
    last_video_clock: Option<u32>,
    last_keyframe_request: Option<i64>,
    last_congestion_report: Option<i64>,
    trip: MinWindow,
    late_since: Option<i64>,
    /// For "Estatísticas", since the live was picked.
    queued_us: Option<i64>,
    gaps: u32,
    congestion_reports: u32,
}

fn timestamp_us(frame: &Frame<'_>) -> i64 {
    (frame.timestamp * 1000.0) as i64
}

fn due(last: &mut Option<i64>, now_us: i64, every_us: i64) -> bool {
    if last.is_some_and(|at| now_us - at < every_us) {
        return false;
    }
    *last = Some(now_us);
    true
}

impl Receiver {
    /// `watching` is the slot being watched; a frame of any other is dropped.
    pub fn route<'a>(
        &mut self,
        frame: &Frame<'a>,
        watching: Option<u8>,
        now_us: i64,
    ) -> (Option<Media<'a>>, Requests) {
        let mut requests = Requests::default();
        if watching != Some(frame.slot) {
            return (None, requests);
        }
        if self.last_slot != Some(frame.slot) {
            self.last_slot = Some(frame.slot);
            self.last_video_clock = None;
            self.trip.clear();
            self.late_since = None;
            self.queued_us = None;
            self.gaps = 0;
            self.congestion_reports = 0;
        }
        let timestamp_us = timestamp_us(frame);
        match frame.kind {
            FrameType::Audio => {
                let media = Media::Audio {
                    timestamp_us,
                    data: frame.payload,
                };
                (Some(media), requests)
            }
            FrameType::Video => {
                let lost_before = !frame.key_frame
                    && self
                        .last_video_clock
                        .is_some_and(|last| frame.clock != last.wrapping_add(1));
                if lost_before {
                    self.gaps += 1;
                    requests.keyframe = due(
                        &mut self.last_keyframe_request,
                        now_us,
                        KEYFRAME_REQUEST_EVERY_US,
                    );
                }
                self.last_video_clock = Some(frame.clock);
                requests.congestion = self.congested(timestamp_us, now_us)
                    && due(
                        &mut self.last_congestion_report,
                        now_us,
                        CONGESTION_REPORT_EVERY_US,
                    );
                if requests.congestion {
                    self.congestion_reports += 1;
                }
                let media = Media::Video {
                    key_frame: frame.key_frame,
                    timestamp_us,
                    data: frame.payload,
                    lost_before,
                };
                (Some(media), requests)
            }
            FrameType::Control | FrameType::Unknown(_) => (None, requests),
        }
    }

    /// Asked by the decoder (it failed, or holds frames it cannot show): same throttle.
    pub fn keyframe_due(&mut self, now_us: i64) -> bool {
        due(
            &mut self.last_keyframe_request,
            now_us,
            KEYFRAME_REQUEST_EVERY_US,
        )
    }

    pub fn stats(&self) -> ReceiverStats {
        ReceiverStats {
            queue_delay_ms: self.queued_us.map(|us| us as f32 / 1000.0),
            gaps: self.gaps,
            congestion_reports: self.congestion_reports,
        }
    }

    fn congested(&mut self, timestamp_us: i64, now_us: i64) -> bool {
        let trip = now_us - timestamp_us;
        let queued = trip - self.trip.observe(trip, now_us);
        self.queued_us = Some(queued);
        if queued <= CONGESTION_DELAY_US {
            self.late_since = None;
            return false;
        }
        let since = *self.late_since.get_or_insert(now_us);
        now_us - since >= CONGESTION_SUSTAIN_US
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(slot: u8, clock: u32, key_frame: bool, sent_ms: f64) -> Frame<'static> {
        Frame {
            slot,
            kind: FrameType::Video,
            timestamp: sent_ms,
            clock,
            key_frame,
            layer: 0,
            variant: 0,
            payload: &[],
        }
    }

    fn lost(media: Option<Media<'_>>) -> bool {
        matches!(
            media,
            Some(Media::Video {
                lost_before: true,
                ..
            })
        )
    }

    #[test]
    fn drops_frames_of_another_broadcast() {
        let mut receiver = Receiver::default();
        let (media, _) = receiver.route(&video(1, 0, true, 0.0), Some(0), 0);
        assert!(media.is_none());
    }

    #[test]
    fn a_missing_frame_asks_for_a_keyframe_once_in_a_while() {
        let mut receiver = Receiver::default();
        receiver.route(&video(0, 1, true, 0.0), Some(0), 0);
        let (media, requests) = receiver.route(&video(0, 3, false, 16.0), Some(0), 16_000);
        assert!(lost(media));
        assert!(requests.keyframe);
        let (_, requests) = receiver.route(&video(0, 5, false, 32.0), Some(0), 32_000);
        assert!(!requests.keyframe, "throttled");
        let (media, _) = receiver.route(&video(0, 6, false, 48.0), Some(0), 48_000);
        assert!(!lost(media));
    }

    #[test]
    fn a_lasting_backlog_is_reported_as_congestion() {
        let mut receiver = Receiver::default();
        receiver.route(&video(0, 0, true, 0.0), Some(0), 0);
        let mut reported = false;
        for step in 1..=40u32 {
            // Every frame 400 ms later than the first one's trip.
            let sent_ms = f64::from(step) * 50.0;
            let now_us = i64::from(step) * 50_000 + 400_000;
            let (_, requests) = receiver.route(&video(0, step, false, sent_ms), Some(0), now_us);
            reported |= requests.congestion;
        }
        assert!(reported);
    }
}
