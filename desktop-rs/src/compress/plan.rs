//! How much a video has to give up to fit Discord's 20 MB: the bitrate that fills the
//! limit over its length, the picture size and frame rate that bitrate can carry, and the
//! numbers the page shows before anything is encoded.

/// Discord's limit as the page says it ("20 MB"), counted in thousands so it also holds
/// where 20 MB means 20 × 1024 × 1024.
pub const LIMIT_BYTES: u64 = 20_000_000;
/// The first try aims under the limit: the MP4 itself and the encoder's swings take some.
const FIRST_FILL: f64 = 0.93;
/// A try that came out too big is redone aiming this far under the limit.
const RETRY_FILL: f64 = 0.94;
/// Below this the picture turns to mush: a video too long for 20 MB gets this much, the
/// strongest squeeze, and comes out bigger than the limit.
pub const MIN_VIDEO_KBPS: u32 = 150;
const AUDIO_KBPS: u32 = 128;
const AUDIO_KBPS_LOW: u32 = 96;
/// Under this total, the sound gives a little too.
const LOW_AUDIO_BELOW_KBPS: f64 = 1200.0;
const MAX_FPS: u32 = 60;
const LOW_BITRATE_FPS: u32 = 30;
/// Under this, 60 fps spends bits better used on the picture.
const HALVE_FPS_BELOW_KBPS: u32 = 2200;

/// What the chosen file is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Source {
    pub bytes: u64,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
    /// Degrees clockwise the player turns the picture (phones filming upright say 90).
    pub rotation: u32,
}

/// How it gets encoded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub video_kbps: u32,
    /// 0 without sound.
    pub audio_kbps: u32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// The size it should come out at.
    pub expected_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    /// Already 20 MB or less.
    Fits,
    /// Its `expected_bytes` passes the limit when not even the lowest bitrate fits: then
    /// it is the strongest squeeze there is.
    Squeeze(Plan),
}

impl Source {
    /// Width × height as the video is watched, turned.
    pub fn shown_size(&self) -> (u32, u32) {
        turned(self.width, self.height, self.rotation)
    }

    /// The whole file's bitrate, sound included.
    pub fn kbps(&self) -> f64 {
        self.bytes as f64 * 8.0 / self.seconds.max(0.001) / 1000.0
    }
}

pub fn verdict(source: &Source) -> Verdict {
    if source.bytes <= LIMIT_BYTES {
        return Verdict::Fits;
    }
    let budget = LIMIT_BYTES as f64 * FIRST_FILL;
    let total_kbps = budget * 8.0 / source.seconds.max(0.001) / 1000.0;
    let audio_kbps = match (source.has_audio, total_kbps < LOW_AUDIO_BELOW_KBPS) {
        (false, _) => 0,
        (true, true) => AUDIO_KBPS_LOW,
        (true, false) => AUDIO_KBPS,
    };
    let video_kbps = total_kbps - f64::from(audio_kbps);
    let video_kbps = (video_kbps as u32).max(MIN_VIDEO_KBPS);
    Verdict::Squeeze(shape(source, video_kbps, audio_kbps))
}

/// Whether a plan is already the strongest squeeze: nothing is left to take.
pub fn is_strongest(plan: &Plan) -> bool {
    plan.video_kbps <= MIN_VIDEO_KBPS
}

/// The longest video that fits 20 MB at the strongest squeeze, in seconds.
pub fn longest_that_fits(plan: &Plan) -> u32 {
    let floor_bits = f64::from(MIN_VIDEO_KBPS + plan.audio_kbps) * 1000.0;
    (LIMIT_BYTES as f64 * FIRST_FILL * 8.0 / floor_bits) as u32
}

/// A plan for these bitrates: the picture and frame rate they can carry.
fn shape(source: &Source, video_kbps: u32, audio_kbps: u32) -> Plan {
    let (width, height) = scaled(source.width, source.height, short_side_cap(video_kbps));
    let source_fps = if source.fps > 0.0 {
        source.fps.round() as u32
    } else {
        LOW_BITRATE_FPS
    };
    let fps = if video_kbps < HALVE_FPS_BELOW_KBPS {
        source_fps.min(LOW_BITRATE_FPS)
    } else {
        source_fps.min(MAX_FPS)
    }
    .max(1);
    Plan {
        video_kbps,
        audio_kbps,
        width,
        height,
        fps,
        expected_bytes: expected_bytes(video_kbps + audio_kbps, source.seconds),
    }
}

fn expected_bytes(kbps: u32, seconds: f64) -> u64 {
    (f64::from(kbps) * 1000.0 / 8.0 * seconds).round() as u64
}

/// After a try came out at `produced` bytes, over the limit: the same plan with less
/// video, never under the floor.
pub fn shrink(plan: &Plan, produced: u64, seconds: f64) -> Plan {
    let ratio = LIMIT_BYTES as f64 * RETRY_FILL / produced.max(1) as f64;
    let video_kbps = ((f64::from(plan.video_kbps) * ratio.min(0.97)) as u32).max(MIN_VIDEO_KBPS);
    Plan {
        video_kbps,
        expected_bytes: expected_bytes(video_kbps + plan.audio_kbps, seconds),
        ..*plan
    }
}

/// How much quality goes, from 0 to 1: the part of the bitrate (and so of the size) the
/// video loses.
pub fn quality_cut(source: &Source, plan: &Plan) -> f64 {
    (1.0 - plan.expected_bytes as f64 / source.bytes.max(1) as f64).clamp(0.0, 1.0)
}

