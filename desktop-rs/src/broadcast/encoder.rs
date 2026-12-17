//! H.264 out of NV12 pictures, through Media Foundation: the GPU's encoder when there is
//! one (fed straight from the GPU texture), else Windows' software encoder (fed a copy
//! read back to memory).
//!
//! GPU encoders run asynchronously: they say when they want a picture (NeedInput) and
//! when one is encoded (HaveOutput), through events a helper thread waits on.

use std::mem::ManuallyDrop;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Media::MediaFoundation::{
    CLSID_MSH264EncoderMFT, IMF2DBuffer, IMFDXGIDeviceManager, IMFMediaEventGenerator, IMFSample,
    IMFTransform, MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS, METransformHaveOutput,
    METransformNeedInput, MEUnknown, MF_E_NOTACCEPTING, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_LOW_LATENCY, MF_MT_MPEG_SEQUENCE_HEADER,
    MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION, MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer,
    MFCreateMemoryBuffer, MFCreateSample, MFSTARTUP_NOSOCKET, MFSampleExtension_CleanPoint,
    MFShutdownObject, MFStartup, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{GUID, HRESULT, Interface};

use super::convert::Nv12Texture;
use super::gpu::Gpu;
use super::mft::{
    HardwareEncoder, Settings, apply_settings, change_bitrate, force_keyframe, set_types,
};
use super::parameter_sets::ParameterSetKeeper;
use super::readback::Readback;

/// One encoded picture, Annex B with the parameter sets on every keyframe.
pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub keyframe: bool,
    /// Capture time, in 100 ns ticks of the performance counter.
    pub time_100ns: i64,
}

/// Pictures the GPU encoder may hold at once: one fewer than the converter's ring, so
/// the texture being written next is never one still being read.
const MAX_IN_FLIGHT: usize = 3;
/// How long to wait for a picture just handed in to come out encoded.
const OUTPUT_WAIT: Duration = Duration::from_millis(12);
/// An encoder that takes nothing and gives nothing for this long is stuck.
const HUNG_AFTER: Duration = Duration::from_secs(3);
const HNS_PER_SECOND: i64 = 10_000_000;

enum Mode {
    /// The GPU's: events come through `events`; `credits` is how many pictures it asked for.
    Hardware {
        _manager: IMFDXGIDeviceManager,
        events: Receiver<u32>,
        credits: usize,
    },
    Software {
        readback: Readback,
    },
}

pub struct Encoder {
    transform: IMFTransform,
    mode: Mode,
    settings: Settings,
    provides_samples: bool,
    output_size: u32,
    in_flight: usize,
    last_progress: Instant,
    keeper: ParameterSetKeeper,
    ready: Vec<EncodedFrame>,
}

/// Joins COM and Media Foundation on this thread (both are counted, so repeats are fine).
fn start_media_foundation() -> Result<()> {
    // SAFETY: plain per-thread initialisation.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("Media Foundation")
    }
}

