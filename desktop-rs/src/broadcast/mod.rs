//! Going live: capture a screen or window, encode it, send it to the relay (phase 4).

pub mod audio;
pub mod capture;
pub mod choice;
pub mod clock;
pub mod convert;
mod duplication;
pub mod encoder;
pub mod gate;
pub mod gpu;
pub mod live;
pub mod mft;
mod mixes;
pub mod parameter_sets;
pub mod quality;
mod readback;
pub mod snapshot;
pub mod sounds;
pub mod sources;
pub mod system_audio;
pub mod uplink;
pub mod video;
mod window_copy;

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    use super::capture::{Capture, Signal, Target};
    use super::convert::Converter;
    use super::encoder::{EncodedFrame, Encoder};
    use super::gpu::Gpu;
    use super::mft::{Settings, hardware_encoders};
    use crate::player::h264::H264Decoder;

    const SETTINGS: Settings = Settings {
        width: 1280,
        height: 720,
        fps: 30,
        bitrate_kbps: 2500,
    };

    fn primary_monitor() -> Target {
        // SAFETY: plain lookup.
        let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        Target::Monitor(monitor.0 as isize)
    }

    /// Captures the main screen for a second and a half through `encoder`.
    fn capture_through(gpu: &Gpu, encoder: Encoder) -> Vec<EncodedFrame> {
        capture_with(gpu, encoder, Capture::start, primary_monitor())
    }

    type Start = fn(&Gpu, Target, Sender<Signal>) -> anyhow::Result<Capture>;

    fn capture_with(
        gpu: &Gpu,
        mut encoder: Encoder,
        start: Start,
        target: Target,
    ) -> Vec<EncodedFrame> {
        let (signal, signals) = channel();
        let mut capture = start(gpu, target, signal).expect("capture");
        let mut converter = Converter::new(gpu).expect("converter");
        let mut frames = Vec::new();
        let started = Instant::now();
        let mut first = true;
        while started.elapsed() < Duration::from_millis(1500) {
            if signals.recv_timeout(Duration::from_millis(50)) != Ok(Signal::FrameReady) {
                encoder.can_accept().expect("encoder alive");
                frames.extend(encoder.take());
                continue;
            }
            let Some(captured) = capture.latest().expect("frame") else {
                continue;
            };
            if !encoder.can_accept().expect("encoder alive") {
                continue;
            }
            let picture = converter
                .convert(
                    &captured.texture,
                    (captured.width, captured.height),
                    (SETTINGS.width, SETTINGS.height),
                )
                .expect("convert");
            encoder
                .encode(gpu, &picture, captured.time_100ns, first)
                .expect("encode");
            first = false;
            frames.extend(encoder.take());
        }
        std::thread::sleep(Duration::from_millis(100));
        encoder.can_accept().expect("encoder alive");
        frames.extend(encoder.take());
        frames
    }

    fn decoded_pictures(frames: &[EncodedFrame]) -> usize {
        assert!(!frames.is_empty(), "nothing encoded");
        assert!(frames[0].keyframe, "first frame is not a keyframe");
        let mut decoder = H264Decoder::new().expect("decoder");
        let mut pictures = 0;
        for frame in frames {
            for picture in decoder
                .decode(&frame.data, frame.time_100ns / 10)
                .expect("decode")
            {
                assert_eq!((picture.width, picture.height), (1280, 720));
                pictures += 1;
            }
        }
        pictures
    }

    #[test]
    #[ignore = "needs a screen and a GPU encoder"]
    fn the_gpu_encoder_makes_a_stream_the_player_decodes() {
        let choice = hardware_encoders()
            .into_iter()
            .next()
            .expect("a GPU encoder");
        let gpu = Gpu::new(choice.adapter).expect("gpu");
        let encoder = Encoder::hardware(&choice, &gpu, SETTINGS).expect("hardware encoder");
        let frames = capture_through(&gpu, encoder);
        assert!(decoded_pictures(&frames) > 0);
    }

    #[test]
    #[ignore = "needs a screen"]
    fn the_software_encoder_makes_a_stream_the_player_decodes() {
        let gpu = Gpu::new(None).expect("gpu");
        let encoder = Encoder::software(SETTINGS).expect("software encoder");
        let frames = capture_through(&gpu, encoder);
        assert!(decoded_pictures(&frames) > 0);
    }

    /// Windows 10's capture of a screen (no yellow border), tried on any Windows.
    #[test]
    #[ignore = "needs a screen"]
    fn desktop_duplication_makes_a_stream_the_player_decodes() {
        let gpu = Gpu::new(None).expect("gpu");
        let encoder = Encoder::software(SETTINGS).expect("software encoder");
        let frames = capture_with(&gpu, encoder, Capture::duplication, primary_monitor());
        assert!(decoded_pictures(&frames) > 0);
    }

    /// The window in front, as Windows 10 captures windows: cut out of the screen.
    fn front_window() -> Target {
        // SAFETY: plain lookup.
        let window = unsafe { GetForegroundWindow() };
        assert!(!window.is_invalid(), "no window in front");
        Target::Window(window.0 as isize)
    }

    #[test]
    #[ignore = "needs a screen and a window in front"]
    fn a_window_cut_from_the_screen_makes_a_stream_the_player_decodes() {
        let gpu = Gpu::new(None).expect("gpu");
        let encoder = Encoder::software(SETTINGS).expect("software encoder");
        let frames = capture_with(&gpu, encoder, Capture::duplication, front_window());
        assert!(decoded_pictures(&frames) > 0);
    }

    #[test]
    #[ignore = "needs a screen and a window in front"]
    fn a_window_drawn_by_itself_makes_a_stream_the_player_decodes() {
        let gpu = Gpu::new(None).expect("gpu");
        let encoder = Encoder::software(SETTINGS).expect("software encoder");
        let frames = capture_with(&gpu, encoder, Capture::window_copy, front_window());
        assert!(decoded_pictures(&frames) > 0);
    }
}
