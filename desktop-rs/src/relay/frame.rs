//! The relay's binary frames (shared/src/protocol.ts), little-endian:
//! `[slot u8][type u8][timestamp f64][clock u32][flags u8][payload…]`.

use serde_json::Value;

pub const FRAME_HEADER_BYTES: usize = 15;

const FLAG_KEYFRAME: u8 = 0b0000_0001;
const LAYER_SHIFT: u8 = 1;
const LAYER_MASK: u8 = 0b0000_0110;
const VARIANT_SHIFT: u8 = 3;
const VARIANT_MASK: u8 = 0b1111_1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    Video,
    Audio,
    Control,
    Unknown(u8),
}

impl FrameType {
    fn from_byte(byte: u8) -> Self {
        match byte {
            0 => Self::Video,
            1 => Self::Audio,
            2 => Self::Control,
            other => Self::Unknown(other),
        }
    }

    fn to_byte(self) -> u8 {
        match self {
            Self::Video => 0,
            Self::Audio => 1,
            Self::Control => 2,
            Self::Unknown(other) => other,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame<'a> {
    pub slot: u8,
    pub kind: FrameType,
    /// Capture or send time, ms since the epoch.
    pub timestamp: f64,
    pub clock: u32,
    pub key_frame: bool,
    /// Simulcast layer, 0 (best) to 3.
    pub layer: u8,
    /// An audio frame's mix variant (AudioVariant): 0 has every app.
    pub variant: u8,
    pub payload: &'a [u8],
}

pub fn encode(frame: &Frame<'_>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME_HEADER_BYTES + frame.payload.len());
    bytes.push(frame.slot);
    bytes.push(frame.kind.to_byte());
    bytes.extend_from_slice(&frame.timestamp.to_le_bytes());
    bytes.extend_from_slice(&frame.clock.to_le_bytes());
    let key = if frame.key_frame { FLAG_KEYFRAME } else { 0 };
    bytes.push(
        key | ((frame.layer << LAYER_SHIFT) & LAYER_MASK)
            | ((frame.variant << VARIANT_SHIFT) & VARIANT_MASK),
    );
    bytes.extend_from_slice(frame.payload);
    bytes
}

/// `None` for anything shorter than a header.
pub fn decode(bytes: &[u8]) -> Option<Frame<'_>> {
    if bytes.len() < FRAME_HEADER_BYTES {
        return None;
    }
    let timestamp = f64::from_le_bytes(bytes[2..10].try_into().ok()?);
    let clock = u32::from_le_bytes(bytes[10..14].try_into().ok()?);
    let flags = bytes[14];
    Some(Frame {
        slot: bytes[0],
        kind: FrameType::from_byte(bytes[1]),
        timestamp,
        clock,
        key_frame: flags & FLAG_KEYFRAME != 0,
        layer: (flags & LAYER_MASK) >> LAYER_SHIFT,
        variant: (flags & VARIANT_MASK) >> VARIANT_SHIFT,
        payload: &bytes[FRAME_HEADER_BYTES..],
    })
}

/// A control message (JSON) as the relay expects it (`encodeControlMessage`).
pub fn encode_control(slot: u8, message: &Value, now_ms: f64) -> Vec<u8> {
    let payload = message.to_string();
    encode(&Frame {
        slot,
        kind: FrameType::Control,
        timestamp: now_ms,
        clock: 0,
        key_frame: false,
        layer: 0,
        variant: 0,
        payload: payload.as_bytes(),
    })
}

/// The JSON of a control frame; `None` for media frames and malformed ones.
pub fn decode_control(bytes: &[u8]) -> Option<Value> {
    let frame = decode(bytes)?;
    if frame.kind != FrameType::Control {
        return None;
    }
    serde_json::from_slice(frame.payload).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_a_video_frame_with_its_flags() {
        let frame = Frame {
            slot: 2,
            kind: FrameType::Video,
            timestamp: 1_700_000_000_123.5,
            clock: 42,
            key_frame: true,
            layer: 3,
            variant: 0,
            payload: &[9, 8, 7],
        };
        let bytes = encode(&frame);
        assert_eq!(bytes.len(), FRAME_HEADER_BYTES + 3);
        assert_eq!(decode(&bytes), Some(frame));
    }

    #[test]
    fn carries_an_audio_frames_mix_variant() {
        let frame = Frame {
            slot: 0,
            kind: FrameType::Audio,
            timestamp: 1.0,
            clock: 1,
            key_frame: false,
            layer: 0,
            variant: 8,
            payload: &[1],
        };
        let bytes = encode(&frame);
        assert_eq!(bytes[14], 8 << 3);
        assert_eq!(decode(&bytes), Some(frame));
    }

    #[test]
    fn matches_the_typescript_header_layout() {
        let bytes = encode_control(0, &json!({"kind": "request-active-broadcasts"}), 1.0);
        assert_eq!(bytes[0], 0);
        assert_eq!(bytes[1], 2);
        assert_eq!(&bytes[2..10], &1.0f64.to_le_bytes());
        assert_eq!(&bytes[10..14], &[0, 0, 0, 0]);
        assert_eq!(bytes[14], 0);
        assert_eq!(
            decode_control(&bytes),
            Some(json!({"kind": "request-active-broadcasts"}))
        );
    }

    #[test]
    fn rejects_short_and_media_frames_as_control() {
        assert_eq!(decode(&[0; 14]), None);
        let audio = encode(&Frame {
            slot: 0,
            kind: FrameType::Audio,
            timestamp: 0.0,
            clock: 0,
            key_frame: false,
            layer: 0,
            variant: 0,
            payload: b"{}",
        });
        assert_eq!(decode_control(&audio), None);
    }
}