impl Encoder {
    pub fn hardware(choice: &HardwareEncoder, gpu: &Gpu, settings: Settings) -> Result<Self> {
        start_media_foundation()?;
        // SAFETY: COM/MF calls on objects owned by the returned encoder.
        unsafe {
            let transform: IMFTransform = choice.activate.ActivateObject()?;
            let attributes = transform.GetAttributes()?;
            attributes
                .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                .context("codificador assíncrono")?;
            let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
            let mut token = 0u32;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager: IMFDXGIDeviceManager = manager.context("DXGI device manager")?;
            manager.ResetDevice(&gpu.device, token)?;
            transform
                .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)
                .context("codificador sem Direct3D")?;
            let events = watch_events(&transform)?;
            let mode = Mode::Hardware {
                _manager: manager,
                events,
                credits: 0,
            };
            Self::finish(transform, mode, settings)
        }
    }

    pub fn software(settings: Settings) -> Result<Self> {
        start_media_foundation()?;
        // SAFETY: plain COM creation.
        let transform: IMFTransform = unsafe {
            CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)
                .context("codificador H.264 do Windows")?
        };
        let mode = Mode::Software {
            readback: Readback::default(),
        };
        Self::finish(transform, mode, settings)
    }

    fn finish(transform: IMFTransform, mode: Mode, settings: Settings) -> Result<Self> {
        apply_settings(&transform, settings);
        set_types(&transform, settings)?;
        apply_settings(&transform, settings);
        // SAFETY: calls on the transform owned here.
        let info = unsafe {
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            transform.GetOutputStreamInfo(0)?
        };
        let mut encoder = Self {
            provides_samples: info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0,
            output_size: info.cbSize.max(settings.width * settings.height),
            transform,
            mode,
            settings,
            in_flight: 0,
            last_progress: Instant::now(),
            keeper: ParameterSetKeeper::default(),
            ready: Vec::new(),
        };
        encoder.learn_sequence_header();
        Ok(encoder)
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Follows the upload: the same encoder, a new bitrate.
    pub fn set_bitrate(&mut self, bitrate_kbps: u32) -> Result<()> {
        change_bitrate(&self.transform, bitrate_kbps)?;
        self.settings.bitrate_kbps = bitrate_kbps;
        Ok(())
    }

    pub fn is_hardware(&self) -> bool {
        matches!(self.mode, Mode::Hardware { .. })
    }

    /// Whether a picture handed in now would be taken; when not, the frame is skipped
    /// before it is even converted. Errors when the encoder has stopped working.
    pub fn can_accept(&mut self) -> Result<bool> {
        self.pump(Duration::ZERO)?;
        let accepting = match &self.mode {
            Mode::Hardware { credits, .. } => *credits > 0 && self.in_flight < MAX_IN_FLIGHT,
            Mode::Software { .. } => true,
        };
        if !accepting && self.last_progress.elapsed() > HUNG_AFTER {
            bail!("o codificador travou");
        }
        Ok(accepting)
    }

    /// Hands in one picture; what came out encoded so far is in `take`.
    pub fn encode(
        &mut self,
        gpu: &Gpu,
        picture: &Nv12Texture,
        time_100ns: i64,
        keyframe: bool,
    ) -> Result<()> {
        let sample = match &mut self.mode {
            Mode::Hardware { .. } => texture_sample(&picture.texture)?,
            Mode::Software { readback } => memory_sample(&readback.read(gpu, picture)?)?,
        };
        // SAFETY: calls on objects owned here.
        unsafe {
            sample.SetSampleTime(time_100ns)?;
            sample.SetSampleDuration(HNS_PER_SECOND / i64::from(self.settings.fps.max(1)))?;
        }
        if keyframe {
            force_keyframe(&self.transform);
        }
        if let Mode::Hardware { credits, .. } = &mut self.mode {
            *credits = credits.saturating_sub(1);
        }
        self.in_flight += 1;
        // SAFETY: as above.
        match unsafe { self.transform.ProcessInput(0, &sample, 0) } {
            Ok(()) => {}
            Err(error) if error.code() == MF_E_NOTACCEPTING && !self.is_hardware() => {
                self.drain()?;
                // SAFETY: as above.
                unsafe { self.transform.ProcessInput(0, &sample, 0)? };
            }
            Err(error) => return Err(error).context("codificador recusou o quadro"),
        }
        match self.mode {
            Mode::Hardware { .. } => self.pump(OUTPUT_WAIT),
            Mode::Software { .. } => self.drain(),
        }
    }

    /// The pictures encoded since the last call, in order.
    pub fn take(&mut self) -> Vec<EncodedFrame> {
        std::mem::take(&mut self.ready)
    }

    /// Handles the GPU encoder's events, waiting up to `wait` for an output if a picture
    /// is still inside.
    fn pump(&mut self, wait: Duration) -> Result<()> {
        let deadline = Instant::now() + wait;
        loop {
            let Mode::Hardware {
                events, credits, ..
            } = &mut self.mode
            else {
                return Ok(());
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            let waiting = self.in_flight > 0 && !remaining.is_zero();
            let event = if waiting {
                events.recv_timeout(remaining)
            } else {
                events.try_recv().map_err(|_| RecvTimeoutError::Timeout)
            };
            let kind = match event {
                Ok(kind) => kind,
                Err(RecvTimeoutError::Timeout) => return Ok(()),
                Err(RecvTimeoutError::Disconnected) => bail!("o codificador parou"),
            };
            if kind == METransformNeedInput.0 as u32 {
                *credits += 1;
                self.last_progress = Instant::now();
            } else if kind == METransformHaveOutput.0 as u32 {
                self.output_one()?;
                // One picture out is what the wait was for; the rest stays queued.
                if waiting {
                    return self.pump(Duration::ZERO);
                }
            }
        }
    }

    /// Takes everything the software encoder has ready.
    fn drain(&mut self) -> Result<()> {
        while self.output_one()? {}
        Ok(())
    }

    /// One ProcessOutput; false when the encoder has nothing more for now.
    fn output_one(&mut self) -> Result<bool> {
        let ours = if self.provides_samples {
            None
        } else {
            Some(memory_sample_of(self.output_size)?)
        };
        let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            pSample: ManuallyDrop::new(ours),
            dwStatus: 0,
            pEvents: ManuallyDrop::new(None),
        }];
        let mut status = 0u32;
        // SAFETY: the buffer's sample and events are taken back right after the call.
        let result = unsafe { self.transform.ProcessOutput(0, &mut buffers, &mut status) };
        let [buffer] = buffers;
        let sample = ManuallyDrop::into_inner(buffer.pSample);
        drop(ManuallyDrop::into_inner(buffer.pEvents));
        match result {
            Ok(()) => {
                if let Some(sample) = sample {
                    self.collect(&sample)?;
                }
                Ok(true)
            }
            Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(false),
            Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                self.renegotiate_output()?;
                Ok(true)
            }
            Err(error) => Err(error).context("codificador falhou"),
        }
    }

    fn collect(&mut self, sample: &IMFSample) -> Result<()> {
        self.in_flight = self.in_flight.saturating_sub(1);
        self.last_progress = Instant::now();
        // SAFETY: the buffer stays locked only while its bytes are copied.
        let (data, keyframe, time_100ns) = unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut start = std::ptr::null_mut();
            let mut length = 0u32;
            buffer.Lock(&mut start, None, Some(&mut length))?;
            let data = if start.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(start, length as usize).to_vec()
            };
            let _ = buffer.Unlock();
            let keyframe = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            (data, keyframe, sample.GetSampleTime().unwrap_or(0))
        };
        if data.is_empty() {
            return Ok(());
        }
        let data = if keyframe {
            self.keeper.complete(data)
        } else {
            data
        };
        self.ready.push(EncodedFrame {
            data,
            keyframe,
            time_100ns,
        });
        Ok(())
    }

    fn renegotiate_output(&mut self) -> Result<()> {
        // SAFETY: calls on the transform owned here.
        unsafe {
            let offered = self.transform.GetOutputAvailableType(0, 0)?;
            self.transform.SetOutputType(0, &offered, 0)?;
            let info = self.transform.GetOutputStreamInfo(0)?;
            self.provides_samples = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0;
            self.output_size = info.cbSize.max(self.settings.width * self.settings.height);
        }
        self.learn_sequence_header();
        Ok(())
    }

    /// Encoders that keep SPS/PPS out of the stream put them on the output type.
    fn learn_sequence_header(&mut self) {
        // SAFETY: reads a blob of the size the media type reports into a buffer that size.
        unsafe {
            let Ok(current) = self.transform.GetOutputCurrentType(0) else {
                return;
            };
            let Ok(size) = current.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) else {
                return;
            };
            let mut header = vec![0u8; size as usize];
            if current
                .GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut header, None)
                .is_ok()
            {
                self.keeper.learn(&header);
            }
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: shutting down our own transform; wakes the event thread so it ends.
        unsafe {
            if let Ok(generator) = self.transform.cast::<IMFMediaEventGenerator>() {
                let _ = generator.QueueEvent(
                    MEUnknown.0 as u32,
                    &GUID::zeroed(),
                    HRESULT(0),
                    std::ptr::null(),
                );
            }
            let _ = MFShutdownObject(&self.transform);
        }
    }
}

