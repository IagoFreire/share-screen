//! H.264 decoding through Windows' own decoder (Media Foundation's H.264 MFT), the one
//! Chromium uses on Windows too: it plays the High profile presenters send
//! (`avc1.640033`), which the small software decoders don't.
//!
//! Chunks go in as Annex B access units, as the presenter's encoder emits them; pictures
//! come out as NV12 and leave as NV12, packed (see `color.rs`): the graphics card turns
//! them into colour as it draws them.
//!
//! Given a Direct3D 11 device, the same decoder decodes on the graphics card (DXVA), as
//! in Chromium; without one (or if the card says no) it decodes on the processor.

use std::mem::ManuallyDrop;

use anyhow::{Context, Result, bail};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MSH264DecoderMFT, CODECAPI_AVLowLatencyMode, IMF2DBuffer, IMFDXGIDeviceManager,
    IMFMediaType, IMFSample, IMFTransform, MF_E_NOTACCEPTING, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE, MF_SA_D3D11_AWARE, MF_VERSION,
    MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFMediaType_Video, MFSTARTUP_NOSOCKET, MFStartup, MFT_MESSAGE_COMMAND_FLUSH,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFVideoArea, MFVideoFormat_H264, MFVideoFormat_NV12,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};

use windows::core::Interface;

use super::color::{Nv12, pack};
use crate::broadcast::gpu::Gpu;

/// One decoded picture, ready for the screen: NV12 planes without row padding.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub luma: Vec<u8>,
    pub chroma: Vec<u8>,
}

/// The picture's size as the decoder lays it out: `stored_height` is the padded buffer
/// (a 1080p stream decodes into 1088 rows), `width`/`height` the part that is shown.
#[derive(Clone, Copy)]
struct Layout {
    stored_width: usize,
    stored_height: usize,
    width: usize,
    height: usize,
}

pub struct H264Decoder {
    transform: IMFTransform,
    layout: Option<Layout>,
    /// The decoder hands out its own samples, or wants ours of `output_size`.
    provides_samples: bool,
    output_size: u32,
    /// The graphics card it decodes on, kept alive as long as the decoder.
    _hardware: Option<Hardware>,
}

struct Hardware {
    _manager: IMFDXGIDeviceManager,
    _gpu: Gpu,
}

/// 100 ns units, Media Foundation's clock.
const HNS_PER_US: i64 = 10;

