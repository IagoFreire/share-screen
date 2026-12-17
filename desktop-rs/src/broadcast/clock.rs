//! The live's clock: the performance counter in 100 ns ticks, the one Windows.Graphics.Capture
//! stamps frames with, so video and sound share it.

use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

const TICKS_PER_SECOND: i128 = 10_000_000;

pub fn now_100ns() -> i64 {
    let mut counter = 0i64;
    let mut frequency = 0i64;
    // SAFETY: plain reads into locals.
    unsafe {
        let _ = QueryPerformanceCounter(&mut counter);
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    if frequency <= 0 {
        return 0;
    }
    (i128::from(counter) * TICKS_PER_SECOND / i128::from(frequency)) as i64
}

/// The relay's timestamps are milliseconds.
pub fn to_ms(ticks_100ns: i64) -> f64 {
    ticks_100ns as f64 / 10_000.0
}
