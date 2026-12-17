//! Loudness for the meters and the gate (voice/voiceLevel.ts).

pub const LEVEL_FLOOR_DB: f32 = -80.0;
pub const DEFAULT_SENSITIVITY_DB: f32 = -50.0;
/// The gate stays open this long after the last loud enough moment, so words aren't cut.
pub const GATE_HOLD_MS: f64 = 400.0;

pub fn rms_of(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

pub fn db_of_rms(rms: f32) -> f32 {
    if rms > 0.0 {
        20.0 * rms.log10()
    } else {
        f32::NEG_INFINITY
    }
}

/// 0 at the floor, 1 at 0 dB.
pub fn level_of_db(db: f32) -> f32 {
    ((db - LEVEL_FLOOR_DB) / -LEVEL_FLOOR_DB).clamp(0.0, 1.0)
}

/// Above this, a seat's ring lights up.
pub fn speaking_level() -> f32 {
    level_of_db(-70.0)
}

/// Lets sound through while it's at least the threshold, plus the hold.
#[derive(Debug)]
pub struct VoiceGate {
    open_until: f64,
}

impl Default for VoiceGate {
    fn default() -> Self {
        Self {
            open_until: f64::NEG_INFINITY,
        }
    }
}

impl VoiceGate {
    pub fn pass(&mut self, db: f32, threshold_db: f32, now_ms: f64) -> bool {
        if db >= threshold_db {
            self.open_until = now_ms + GATE_HOLD_MS;
        }
        now_ms <= self.open_until
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_loudness() {
        assert_eq!(rms_of(&[]), 0.0);
        assert!((rms_of(&[0.5, -0.5]) - 0.5).abs() < 1e-6);
        assert!((db_of_rms(0.1) + 20.0).abs() < 1e-4);
        assert_eq!(level_of_db(f32::NEG_INFINITY), 0.0);
        assert_eq!(level_of_db(-40.0), 0.5);
        assert_eq!(level_of_db(6.0), 1.0);
    }

    #[test]
    fn the_gate_holds_open_after_speech() {
        let mut gate = VoiceGate::default();
        assert!(!gate.pass(-60.0, -50.0, 0.0));
        assert!(gate.pass(-40.0, -50.0, 10.0));
        assert!(gate.pass(-70.0, -50.0, 400.0));
        assert!(!gate.pass(-70.0, -50.0, 411.0));
    }
}
