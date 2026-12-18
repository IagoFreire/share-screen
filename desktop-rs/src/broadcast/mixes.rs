//! Muting an app of a live only for one viewer (shared/src/protocol.ts, AudioVariant). A
//! viewer can't take an app out of a mix, so the presenter makes the mixes: the full one
//! (variant 0, what everyone else hears) and one per set of apps some viewer muted, which
//! the relay names in `audio-variants`. The audio-helper hands over each app's sound apart
//! (`capture --split`); each mix gets its own Opus encoder and packets of its own variant.

use std::io::{self, Read};

use anyhow::Result;

use super::audio::{BLOCK_FRAMES, CHANNELS, EncodedAudio, Packer, is_exe_name, opus_encoder};
use super::quality::AudioPreset;

const BLOCK_SAMPLES: usize = BLOCK_FRAMES * CHANNELS as usize;

/// One app's 10 ms block: its exe name and interleaved stereo samples.
pub type AppBlock = (String, Vec<f32>);

/// Reads one `capture --split` record: `u8 count`, then per app `u8 name length`, the
/// name, and its block of f32 samples.
pub fn read_record(input: &mut impl Read) -> io::Result<Vec<AppBlock>> {
    let mut count = [0u8; 1];
    input.read_exact(&mut count)?;
    let mut bytes = vec![0u8; BLOCK_SAMPLES * 4];
    let mut blocks = Vec::with_capacity(count[0] as usize);
    for _ in 0..count[0] {
        let mut length = [0u8; 1];
        input.read_exact(&mut length)?;
        let mut name = vec![0u8; length[0] as usize];
        input.read_exact(&mut name)?;
        input.read_exact(&mut bytes)?;
        let samples = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|sample| f32::from_le_bytes(*sample))
            .collect();
        blocks.push((String::from_utf8_lossy(&name).into_owned(), samples));
    }
    Ok(blocks)
}

/// The apps' blocks summed, leaving out `muted` (lower case exe names), kept in [-1, 1].
pub fn mix(blocks: &[AppBlock], muted: &[String]) -> Vec<f32> {
    let mut mixed = vec![0.0f32; BLOCK_SAMPLES];
    for (exe, samples) in blocks {
        if muted.iter().any(|name| name.eq_ignore_ascii_case(exe)) {
            continue;
        }
        for (out, sample) in mixed.iter_mut().zip(samples) {
            *out += sample;
        }
    }
    for sample in &mut mixed {
        *sample = sample.clamp(-1.0, 1.0);
    }
    mixed
}

/// The apps viewers can mute: valid exe names, once each (any case), sorted.
pub fn app_names(blocks: &[AppBlock]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (exe, _) in blocks {
        if is_exe_name(exe) && !names.iter().any(|name| name.eq_ignore_ascii_case(exe)) {
            names.push(exe.clone());
        }
    }
    names.sort_by_key(|name| name.to_lowercase());
    names
}

struct Variant {
    id: u8,
    muted: Vec<String>,
    packer: Packer,
}

pub struct Mixes {
    preset: AudioPreset,
    latency_ms: f64,
    full: Packer,
    variants: Vec<Variant>,
    apps: Vec<String>,
}

impl Mixes {
    pub fn new(preset: AudioPreset, latency_ms: f64) -> Result<Self> {
        Ok(Self {
            full: Packer::new(opus_encoder(&preset)?, latency_ms),
            preset,
            latency_ms,
            variants: Vec::new(),
            apps: Vec::new(),
        })
    }

