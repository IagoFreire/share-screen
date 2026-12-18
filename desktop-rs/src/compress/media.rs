//! Reading a video and writing it again smaller, with Windows' own Media Foundation: the
//! Source Reader decodes (and resizes) it, the Sink Writer encodes H.264 or H.265 + AAC
//! into an MP4, or WMV + WMA into a WMV.
//! Nothing to install: every Windows 10/11 has both.

use std::path::Path;

use anyhow::{Context, Result, bail};
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonRateControlMode, IMFAttributes,
    IMFMediaType, IMFSinkWriter, IMFSourceReader, MF_MT_AAC_PAYLOAD_TYPE,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION, MF_PD_DURATION,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_DISABLE_THROTTLING,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ANY_STREAM, MF_SOURCE_READER_CONSTANTS,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_SOURCE_READERF_STREAMTICK,
    MF_TRANSCODE_CONTAINERTYPE, MF_VERSION, MFAudioFormat_AAC, MFAudioFormat_PCM,
    MFAudioFormat_WMAudioV8, MFCreateAttributes, MFCreateMediaType, MFCreateSinkWriterFromURL,
    MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video, MFSTARTUP_NOSOCKET,
    MFStartup, MFT_ENUM_FLAG_ALL, MFTranscodeContainerType_ASF, MFTranscodeContainerType_MPEG4,
    MFTranscodeGetAudioOutputAvailableTypes, MFVideoFormat_H264, MFVideoFormat_HEVC,
    MFVideoFormat_NV12, MFVideoFormat_WMV3, MFVideoInterlace_Progressive,
    eAVEncCommonRateControlMode_UnconstrainedVBR, eAVEncH264VProfile_High,
    eAVEncH265VProfile_Main_420_8,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING, Interface};

use super::format::Format;
use super::plan::{Plan, Source};

const HNS_PER_SECOND: f64 = 10_000_000.0;
/// AAC takes only these; anything else is resampled to the first.
const AAC_RATES: [u32; 2] = [48_000, 44_100];
const AAC_CHANNELS: u32 = 2;

/// Joins COM and Media Foundation on this thread (both are counted, so repeats are fine).
fn start() -> Result<()> {
    // SAFETY: plain per-thread initialisation.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("Media Foundation")
    }
}

fn pack(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn unpack(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

fn stream(index: MF_SOURCE_READER_CONSTANTS) -> u32 {
    index.0 as u32
}

fn attributes(pairs: &[(&GUID, u32)]) -> Result<IMFAttributes> {
    let mut made = None;
    // SAFETY: attributes created and filled here.
    unsafe {
        MFCreateAttributes(&mut made, pairs.len() as u32)?;
        let made = made.context("atributos")?;
        for (key, value) in pairs {
            made.SetUINT32(*key, *value)?;
        }
        Ok(made)
    }
}

fn open_reader(path: &Path) -> Result<IMFSourceReader> {
    let settings = attributes(&[(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)])?;
    // SAFETY: the path string and attributes live through the call.
    unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path), &settings) }
        .context("O Windows não conseguiu abrir esse vídeo")
}

/// Length, picture and sound of the file at `path`.
pub fn probe(path: &Path) -> Result<Source> {
    start()?;
    let bytes = std::fs::metadata(path)
        .context("Não deu para ler o arquivo")?
        .len();
    let reader = open_reader(path)?;
    // SAFETY: queries on a reader owned here.
    unsafe {
        let duration = reader
            .GetPresentationAttribute(stream(MF_SOURCE_READER_MEDIASOURCE), &MF_PD_DURATION)
            .context("O vídeo não diz quanto tempo tem")?;
        let duration = u64::try_from(&duration).context("duração")?;
        let video = reader
            .GetNativeMediaType(stream(MF_SOURCE_READER_FIRST_VIDEO_STREAM), 0)
            .context("Esse arquivo não tem vídeo")?;
        let (width, height) = unpack(video.GetUINT64(&MF_MT_FRAME_SIZE).context("tamanho")?);
        let fps = video
            .GetUINT64(&MF_MT_FRAME_RATE)
            .ok()
            .map(unpack)
            .filter(|(_, den)| *den > 0)
            .map_or(0.0, |(num, den)| f64::from(num) / f64::from(den));
        let rotation = video.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360;
        let has_audio = reader
            .GetNativeMediaType(stream(MF_SOURCE_READER_FIRST_AUDIO_STREAM), 0)
            .is_ok();
        let seconds = duration as f64 / HNS_PER_SECOND;
        if seconds <= 0.0 || width == 0 || height == 0 {
            bail!("Esse vídeo parece vazio");
        }
        Ok(Source {
            bytes,
            seconds,
            width,
            height,
            fps,
            has_audio,
            rotation,
        })
    }
}

