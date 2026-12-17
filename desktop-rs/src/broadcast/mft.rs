//! Media Foundation setup for the H.264 encoders: finding the GPU's, describing the
//! stream to it, and the realtime settings (low latency, no B-frames, a keyframe every
//! ten seconds, the bitrate).

use anyhow::{Context, Result};
use windows::Win32::Foundation::LUID;
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVEncCommonMaxBitRate, CODECAPI_AVEncCommonMeanBitRate,
    CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount,
    CODECAPI_AVEncMPVGOPSize, CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode,
    ICodecAPI, IMFActivate, IMFMediaType, IMFTransform, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MFCreateMediaType, MFMediaType_Video,
    MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_ADAPTER_LUID, MFT_ENUM_FLAG, MFT_ENUM_FLAG_HARDWARE,
    MFT_ENUM_FLAG_SORTANDFILTER, MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive,
    eAVEncCommonRateControlMode_PeakConstrainedVBR, eAVEncH264VProfile_High,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface};

/// What the encoder is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
}

/// A keyframe every ten seconds (KEYFRAME_INTERVAL_MS in the current app); viewers who
/// join in between ask for one.
const KEYFRAME_INTERVAL_SECONDS: u32 = 10;
/// Peaks allowed above the mean bitrate, for scene changes.
const PEAK_OVER_MEAN: u32 = 2;

/// A GPU H.264 encoder Windows knows about, with the adapter it runs on.
pub struct HardwareEncoder {
    pub activate: IMFActivate,
    pub adapter: Option<LUID>,
}

/// The GPU encoders taking NV12 and making H.264, best first (Windows' own order).
pub fn hardware_encoders() -> Vec<HardwareEncoder> {
    let input = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_NV12,
    };
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    let flags = MFT_ENUM_FLAG(MFT_ENUM_FLAG_HARDWARE.0 | MFT_ENUM_FLAG_SORTANDFILTER.0);
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: MFTEnumEx hands back a CoTaskMem array of `count` activates; each is taken
    // out (so it is released by Rust) before the array itself is freed.
    unsafe {
        let listed = MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            Some(&input),
            Some(&output),
            &mut list,
            &mut count,
        );
        if listed.is_err() || list.is_null() {
            return Vec::new();
        }
        let found: Vec<IMFActivate> = std::slice::from_raw_parts_mut(list, count as usize)
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        CoTaskMemFree(Some(list as *const _));
        found
            .into_iter()
            .map(|activate| {
                let adapter = activate
                    .GetUINT64(&MFT_ENUM_ADAPTER_LUID)
                    .ok()
                    .map(|luid| LUID {
                        LowPart: luid as u32,
                        HighPart: (luid >> 32) as i32,
                    });
                HardwareEncoder { activate, adapter }
            })
            .collect()
    }
}

fn pack(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn video_type(subtype: &GUID, settings: Settings) -> Result<IMFMediaType> {
    // SAFETY: attribute setters on a media type owned here.
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        media.SetUINT64(&MF_MT_FRAME_SIZE, pack(settings.width, settings.height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, pack(settings.fps, 1))?;
        media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(media)
    }
}

/// Output first (encoders want it that way), then input: High profile H.264 from NV12.
pub fn set_types(transform: &IMFTransform, settings: Settings) -> Result<()> {
    let output = video_type(&MFVideoFormat_H264, settings)?;
    let input = video_type(&MFVideoFormat_NV12, settings)?;
    // SAFETY: setters and calls on objects owned by the caller.
    unsafe {
        output.SetUINT32(&MF_MT_AVG_BITRATE, settings.bitrate_kbps * 1000)?;
        output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        transform
            .SetOutputType(0, &output, 0)
            .context("tipo de saída do codificador")?;
        transform
            .SetInputType(0, &input, 0)
            .context("tipo de entrada do codificador")?;
    }
    Ok(())
}

fn set_value(api: &ICodecAPI, key: &GUID, value: VARIANT) {
    // SAFETY: the variant lives through the call. Encoders that don't support a setting
    // say so, and keep their default: none of these is essential.
    unsafe {
        let _ = api.SetValue(key, &value);
    }
}

/// The realtime settings. Called before and after the types: some encoders only take
/// the rate control mode before, others only after.
pub fn apply_settings(transform: &IMFTransform, settings: Settings) {
    let Ok(api) = transform.cast::<ICodecAPI>() else {
        return;
    };
    let bitrate = settings.bitrate_kbps * 1000;
    set_value(&api, &CODECAPI_AVLowLatencyMode, VARIANT::from(true));
    set_value(
        &api,
        &CODECAPI_AVEncCommonRateControlMode,
        VARIANT::from(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32),
    );
    set_value(
        &api,
        &CODECAPI_AVEncCommonMeanBitRate,
        VARIANT::from(bitrate),
    );
    set_value(
        &api,
        &CODECAPI_AVEncCommonMaxBitRate,
        VARIANT::from(bitrate * PEAK_OVER_MEAN),
    );
    set_value(
        &api,
        &CODECAPI_AVEncMPVDefaultBPictureCount,
        VARIANT::from(0u32),
    );
    set_value(
        &api,
        &CODECAPI_AVEncMPVGOPSize,
        VARIANT::from(settings.fps * KEYFRAME_INTERVAL_SECONDS),
    );
}

/// A new bitrate for a running encoder, without a new keyframe; fails where the encoder
/// only takes it at setup.
pub fn change_bitrate(transform: &IMFTransform, bitrate_kbps: u32) -> Result<()> {
    let api: ICodecAPI = transform.cast()?;
    let bitrate = bitrate_kbps * 1000;
    // SAFETY: the variants live through the calls.
    unsafe {
        api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bitrate))?;
        let _ = api.SetValue(
            &CODECAPI_AVEncCommonMaxBitRate,
            &VARIANT::from(bitrate * PEAK_OVER_MEAN),
        );
    }
    Ok(())
}

/// The next picture in comes out as a keyframe.
pub fn force_keyframe(transform: &IMFTransform) {
    if let Ok(api) = transform.cast::<ICodecAPI>() {
        set_value(&api, &CODECAPI_AVEncVideoForceKeyFrame, VARIANT::from(1u32));
    }
}
