//! Puts the SPS/PPS back into keyframes that come without them (shared/parameterSets.ts).
//!
//! Some GPU encoders write the parameter sets into their very first keyframe only, which
//! leaves before anyone watches; every viewer joining later would get keyframes its
//! decoder cannot start on. So they are learned from every keyframe, sent or not.

const NAL_TYPE_MASK: u8 = 0x1f;
const NAL_SLICE: u8 = 1;
const NAL_IDR_SLICE: u8 = 5;
const NAL_SPS: u8 = 7;
const NAL_PPS: u8 = 8;
const NAL_ACCESS_UNIT_DELIMITER: u8 = 9;

#[derive(Default)]
pub struct ParameterSetKeeper {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

/// A start code: where it begins and where the NAL header after it is.
#[derive(Clone, Copy)]
struct StartCode {
    at: usize,
    header_at: usize,
}

fn next_start_code(data: &[u8], from: usize) -> Option<StartCode> {
    let mut i = from;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                return Some(StartCode {
                    at: i,
                    header_at: i + 3,
                });
            }
            if data[i + 2] == 0 && data[i + 3] == 1 && i + 4 < data.len() {
                return Some(StartCode {
                    at: i,
                    header_at: i + 4,
                });
            }
        }
        i += 1;
    }
    None
}

struct Leading {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    /// Where an SPS goes: after a leading access unit delimiter, if there is one.
    sps_at: usize,
    first_slice_at: Option<usize>,
}

fn read_leading(data: &[u8]) -> Leading {
    let mut leading = Leading {
        sps: None,
        pps: None,
        sps_at: 0,
        first_slice_at: None,
    };
    let mut code = next_start_code(data, 0);
    while let Some(current) = code {
        let kind = data[current.header_at] & NAL_TYPE_MASK;
        if kind == NAL_SLICE || kind == NAL_IDR_SLICE {
            leading.first_slice_at = Some(current.at);
            return leading;
        }
        let next = next_start_code(data, current.header_at + 1);
        let end = next.map_or(data.len(), |next| next.at);
        match kind {
            NAL_SPS => leading.sps = Some(data[current.at..end].to_vec()),
            NAL_PPS => leading.pps = Some(data[current.at..end].to_vec()),
            NAL_ACCESS_UNIT_DELIMITER if current.at == 0 => leading.sps_at = end,
            _ => {}
        }
        code = next;
    }
    leading
}

impl ParameterSetKeeper {
    /// Learns the SPS/PPS from a header kept outside the stream (the output media type's).
    pub fn learn(&mut self, header: &[u8]) {
        let leading = read_leading(header);
        if leading.sps.is_some() {
            self.sps = leading.sps;
        }
        if leading.pps.is_some() {
            self.pps = leading.pps;
        }
    }

    /// The keyframe with any missing SPS/PPS put back in front of its first slice.
    pub fn complete(&mut self, keyframe: Vec<u8>) -> Vec<u8> {
        let leading = read_leading(&keyframe);
        let Some(first_slice_at) = leading.first_slice_at else {
            return keyframe;
        };
        let add_sps = if leading.sps.is_some() {
            None
        } else {
            self.sps.clone()
        };
        let add_pps = if leading.pps.is_some() {
            None
        } else {
            self.pps.clone()
        };
        if let Some(sps) = leading.sps {
            self.sps = Some(sps);
        }
        if let Some(pps) = leading.pps {
            self.pps = Some(pps);
        }
        if add_sps.is_none() && add_pps.is_none() {
            return keyframe;
        }
        let extra = add_sps.as_ref().map_or(0, Vec::len) + add_pps.as_ref().map_or(0, Vec::len);
        let mut out = Vec::with_capacity(keyframe.len() + extra);
        out.extend_from_slice(&keyframe[..leading.sps_at]);
        out.extend(add_sps.unwrap_or_default());
        out.extend_from_slice(&keyframe[leading.sps_at..first_slice_at]);
        out.extend(add_pps.unwrap_or_default());
        out.extend_from_slice(&keyframe[first_slice_at..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS: [u8; 6] = [0, 0, 0, 1, 0x67, 0xAA];
    const PPS: [u8; 6] = [0, 0, 0, 1, 0x68, 0xBB];
    const IDR: [u8; 6] = [0, 0, 0, 1, 0x65, 0xCC];
    const AUD: [u8; 6] = [0, 0, 0, 1, 0x09, 0xF0];

    fn join(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    #[test]
    fn a_complete_keyframe_is_left_alone() {
        let mut keeper = ParameterSetKeeper::default();
        let frame = join(&[&SPS, &PPS, &IDR]);
        assert_eq!(keeper.complete(frame.clone()), frame);
    }

    #[test]
    fn later_keyframes_get_the_learned_parameter_sets() {
        let mut keeper = ParameterSetKeeper::default();
        keeper.complete(join(&[&SPS, &PPS, &IDR]));
        assert_eq!(keeper.complete(IDR.to_vec()), join(&[&SPS, &PPS, &IDR]));
    }

    #[test]
    fn the_sps_goes_after_a_leading_delimiter() {
        let mut keeper = ParameterSetKeeper::default();
        keeper.complete(join(&[&SPS, &PPS, &IDR]));
        assert_eq!(
            keeper.complete(join(&[&AUD, &IDR])),
            join(&[&AUD, &SPS, &PPS, &IDR])
        );
    }

    #[test]
    fn nothing_learned_yet_changes_nothing() {
        let mut keeper = ParameterSetKeeper::default();
        assert_eq!(keeper.complete(IDR.to_vec()), IDR.to_vec());
    }
}