fn video_type(subtype: &GUID, plan: &Plan) -> Result<IMFMediaType> {
    // SAFETY: setters on a media type owned here.
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media.SetUINT64(&MF_MT_FRAME_SIZE, pack(plan.width, plan.height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, pack(plan.fps, 1))?;
        media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(media)
    }
}

#[derive(Debug, Clone, Copy)]
struct Pcm {
    rate: u32,
    channels: u32,
}

fn pcm_type(pcm: Pcm) -> Result<IMFMediaType> {
    let block = pcm.channels * 2;
    // SAFETY: setters on a media type owned here.
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, pcm.rate)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, pcm.channels)?;
        media.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block)?;
        media.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, pcm.rate * block)?;
        Ok(media)
    }
}

fn aac_type(pcm: Pcm, kbps: u32) -> Result<IMFMediaType> {
    // SAFETY: setters on a media type owned here.
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, pcm.rate)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, pcm.channels)?;
        media.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, kbps * 1000 / 8)?;
        media.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        Ok(media)
    }
}

/// WMA only takes the exact types its encoder lists: the richest one at or under `kbps`
/// for this sound, else the leanest.
fn wma_type(pcm: Pcm, kbps: u32) -> Result<IMFMediaType> {
    let target = kbps * 1000 / 8;
    // SAFETY: queries on a collection and media types owned here.
    let offered: Vec<(u32, IMFMediaType)> = unsafe {
        let types = MFTranscodeGetAudioOutputAvailableTypes(
            &MFAudioFormat_WMAudioV8,
            MFT_ENUM_FLAG_ALL.0 as u32,
            None,
        )
        .context("O Windows não tem o codificador de som WMA")?;
        (0..types.GetElementCount()?)
            .filter_map(|index| types.GetElement(index).ok()?.cast::<IMFMediaType>().ok())
            .filter(|media| {
                media.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).ok() == Some(pcm.rate)
                    && media.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).ok() == Some(pcm.channels)
            })
            .filter_map(|media| {
                let bytes = media.GetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND).ok()?;
                Some((bytes, media))
            })
            .collect()
    };
    let under = offered
        .iter()
        .filter(|(bytes, _)| *bytes <= target)
        .max_by_key(|(bytes, _)| *bytes);
    let leanest = offered.iter().min_by_key(|(bytes, _)| *bytes);
    under
        .or(leanest)
        .map(|(_, media)| media.clone())
        .context("O codificador de som WMA não aceitou esse áudio")
}

/// The container, the encoded picture and its profile for a format.
fn video_codec(format: Format) -> (&'static GUID, &'static GUID, Option<u32>) {
    match format {
        Format::H264 => (
            &MFTranscodeContainerType_MPEG4,
            &MFVideoFormat_H264,
            Some(eAVEncH264VProfile_High.0 as u32),
        ),
        Format::Hevc => (
            &MFTranscodeContainerType_MPEG4,
            &MFVideoFormat_HEVC,
            Some(eAVEncH265VProfile_Main_420_8.0 as u32),
        ),
        Format::Wmv => (&MFTranscodeContainerType_ASF, &MFVideoFormat_WMV3, None),
    }
}

/// Asks the reader for NV12 at the plan's size (it resizes); falls back to the source's
/// own size, and says which it got.
fn ask_for_pictures(reader: &IMFSourceReader, plan: &Plan) -> Result<Plan> {
    let index = stream(MF_SOURCE_READER_FIRST_VIDEO_STREAM);
    // SAFETY: calls on a reader and types owned here.
    unsafe {
        if reader
            .SetCurrentMediaType(index, None, &video_type(&MFVideoFormat_NV12, plan)?)
            .is_err()
        {
            let plain = MFCreateMediaType()?;
            plain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            plain.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader
                .SetCurrentMediaType(index, None, &plain)
                .context("O Windows não consegue decodificar esse vídeo")?;
        }
        let got = reader.GetCurrentMediaType(index)?;
        let (width, height) = unpack(got.GetUINT64(&MF_MT_FRAME_SIZE)?);
        if width % 2 != 0 || height % 2 != 0 {
            bail!("O vídeo tem um tamanho ímpar ({width}×{height}) que o Windows não redimensiona");
        }
        Ok(Plan {
            width,
            height,
            ..*plan
        })
    }
}