    /// The relay's list: a variant with the same id and apps keeps its encoder.
    pub fn set_variants(&mut self, wanted: &[(u8, Vec<String>)]) {
        let mut previous = std::mem::take(&mut self.variants);
        for (id, muted) in wanted {
            let kept = previous
                .iter()
                .position(|variant| variant.id == *id && variant.muted == *muted);
            let variant = match kept {
                Some(index) => previous.swap_remove(index),
                None => match opus_encoder(&self.preset) {
                    Ok(encoder) => Variant {
                        id: *id,
                        muted: muted.clone(),
                        packer: Packer::new(encoder, self.latency_ms),
                    },
                    Err(error) => {
                        eprintln!("janja: mistura sem {muted:?} não abriu: {error:#}");
                        continue;
                    }
                },
            };
            self.variants.push(variant);
        }
    }

    /// One record of the apps' blocks: the packets it completes (every 20 ms), and the
    /// app list when it changed.
    pub fn block(&mut self, blocks: &[AppBlock]) -> (Vec<EncodedAudio>, Option<Vec<String>>) {
        let mut packets = Vec::new();
        packets.extend(self.full.block(&mix(blocks, &[])));
        for variant in &mut self.variants {
            if let Some(mut packet) = variant.packer.block(&mix(blocks, &variant.muted)) {
                packet.variant = variant.id;
                packets.push(packet);
            }
        }
        let apps = app_names(blocks);
        let changed = (apps != self.apps).then(|| apps.clone());
        self.apps = apps;
        (packets, changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(exe: &str, value: f32) -> AppBlock {
        (exe.to_owned(), vec![value; BLOCK_SAMPLES])
    }

    fn record(blocks: &[AppBlock]) -> Vec<u8> {
        let mut bytes = vec![blocks.len() as u8];
        for (exe, samples) in blocks {
            bytes.push(exe.len() as u8);
            bytes.extend_from_slice(exe.as_bytes());
            bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        }
        bytes
    }

    #[test]
    fn reads_what_the_helper_writes() {
        let blocks = vec![block("game.exe", 0.25), block("Spotify.exe", -0.5)];
        let bytes = record(&blocks);
        let read = read_record(&mut bytes.as_slice()).expect("record");
        assert_eq!(read, blocks);
        assert_eq!(read_record(&mut [0u8].as_slice()).expect("empty"), vec![]);
    }

    #[test]
    fn a_mix_leaves_out_the_muted_apps_in_any_case() {
        let blocks = vec![block("game.exe", 0.25), block("Spotify.exe", 0.5)];
        assert_eq!(mix(&blocks, &[])[0], 0.75);
        assert_eq!(mix(&blocks, &["spotify.exe".into()])[0], 0.25);
    }

    #[test]
    fn a_loud_mix_is_kept_in_range() {
        let blocks = vec![block("a.exe", 0.8), block("b.exe", 0.8)];
        assert_eq!(mix(&blocks, &[])[0], 1.0);
    }

    #[test]
    fn lists_each_app_once_sorted() {
        let blocks = vec![
            block("Spotify.exe", 0.0),
            block("chrome.exe", 0.0),
            block("spotify.exe", 0.0),
            block("", 0.0),
        ];
        assert_eq!(app_names(&blocks), vec!["chrome.exe", "Spotify.exe"]);
    }

    #[test]
    fn every_mix_sends_its_own_packets() {
        let preset = AudioPreset {
            bitrate_kbps: 96,
            complexity: 5,
            label: "",
            hint: "",
        };
        let mut mixes = Mixes::new(preset, 0.0).expect("mixes");
        mixes.set_variants(&[(3, vec!["spotify.exe".into()])]);
        let blocks = vec![block("game.exe", 0.1), block("Spotify.exe", 0.1)];
        let (first, apps) = mixes.block(&blocks);
        assert!(first.is_empty(), "a packet takes two blocks");
        assert_eq!(apps, Some(vec!["game.exe".into(), "Spotify.exe".into()]));
        let (second, apps) = mixes.block(&blocks);
        let mut variants: Vec<u8> = second.iter().map(|packet| packet.variant).collect();
        variants.sort_unstable();
        assert_eq!(variants, vec![0, 3]);
        assert_eq!(apps, None, "the list only goes out when it changes");
    }
}
