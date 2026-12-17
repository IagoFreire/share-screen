//! Linear resampling between the device's rate and the 48 kHz voice runs at. Plenty for
//! speech, and it keeps its place across calls so blocks join without clicks.

#[derive(Debug)]
pub struct Resampler {
    /// Input frames per output frame.
    step: f64,
    /// Where the next output frame falls, counted from `previous`.
    position: f64,
    previous: f32,
}

impl Resampler {
    pub fn new(from_rate: u32, to_rate: u32) -> Self {
        Self {
            step: f64::from(from_rate) / f64::from(to_rate.max(1)),
            position: 0.0,
            previous: 0.0,
        }
    }

    /// Mono in, mono out, appended to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.0).abs() < f64::EPSILON {
            out.extend_from_slice(input);
            return;
        }
        for &next in input {
            while self.position < 1.0 {
                let t = self.position as f32;
                out.push(self.previous + (next - self.previous) * t);
                self.position += self.step;
            }
            self.position -= 1.0;
            self.previous = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_rate_passes_through() {
        let mut out = Vec::new();
        Resampler::new(48_000, 48_000).process(&[1.0, 2.0], &mut out);
        assert_eq!(out, vec![1.0, 2.0]);
    }

    #[test]
    fn keeps_the_length_ratio_across_blocks() {
        let mut resampler = Resampler::new(44_100, 48_000);
        let mut out = Vec::new();
        for _ in 0..10 {
            resampler.process(&[0.5; 441], &mut out);
        }
        assert!((out.len() as i64 - 4800).abs() <= 1, "{}", out.len());
        assert!(out[10..].iter().all(|sample| (sample - 0.5).abs() < 1e-6));
    }
}