/// Asks the reader for 16-bit PCM AAC can take: stereo at 48 or 44.1 kHz, else what the
/// file has, when AAC takes that.
fn ask_for_sound(reader: &IMFSourceReader) -> Result<Pcm> {
    let index = stream(MF_SOURCE_READER_FIRST_AUDIO_STREAM);
    // SAFETY: calls on a reader and types owned here.
    unsafe {
        for rate in AAC_RATES {
            let pcm = Pcm {
                rate,
                channels: AAC_CHANNELS,
            };
            if reader
                .SetCurrentMediaType(index, None, &pcm_type(pcm)?)
                .is_ok()
            {
                return Ok(pcm);
            }
        }
        let plain = MFCreateMediaType()?;
        plain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        plain.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        plain.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        reader
            .SetCurrentMediaType(index, None, &plain)
            .context("O Windows não consegue decodificar o som desse vídeo")?;
        let got = reader.GetCurrentMediaType(index)?;
        let pcm = Pcm {
            rate: got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
            channels: got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
        };
        if !AAC_RATES.contains(&pcm.rate) || pcm.channels > AAC_CHANNELS {
            bail!(
                "O som desse vídeo ({} Hz, {} canais) não dá para converter",
                pcm.rate,
                pcm.channels
            );
        }
        Ok(pcm)
    }
}

struct Writer {
    sink: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
}

fn open_writer(
    output: &Path,
    plan: &Plan,
    format: Format,
    sound: Option<Pcm>,
    hardware: bool,
) -> Result<Writer> {
    let (container, codec, profile) = video_codec(format);
    let settings = attributes(&[
        (
            &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
            u32::from(hardware),
        ),
        (&MF_SINK_WRITER_DISABLE_THROTTLING, 1),
    ])?;
    // The encoder's rate control: an average over the whole video, spent where it's needed.
    // WMV keeps its own steady rate, set on the encoded type.
    let encoding = match format {
        Format::Wmv => None,
        Format::H264 | Format::Hevc => Some(attributes(&[
            (
                &CODECAPI_AVEncCommonRateControlMode,
                eAVEncCommonRateControlMode_UnconstrainedVBR.0 as u32,
            ),
            (&CODECAPI_AVEncCommonMeanBitRate, plan.video_kbps * 1000),
        ])?),
    };
    let refused = match format {
        Format::Hevc => {
            "Este PC não tem codificador H.265. Escolha MP4 (H.264) ou instale as Extensões \
             de Vídeo HEVC da Microsoft Store"
        }
        Format::H264 | Format::Wmv => "O codificador de vídeo do Windows recusou esse tamanho",
    };
    // SAFETY: calls on objects owned here; strings and types live through each call.
    unsafe {
        settings.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, container)?;
        let sink = MFCreateSinkWriterFromURL(&HSTRING::from(output), None, &settings)
            .context("Não deu para criar o arquivo compactado")?;
        let encoded = video_type(codec, plan)?;
        encoded.SetUINT32(&MF_MT_AVG_BITRATE, plan.video_kbps * 1000)?;
        if let Some(profile) = profile {
            encoded.SetUINT32(&MF_MT_MPEG2_PROFILE, profile)?;
        }
        let video = sink.AddStream(&encoded).context(refused)?;
        sink.SetInputMediaType(
            video,
            &video_type(&MFVideoFormat_NV12, plan)?,
            encoding.as_ref(),
        )
        .context(refused)?;
        let audio = match sound {
            Some(pcm) => {
                let encoded = match format {
                    Format::Wmv => wma_type(pcm, plan.audio_kbps)?,
                    Format::H264 | Format::Hevc => aac_type(pcm, plan.audio_kbps)?,
                };
                let index = sink.AddStream(&encoded).context("codificador de som")?;
                sink.SetInputMediaType(index, &pcm_type(pcm)?, None)
                    .context("O codificador de som do Windows recusou esse áudio")?;
                Some(index)
            }
            None => None,
        };
        sink.BeginWriting()
            .context("Não deu para começar a gravar")?;
        Ok(Writer { sink, video, audio })
    }
}

/// Keeps pictures at most `fps` a second, dropping the ones in between.
struct FrameGate {
    interval: i64,
    next: i64,
}

impl FrameGate {
    fn new(source_fps: f64, fps: u32) -> Option<Self> {
        (source_fps > f64::from(fps) + 0.5).then(|| Self {
            interval: (HNS_PER_SECOND / f64::from(fps)) as i64,
            next: 0,
        })
    }

    fn keep(&mut self, time: i64) -> bool {
        if time + self.interval / 4 < self.next {
            return false;
        }
        self.next = self.next.max(time - self.interval / 4) + self.interval;
        true
    }
}

pub enum Ended {
    Finished,
    Cancelled,
}

/// One sample out of the reader.
struct Read {
    index: u32,
    flags: u32,
    time: i64,
    sample: Option<windows::Win32::Media::MediaFoundation::IMFSample>,
}