/// An interface moved to the thread that waits on it; the async encoder is free-threaded.
struct SendGenerator(IMFMediaEventGenerator);
// SAFETY: asynchronous MFTs are required to be callable from any thread.
unsafe impl Send for SendGenerator {}

/// Starts the thread passing the encoder's events on; it ends with the encoder.
fn watch_events(transform: &IMFTransform) -> Result<Receiver<u32>> {
    let generator = SendGenerator(transform.cast()?);
    let (sender, receiver): (Sender<u32>, Receiver<u32>) = channel();
    std::thread::Builder::new()
        .name("encoder-events".into())
        .spawn(move || {
            let generator = generator;
            loop {
                // SAFETY: blocking wait on the generator this thread holds.
                let event = unsafe {
                    generator
                        .0
                        .GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0))
                };
                let Ok(event) = event else { return };
                // SAFETY: reads the type of an event we own.
                let Ok(kind) = (unsafe { event.GetType() }) else {
                    return;
                };
                if kind == MEUnknown.0 as u32 || sender.send(kind).is_err() {
                    return;
                }
            }
        })?;
    Ok(receiver)
}

fn texture_sample(texture: &ID3D11Texture2D) -> Result<IMFSample> {
    // SAFETY: wraps our live texture; the sample keeps it referenced.
    unsafe {
        let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, texture, 0, false)?;
        if let Ok(two_d) = buffer.cast::<IMF2DBuffer>() {
            buffer.SetCurrentLength(two_d.GetContiguousLength()?)?;
        }
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        Ok(sample)
    }
}

fn memory_sample(bytes: &[u8]) -> Result<IMFSample> {
    // SAFETY: the buffer is locked only for the copy, and sized for it.
    unsafe {
        let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
        let mut target = std::ptr::null_mut();
        buffer.Lock(&mut target, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        Ok(sample)
    }
}

fn memory_sample_of(size: u32) -> Result<IMFSample> {
    // SAFETY: plain MF object creation.
    unsafe {
        let buffer = MFCreateMemoryBuffer(size.max(1))?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        Ok(sample)
    }
}