/// A coded width × height as it is watched, after turning `rotation` degrees.
pub fn turned(width: u32, height: u32, rotation: u32) -> (u32, u32) {
    if rotation % 180 == 90 {
        (height, width)
    } else {
        (width, height)
    }
}

/// The tallest picture (its short side, so phone videos count too) a bitrate carries
/// without blocks.
fn short_side_cap(video_kbps: u32) -> u32 {
    match video_kbps {
        k if k >= 4500 => 1080,
        k if k >= 2200 => 720,
        k if k >= 1100 => 540,
        k if k >= 600 => 480,
        _ => 360,
    }
}

/// Shrunk so the short side is at most `cap`, never grown; even, as H.264 wants.
fn scaled(width: u32, height: u32, cap: u32) -> (u32, u32) {
    let short = width.min(height).max(1);
    let factor = if short > cap {
        f64::from(cap) / f64::from(short)
    } else {
        1.0
    };
    let even = |side: u32| ((f64::from(side) * factor).round() as u32 & !1).max(2);
    (even(width), even(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(megabytes: f64, seconds: f64) -> Source {
        Source {
            bytes: (megabytes * 1_000_000.0) as u64,
            seconds,
            width: 1920,
            height: 1080,
            fps: 60.0,
            has_audio: true,
            rotation: 0,
        }
    }

    fn squeeze(source: &Source) -> Plan {
        match verdict(source) {
            Verdict::Squeeze(plan) => plan,
            other => panic!("expected a plan, got {other:?}"),
        }
    }

    #[test]
    fn a_small_file_already_fits() {
        assert_eq!(verdict(&clip(19.9, 60.0)), Verdict::Fits);
        assert_eq!(verdict(&clip(20.0, 60.0)), Verdict::Fits);
    }

    #[test]
    fn the_plan_lands_under_the_limit() {
        for seconds in [10.0, 30.0, 60.0, 180.0, 400.0] {
            let plan = squeeze(&clip(300.0, seconds));
            assert!(plan.expected_bytes < LIMIT_BYTES, "{seconds}s: {plan:?}");
            assert!(
                plan.expected_bytes > LIMIT_BYTES * 85 / 100,
                "{seconds}s: {plan:?}"
            );
        }
    }

    #[test]
    fn a_short_clip_keeps_full_hd_and_60_fps() {
        let plan = squeeze(&clip(120.0, 20.0));
        assert_eq!((plan.width, plan.height, plan.fps), (1920, 1080, 60));
        assert_eq!(plan.audio_kbps, 128);
    }

    #[test]
    fn a_long_clip_gets_smaller_and_30_fps() {
        let plan = squeeze(&clip(500.0, 300.0));
        assert_eq!((plan.width, plan.height, plan.fps), (640, 360, 30));
        assert_eq!(plan.audio_kbps, 96);
    }

    #[test]
    fn a_portrait_video_is_capped_on_its_short_side() {
        let source = Source {
            width: 1080,
            height: 1920,
            ..clip(200.0, 60.0)
        };
        let plan = squeeze(&source);
        assert_eq!((plan.width, plan.height), (720, 1280));
    }

    #[test]
    fn no_sound_gives_the_video_everything() {
        let source = Source {
            has_audio: false,
            ..clip(200.0, 60.0)
        };
        let plan = squeeze(&source);
        assert_eq!(plan.audio_kbps, 0);
        assert!(plan.video_kbps > squeeze(&clip(200.0, 60.0)).video_kbps);
    }

    #[test]
    fn too_long_gets_the_strongest_squeeze() {
        let plan = squeeze(&clip(2000.0, 3600.0));
        assert!(is_strongest(&plan));
        assert_eq!((plan.width, plan.height, plan.fps), (640, 360, 30));
        assert_eq!((plan.video_kbps, plan.audio_kbps), (MIN_VIDEO_KBPS, 96));
        assert!(plan.expected_bytes > LIMIT_BYTES);
        assert!((600..700).contains(&longest_that_fits(&plan)));
        assert!(!is_strongest(&squeeze(&clip(300.0, 60.0))));
    }

    #[test]
    fn quality_cut_is_the_part_of_the_size_lost() {
        let source = clip(100.0, 60.0);
        let plan = squeeze(&source);
        let cut = quality_cut(&source, &plan);
        assert!((0.80..0.82).contains(&cut), "{cut}");
    }

    #[test]
    fn shrinking_aims_back_under_the_limit() {
        let source = clip(300.0, 60.0);
        let plan = squeeze(&source);
        let smaller = shrink(&plan, 21_500_000, source.seconds);
        assert!(smaller.video_kbps < plan.video_kbps);
        assert_eq!((smaller.width, smaller.fps), (plan.width, plan.fps));
        let floored = shrink(&squeeze(&clip(300.0, 590.0)), 60_000_000, 590.0);
        assert!(is_strongest(&floored));
    }

    #[test]
    fn an_upright_phone_video_is_watched_standing() {
        let source = Source {
            rotation: 90,
            ..clip(50.0, 60.0)
        };
        assert_eq!(source.shown_size(), (1080, 1920));
        assert_eq!(turned(1280, 720, 270), (720, 1280));
        assert_eq!(turned(1280, 720, 180), (1280, 720));
    }

    #[test]
    fn sizes_stay_even() {
        assert_eq!(scaled(1366, 767, 540), (962, 540));
        assert_eq!(scaled(853, 481, 1080), (852, 480));
    }
}
