//! A screen or a window as Direct3D textures, through Windows.Graphics.Capture: the same
//! capture Chromium uses for the current app, without its copies.
//!
//! Frames are only delivered when the picture changes. A frame is used and let go right
//! away: they come from a pool of two, and one held on to starves the capture (the live
//! froze under fullscreen games in the current app until it stopped doing that).
//!
//! Windows 10 can't drop the yellow border this capture draws around its source; there a
//! screen goes through Desktop Duplication instead (`duplication`) and a window is cut out
//! of it, or drawn by itself when covered (`window_copy`), like in Chromium.

use std::sync::mpsc::Sender;

use anyhow::{Context, Result};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{IInspectable, Interface, factory};

use super::duplication::Duplication;
use super::gpu::Gpu;
use super::window_copy::WindowCopy;

/// What a live shows: a whole monitor or one window, by handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Monitor(isize),
    Window(isize),
}

/// Something worth waking the video thread for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    FrameReady,
    /// The window was closed (or the monitor unplugged): the live is over.
    SourceClosed,
    /// Something else for the video thread to look at (a keyframe asked for, a pause, the end).
    Wake,
}

/// The frame being worked on; dropping it hands the texture back to the pool.
pub struct Captured {
    pub(super) _frame: Option<Direct3D11CaptureFrame>,
    pub texture: ID3D11Texture2D,
    /// The part of the texture with picture in it (a window can be smaller than the pool).
    pub width: u32,
    pub height: u32,
    /// When it was captured, in 100 ns ticks of the performance counter.
    pub time_100ns: i64,
}

pub enum Capture {
    Windows(WindowsCapture),
    Duplication(Duplication),
    Window(WindowCopy),
}

pub struct WindowsCapture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    device: IDirect3DDevice,
    pool_size: SizeInt32,
}

const POOL_BUFFERS: i32 = 2;
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

impl Capture {
    pub fn start(gpu: &Gpu, target: Target, signal: Sender<Signal>) -> Result<Self> {
        let windows = WindowsCapture::new(gpu, target, signal.clone())?;
        if windows.drops_border() {
            windows.begin()?;
            return Ok(Self::Windows(windows));
        }
        // Windows 10: never the border; only a failure here keeps it.
        let started = match target {
            Target::Monitor(monitor) => {
                Duplication::start(gpu, monitor, signal).map(Self::Duplication)
            }
            Target::Window(window) => WindowCopy::start(gpu, window, signal).map(Self::Window),
        };
        match started {
            Ok(capture) => return Ok(capture),
            Err(error) => eprintln!("janja: captura com borda amarela: {error:#}"),
        }
        windows.begin()?;
        Ok(Self::Windows(windows))
    }

    /// Desktop Duplication even where the border could be dropped, to test it anywhere.
    #[cfg(test)]
    pub fn duplication(gpu: &Gpu, target: Target, signal: Sender<Signal>) -> Result<Self> {
        Ok(match target {
            Target::Monitor(monitor) => {
                Self::Duplication(Duplication::start(gpu, monitor, signal)?)
            }
            Target::Window(window) => Self::Window(WindowCopy::start(gpu, window, signal)?),
        })
    }

    /// A window drawn by itself, as when something covers it, to test that path anywhere.
    #[cfg(test)]
    pub fn window_copy(gpu: &Gpu, target: Target, signal: Sender<Signal>) -> Result<Self> {
        let Target::Window(window) = target else {
            anyhow::bail!("only windows");
        };
        Ok(Self::Window(WindowCopy::copy_only(gpu, window, signal)?))
    }

    pub fn latest(&mut self) -> Result<Option<Captured>> {
        match self {
            Self::Windows(capture) => capture.latest(),
            Self::Duplication(capture) => Ok(capture.latest()?.map(|picture| Captured {
                _frame: None,
                texture: picture.texture,
                width: picture.width,
                height: picture.height,
                time_100ns: picture.time_100ns,
            })),
            Self::Window(capture) => capture.latest(),
        }
    }
}

impl WindowsCapture {
    fn new(gpu: &Gpu, target: Target, signal: Sender<Signal>) -> Result<Self> {
        let item = capture_item(target).context("source")?;
        let dxgi: IDXGIDevice = gpu.device.cast()?;
        // SAFETY: wraps our own live device for WinRT.
        let device: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let pool_size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &device,
            FORMAT,
            POOL_BUFFERS,
            pool_size,
        )?;
        let ready = signal.clone();
        pool.FrameArrived(
            &TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |_, _| {
                let _ = ready.send(Signal::FrameReady);
                Ok(())
            }),
        )?;
        item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                let _ = signal.send(Signal::SourceClosed);
                Ok(())
            }),
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(true);
        Ok(Self {
            pool,
            session,
            device,
            pool_size,
        })
    }

    /// Windows draws a yellow border around what it captures; from Windows 11 on it can be
    /// asked not to (the property doesn't exist on Windows 10).
    fn drops_border(&self) -> bool {
        self.session.SetIsBorderRequired(false).is_ok()
    }

    fn begin(&self) -> Result<()> {
        Ok(self.session.StartCapture()?)
    }

    /// The newest frame waiting, older ones dropped: latency over completeness.
    fn latest(&mut self) -> Result<Option<Captured>> {
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        let Some(frame) = newest else {
            return Ok(None);
        };
        let content = frame.ContentSize()?;
        // A window resized: the pool follows, and this frame (cut to the old size) still goes.
        if content.Width != self.pool_size.Width || content.Height != self.pool_size.Height {
            self.pool_size = content;
            self.pool
                .Recreate(&self.device, FORMAT, POOL_BUFFERS, content)?;
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the surface is a live D3D11 texture of our device.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let time_100ns = frame.SystemRelativeTime()?.duration;
        Ok(Some(Captured {
            _frame: Some(frame),
            texture,
            width: content.Width.max(2) as u32,
            height: content.Height.max(2) as u32,
            time_100ns,
        }))
    }
}

impl Drop for WindowsCapture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn capture_item(target: Target) -> Result<GraphicsCaptureItem> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    // SAFETY: the handles come from the source list; a stale one fails cleanly.
    unsafe {
        Ok(match target {
            Target::Monitor(handle) => interop.CreateForMonitor(HMONITOR(handle as _))?,
            Target::Window(handle) => interop.CreateForWindow(HWND(handle as _))?,
        })
    }
}