fn read(reader: &IMFSourceReader) -> Result<Read> {
    let mut read = Read {
        index: 0,
        flags: 0,
        time: 0,
        sample: None,
    };
    // SAFETY: the out-pointers live through the call.
    unsafe {
        reader
            .ReadSample(
                stream(MF_SOURCE_READER_ANY_STREAM),
                0,
                Some(&mut read.index),
                Some(&mut read.flags),
                Some(&mut read.time),
                Some(&mut read.sample),
            )
            .context("Erro lendo o vídeo")?;
    }
    if read.flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
        bail!("Erro lendo o vídeo");
    }
    Ok(read)
}

fn select_streams(reader: &IMFSourceReader, sound: bool) -> Result<()> {
    // SAFETY: calls on a reader owned by the caller.
    unsafe {
        reader.SetStreamSelection(stream(MF_SOURCE_READER_ALL_STREAMS), false)?;
        reader.SetStreamSelection(stream(MF_SOURCE_READER_FIRST_VIDEO_STREAM), true)?;
        if sound {
            reader.SetStreamSelection(stream(MF_SOURCE_READER_FIRST_AUDIO_STREAM), true)?;
        }
    }
    Ok(())
}

/// Writes `input` again at `output`, as the plan says. `progress` hears how far along it
/// is (0 to 1) and answers whether to go on.
pub fn transcode(
    input: &Path,
    output: &Path,
    source: &Source,
    plan: &Plan,
    format: Format,
    hardware: bool,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<Ended> {
    start()?;
    let reader = open_reader(input)?;
    select_streams(&reader, source.has_audio)?;
    // The reader turns phone videos upright itself, so the copy is written standing and
    // needs no turn of its own.
    let (width, height) = super::plan::turned(plan.width, plan.height, source.rotation);
    let upright = Plan {
        width,
        height,
        ..*plan
    };
    let plan = ask_for_pictures(&reader, &upright)?;
    let sound = if source.has_audio {
        Some(ask_for_sound(&reader)?)
    } else {
        None
    };
    let writer = open_writer(output, &plan, format, sound, hardware)?;
    let mut gate = FrameGate::new(source.fps, plan.fps);
    let frame_length = (HNS_PER_SECOND / f64::from(plan.fps)) as i64;
    let mut video_stream = None;
    let mut ended = 0;
    let streams = 1 + usize::from(sound.is_some());
    let total = (source.seconds * HNS_PER_SECOND).max(1.0);

    while ended < streams {
        let read = read(&reader)?;
        let is_video = match video_stream {
            Some(index) => index == read.index,
            None => {
                let found = is_video(&reader, read.index);
                if found {
                    video_stream = Some(read.index);
                }
                found
            }
        };
        if read.flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            ended += 1;
            continue;
        }
        let target = if is_video {
            writer.video
        } else {
            match writer.audio {
                Some(index) => index,
                None => continue,
            }
        };
        if read.flags & MF_SOURCE_READERF_STREAMTICK.0 as u32 != 0 {
            // SAFETY: a call on the writer owned here.
            unsafe {
                let _ = writer.sink.SendStreamTick(target, read.time.max(0));
            }
        }
        let Some(sample) = read.sample else {
            continue;
        };
        if read.time < 0 {
            continue;
        }
        if is_video {
            if let Some(gate) = &mut gate
                && !gate.keep(read.time)
            {
                continue;
            }
            // SAFETY: a setter on a sample this loop owns.
            unsafe {
                let _ = sample.SetSampleDuration(frame_length);
            }
            if !progress((read.time as f64 / total).clamp(0.0, 1.0) as f32) {
                return Ok(Ended::Cancelled);
            }
        }
        // SAFETY: the sample and writer live through the call.
        unsafe {
            writer
                .sink
                .WriteSample(target, &sample)
                .context("Erro gravando o vídeo compactado")?;
        }
    }
    // SAFETY: a call on the writer owned here.
    unsafe { writer.sink.Finalize() }.context("Erro fechando o vídeo compactado")?;
    progress(1.0);
    Ok(Ended::Finished)
}

fn is_video(reader: &IMFSourceReader, index: u32) -> bool {
    // SAFETY: queries on a reader owned by the caller.
    unsafe {
        reader
            .GetCurrentMediaType(index)
            .and_then(|media| media.GetGUID(&MF_MT_MAJOR_TYPE))
            .is_ok_and(|major| major == MFMediaType_Video)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_pack_like_media_foundation() {
        assert_eq!(unpack(pack(1920, 1080)), (1920, 1080));
        assert_eq!(pack(30, 1), (30 << 32) | 1);
    }

    #[test]
    fn the_gate_halves_60_fps() {
        let mut gate = FrameGate::new(60.0, 30).expect("60 is above 30");
        let kept = (0..60i64)
            .filter(|frame| gate.keep(frame * 10_000_000 / 60))
            .count();
        assert_eq!(kept, 30);
        assert!(FrameGate::new(30.0, 30).is_none());
    }
}
