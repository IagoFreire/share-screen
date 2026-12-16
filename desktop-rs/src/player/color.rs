//! NV12 (what the decoder outputs) to RGBA (what egui draws), BT.709 limited range: the
//! colour space hardware encoders tag HD screen captures with.

/// One NV12 picture: a full-size luma plane, then a half-size plane of interleaved U/V.
pub struct Nv12<'a> {
    pub width: usize,
    pub height: usize,
    /// Bytes from one row to the next, in both planes.
    pub pitch: usize,
    pub luma: &'a [u8],
    pub chroma: &'a [u8],
}

/// Rows converted per worker; a 1080p picture splits across a handful of threads.
const ROWS_PER_BAND: usize = 128;

pub fn nv12_to_rgba(picture: &Nv12) -> Vec<u8> {
    let row_bytes = picture.width * 4;
    let mut rgba = vec![0u8; row_bytes * picture.height];
    std::thread::scope(|scope| {
        for (band, rows) in rgba.chunks_mut(row_bytes * ROWS_PER_BAND).enumerate() {
            scope.spawn(move || {
                let first_row = band * ROWS_PER_BAND;
                for (offset, out) in rows.chunks_exact_mut(row_bytes).enumerate() {
                    convert_row(picture, first_row + offset, out);
                }
            });
        }
    });
    rgba
}

fn convert_row(picture: &Nv12, row: usize, out: &mut [u8]) {
    let luma = &picture.luma[row * picture.pitch..];
    let chroma = &picture.chroma[(row / 2) * picture.pitch..];
    for (x, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let y = i32::from(luma[x]);
        let u = i32::from(chroma[x & !1]);
        let v = i32::from(chroma[(x & !1) + 1]);
        let [r, g, b] = bt709(y, u, v);
        pixel.copy_from_slice(&[r, g, b, 255]);
    }
}

/// Fixed point (×1024) BT.709, limited range.
fn bt709(y: i32, u: i32, v: i32) -> [u8; 3] {
    let c = (y - 16) * 1192;
    let d = u - 128;
    let e = v - 128;
    let clamp = |value: i32| ((value + 512) >> 10).clamp(0, 255) as u8;
    [
        clamp(c + 1836 * e),
        clamp(c - 218 * d - 546 * e),
        clamp(c + 2163 * d),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(y: u8, u: u8, v: u8) -> Vec<u8> {
        let (width, height) = (4, 2);
        let luma = vec![y; width * height];
        let chroma: Vec<u8> = [u, v].repeat(width / 2 * height / 2);
        nv12_to_rgba(&Nv12 {
            width,
            height,
            pitch: width,
            luma: &luma,
            chroma: &chroma,
        })
    }

    #[test]
    fn limited_range_black_and_white_reach_the_ends() {
        assert_eq!(&flat(16, 128, 128)[..4], &[0, 0, 0, 255]);
        assert_eq!(&flat(235, 128, 128)[..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn pure_red_comes_out_red() {
        // BT.709 limited-range red.
        let pixel = &flat(63, 102, 240)[..4];
        assert!(
            pixel[0] > 245 && pixel[1] < 10 && pixel[2] < 10,
            "{pixel:?}"
        );
    }

    #[test]
    fn padded_rows_are_skipped() {
        let luma = [16, 16, 99, 99, 235, 235, 99, 99];
        let chroma = [128, 128, 99, 99];
        let rgba = nv12_to_rgba(&Nv12 {
            width: 2,
            height: 2,
            pitch: 4,
            luma: &luma,
            chroma: &chroma,
        });
        assert_eq!(rgba[0], 0);
        assert_eq!(rgba[8], 255);
        assert_eq!(rgba.len(), 16);
    }
}
