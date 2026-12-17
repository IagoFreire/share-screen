//! The upload gate (session/uplinkGate.ts): when the socket backs up, video waits; once
//! it drains, the next frame sent is a keyframe, asked for once.

/// How much upload may queue before frames are held back: 0.6 s of the live, plus slack.
const UPLINK_QUEUE_SECONDS: f64 = 0.6;
const UPLINK_QUEUE_SLACK_BYTES: usize = 256 * 1024;

pub fn high_water_bytes(total_bits_per_second: u64) -> usize {
    (total_bits_per_second as f64 * UPLINK_QUEUE_SECONDS / 8.0).round() as usize
        + UPLINK_QUEUE_SLACK_BYTES
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Send,
    Congested,
    Drop,
    DropAndRequestKeyframe,
}

pub struct Gate {
    high_water: usize,
    waiting_for_keyframe: bool,
    requested: bool,
}

impl Gate {
    pub fn new(high_water: usize) -> Self {
        Self {
            high_water,
            waiting_for_keyframe: false,
            requested: false,
        }
    }

    pub fn admit(&mut self, keyframe: bool, queued_bytes: usize) -> Decision {
        if queued_bytes > self.high_water {
            self.waiting_for_keyframe = true;
            self.requested = false;
            return Decision::Congested;
        }
        if !self.waiting_for_keyframe {
            return Decision::Send;
        }
        if keyframe {
            self.waiting_for_keyframe = false;
            return Decision::Send;
        }
        if !self.requested && queued_bytes < self.high_water / 2 {
            self.requested = true;
            return Decision::DropAndRequestKeyframe;
        }
        Decision::Drop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backed_up_socket_holds_video_until_a_keyframe() {
        let mut gate = Gate::new(1000);
        assert_eq!(gate.admit(false, 0), Decision::Send);
        assert_eq!(gate.admit(false, 1001), Decision::Congested);
        assert_eq!(gate.admit(false, 800), Decision::Drop);
        assert_eq!(gate.admit(false, 400), Decision::DropAndRequestKeyframe);
        assert_eq!(gate.admit(false, 100), Decision::Drop);
        assert_eq!(gate.admit(true, 100), Decision::Send);
        assert_eq!(gate.admit(false, 100), Decision::Send);
    }

    #[test]
    fn high_water_is_six_tenths_of_a_second_plus_slack() {
        assert_eq!(high_water_bytes(8_000_000), 600_000 + 262_144);
    }
}
