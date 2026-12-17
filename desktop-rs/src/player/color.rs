//! NV12, what the decoder outputs: a full-size plane of luma, then a half-size plane of
//! interleaved U/V. The planes go to the graphics card as they are and become colour
//! there (`ui/video_paint.rs`, BT.709 limited range); here they only lose the padding the
//! decoder leaves at the end of each row.

/// One NV12 picture as the decoder lays it out.
pub struct Nv12<'a> {
    pub width: usize,
    pub height: usize,
    /// Bytes from one row to the next, in both planes.
    pub pitch: usize,
    pub luma: &'a [u8],
    pub chroma: &'a [u8],
}

/// Bytes in one row of the U/V plane: a U and a V for every two pixels.
pub fn chroma_row_bytes(width: usize) -> usize {
    width.div_ceil(2) * 2
}

/// The planes packed row after row, `width` bytes of luma and `chroma_row_bytes` of U/V.
pub fn pack(picture: &Nv12) -> (Vec<u8>, Vec<u8>) {
    let chroma_width = chroma_row_bytes(picture.width);
    let chroma_rows = picture.height.div_ceil(2);
    let mut luma = Vec::with_capacity(picture.width * picture.height);
    for row in picture.luma.chunks(picture.pitch).take(picture.height) {
        luma.extend_from_slice(&row[..picture.width]);
    }
    let mut chroma = Vec::with_capacity(chroma_width * chroma_rows);
    for row in picture.chroma.chunks(picture.pitch).take(chroma_rows) {
        chroma.extend_from_slice(&row[..chroma_width]);
    }
    (luma, chroma)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padded_rows_are_cut_to_the_picture() {
        let luma = [1, 2, 99, 99, 3, 4, 99, 99];
        let chroma = [5, 6, 99, 99];
        let (luma, chroma) = pack(&Nv12 {
            width: 2,
            height: 2,
            pitch: 4,
            luma: &luma,
            chroma: &chroma,
        });
        assert_eq!(luma, [1, 2, 3, 4]);
        assert_eq!(chroma, [5, 6]);
    }

    #[test]
    fn odd_widths_keep_the_last_pair_of_colours() {
        assert_eq!(chroma_row_bytes(1279), 1280);
        assert_eq!(chroma_row_bytes(1280), 1280);
    }
}
