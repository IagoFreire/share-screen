//! How the "Compactar vídeo" page writes sizes, lengths and rates, the Brazilian way.

use std::path::Path;

use crate::compress::plan::Source;

pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// "1 min 32 s · 1920×1080 · 60 fps · com som".
pub fn describe(source: &Source) -> String {
    let mut parts = vec![duration(source.seconds), {
        let (width, height) = source.shown_size();
        format!("{width}×{height}")
    }];
    if source.fps > 0.0 {
        parts.push(format!("{} fps", source.fps.round() as u32));
    }
    parts.push(
        if source.has_audio {
            "com som"
        } else {
            "sem som"
        }
        .to_owned(),
    );
    parts.join(" · ")
}

/// Sizes the way the page says them: "86,4 MB", "142 MB", "850 KB".
pub fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb < 1.0 {
        format!("{} KB", (bytes as f64 / 1000.0).round() as u64)
    } else if mb >= 100.0 {
        format!("{} MB", mb.round() as u64)
    } else {
        format!("{mb:.1} MB").replace('.', ",")
    }
}

/// "45 s", "1 min 32 s", "1 h 05 min".
pub fn duration(seconds: f64) -> String {
    let total = seconds.round() as u64;
    match (total / 3600, total % 3600 / 60, total % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m:02} min"),
    }
}

/// "7.520": thousands with a dot.
pub fn thousands(value: f64) -> String {
    let digits = (value.round() as u64).to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    out
}

pub fn percent(cut: f64) -> u32 {
    (cut * 100.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compress::plan::LIMIT_BYTES;

    #[test]
    fn sizes_read_the_brazilian_way() {
        assert_eq!(megabytes(86_400_000), "86,4 MB");
        assert_eq!(megabytes(142_300_000), "142 MB");
        assert_eq!(megabytes(850_000), "850 KB");
        assert_eq!(megabytes(LIMIT_BYTES), "20,0 MB");
    }

    #[test]
    fn durations_read_like_people_say_them() {
        assert_eq!(duration(45.2), "45 s");
        assert_eq!(duration(60.0), "1 min");
        assert_eq!(duration(92.0), "1 min 32 s");
        assert_eq!(duration(3725.0), "1 h 02 min");
    }

    #[test]
    fn big_numbers_get_dots() {
        assert_eq!(thousands(7520.4), "7.520");
        assert_eq!(thousands(980.0), "980");
        assert_eq!(thousands(1_234_567.0), "1.234.567");
    }
}