impl H264Decoder {
    /// Must be called on the thread that will use the decoder (it joins COM there).
    pub fn new() -> Result<Self> {
        // SAFETY: plain COM/MF calls on this thread; every interface used below is owned
        // by the returned decoder and released with it.
        unsafe {
            // S_FALSE (already initialized on this thread) is fine too.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("Media Foundation")?;
            let transform: IMFTransform =
                CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)
                    .context("decodificador H.264 do Windows")?;
            if let Ok(attributes) = transform.GetAttributes() {
                // Output each picture as soon as it decodes, instead of holding a few back
                // for B-frame reordering the realtime encoders never use.
                let _ = attributes.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }
            // Before the formats: the decoder offers different ones with a device.
            let hardware = match use_graphics_card(&transform) {
                Ok(hardware) => Some(hardware),
                Err(error) => {
                    eprintln!("janja: H.264 decodificado no processador: {error:#}");
                    None
                }
            };
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            transform.SetInputType(0, &input, 0)?;
            let mut decoder = Self {
                transform,
                layout: None,
                provides_samples: false,
                output_size: 0,
                _hardware: hardware,
            };
            decoder.choose_output()?;
            decoder
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            Ok(decoder)
        }
    }

    /// Picks NV12 among the outputs on offer, and learns the picture's layout from it.
    fn choose_output(&mut self) -> Result<()> {
        // SAFETY: see `new`.
        unsafe {
            let mut index = 0;
            let chosen = loop {
                let Ok(candidate) = self.transform.GetOutputAvailableType(0, index) else {
                    bail!("o decodificador não oferece NV12");
                };
                if candidate.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
                    break candidate;
                }
                index += 1;
            };
            self.transform.SetOutputType(0, &chosen, 0)?;
            self.layout = layout_of(&chosen);
            let info = self.transform.GetOutputStreamInfo(0)?;
            self.provides_samples = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
            self.output_size = info.cbSize;
            Ok(())
        }
    }

    /// Throws away whatever is inside, for a fresh start on the next keyframe.
    pub fn flush(&mut self) {
        // SAFETY: see `new`.
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }

    /// Decodes one access unit; returns the pictures it completed (usually one).
    pub fn decode(&mut self, data: &[u8], timestamp_us: i64) -> Result<Vec<Picture>> {
        let sample = input_sample(data, timestamp_us)?;
        let mut pictures = Vec::new();
        // SAFETY: see `new`.
        let accepted = unsafe { self.transform.ProcessInput(0, &sample, 0) };
        match accepted {
            Ok(()) => {}
            Err(error) if error.code() == MF_E_NOTACCEPTING => {
                // Full: take what is ready, then the decoder has room again.
                self.drain(&mut pictures)?;
                // SAFETY: see `new`.
                unsafe { self.transform.ProcessInput(0, &sample, 0) }?;
            }
            Err(error) => return Err(error.into()),
        }
        self.drain(&mut pictures)?;
        Ok(pictures)
    }

    fn drain(&mut self, pictures: &mut Vec<Picture>) -> Result<()> {
        loop {
            let ours = if self.provides_samples {
                None
            } else {
                Some(output_sample(self.output_size)?)
            };
            let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(ours),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0u32;
            // SAFETY: see `new`; the buffer's sample and events are released right after.
            let result = unsafe { self.transform.ProcessOutput(0, &mut buffers, &mut status) };
            let [buffer] = buffers;
            let sample = ManuallyDrop::into_inner(buffer.pSample);
            drop(ManuallyDrop::into_inner(buffer.pEvents));
            match result {
                Ok(()) => {
                    if let Some(picture) = sample.as_ref().and_then(|s| self.picture(s)) {
                        pictures.push(picture);
                    }
                }
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                // The first keyframe (or a new size) settles the real output format.
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    self.choose_output()?
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn picture(&self, sample: &IMFSample) -> Option<Picture> {
        let layout = self.layout?;
        // SAFETY: the buffer stays locked only while its bytes are read below, and the
        // slice never reaches past what the lock vouches for.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer().ok()?;
            // Samples the decoder allocates are 2D (with their own pitch); ours are plain
            // memory, packed at the picture's stored width.
            if let Ok(two_d) = buffer.cast::<IMF2DBuffer>() {
                let mut scanline0 = std::ptr::null_mut();
                let mut pitch = 0i32;
                two_d.Lock2D(&mut scanline0, &mut pitch).ok()?;
                let picture = (pitch > 0 && !scanline0.is_null()).then(|| {
                    let pitch = pitch as usize;
                    let total = pitch * layout.stored_height * 3 / 2;
                    convert(layout, pitch, std::slice::from_raw_parts(scanline0, total))
                });
                let _ = two_d.Unlock2D();
                return picture;
            }
            let mut start = std::ptr::null_mut();
            let mut length = 0u32;
            buffer.Lock(&mut start, None, Some(&mut length)).ok()?;
            let pitch = layout.stored_width;
            let total = pitch * layout.stored_height * 3 / 2;
            let picture = (!start.is_null() && length as usize >= total)
                .then(|| convert(layout, pitch, std::slice::from_raw_parts(start, total)));
            let _ = buffer.Unlock();
            picture
        }
    }
}

/// Hands the decoder a Direct3D 11 device of its own, for DXVA decoding.
fn use_graphics_card(transform: &IMFTransform) -> Result<Hardware> {
    // SAFETY: COM calls on owned interfaces; the manager and device live in the returned
    // value, as long as the decoder that uses them.
    unsafe {
        let aware = transform
            .GetAttributes()
            .and_then(|attributes| attributes.GetUINT32(&MF_SA_D3D11_AWARE))
            .unwrap_or(0);
        if aware == 0 {
            bail!("o decodificador não usa Direct3D 11");
        }
        let gpu = Gpu::new(None)?;
        let mut token = 0u32;
        let mut manager = None;
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager: IMFDXGIDeviceManager = manager.context("DXGI device manager")?;
        manager.ResetDevice(&gpu.device, token)?;
        transform
            .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)
            .context("a placa de vídeo recusou o H.264")?;
        Ok(Hardware {
            _manager: manager,
            _gpu: gpu,
        })
    }
}

/// NV12 planes laid out at `pitch` bytes a row → the shown part, packed.
fn convert(layout: Layout, pitch: usize, bytes: &[u8]) -> Picture {
    let (luma, chroma) = bytes.split_at(pitch * layout.stored_height);
    let (luma, chroma) = pack(&Nv12 {
        width: layout.width,
        height: layout.height,
        pitch,
        luma,
        chroma,
    });
    Picture {
        width: layout.width,
        height: layout.height,
        luma,
        chroma,
    }
}

fn layout_of(media_type: &IMFMediaType) -> Option<Layout> {
    // SAFETY: reads attributes of a media type this module owns into a local of the
    // exact size asked for.
    unsafe {
        let size = media_type.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
        let stored_width = (size >> 32) as usize;
        let stored_height = (size & 0xffff_ffff) as usize;
        let mut area = MFVideoArea::default();
        let shown = media_type
            .GetBlob(
                &MF_MT_MINIMUM_DISPLAY_APERTURE,
                std::slice::from_raw_parts_mut(
                    (&mut area as *mut MFVideoArea).cast::<u8>(),
                    size_of::<MFVideoArea>(),
                ),
                None,
            )
            .is_ok()
            && area.Area.cx > 0
            && area.Area.cy > 0;
        let (width, height) = if shown {
            (area.Area.cx as usize, area.Area.cy as usize)
        } else {
            (stored_width, stored_height)
        };
        (stored_width > 0 && stored_height > 0).then_some(Layout {
            stored_width,
            stored_height,
            width: width.min(stored_width),
            height: height.min(stored_height),
        })
    }
}

fn input_sample(data: &[u8], timestamp_us: i64) -> Result<IMFSample> {
    // SAFETY: the buffer is locked only for the copy, and sized for it.
    unsafe {
        let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut target = std::ptr::null_mut();
        buffer.Lock(&mut target, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(data.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(timestamp_us * HNS_PER_US)?;
        Ok(sample)
    }
}

fn output_sample(size: u32) -> Result<IMFSample> {
    // SAFETY: plain MF object creation.
    unsafe {
        let buffer = MFCreateMemoryBuffer(size.max(1))?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        Ok(sample)
    }
}
