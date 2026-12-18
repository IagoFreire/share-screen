//! A whole monitor through DXGI Desktop Duplication: what Chromium (and so the Electron
//! app) captured screens with. Windows.Graphics.Capture can only drop its yellow border
//! from Windows 11 on; this one never draws it, so Windows 10 uses it for screens.
//!
//! It has no frame events: a ticker asks for the newest picture a few times per frame. Each
//! picture is copied into a texture of our own, which also gets the mouse pointer (this
//! capture leaves it out), and handed back to Windows right away.
//!
//! A window on Windows 10 is cut out of its screen's picture (`window_copy`), so the
//! ticker and the pointer drawing are shared with it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_GDI_COMPATIBLE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Texture2D,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_FOUND, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource, IDXGISurface1,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HDC, HMONITOR};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, ICONINFO,
};
use windows::core::Interface;

use super::capture::Signal;
use super::gpu::Gpu;

/// How often the ticker asks for a picture: above the 60 fps a live can go up to.
const TICK: Duration = Duration::from_millis(8);

/// Wakes the video thread every `TICK` until dropped.
pub struct Ticker(Arc<AtomicBool>);

impl Ticker {
    pub fn start(signal: Sender<Signal>) -> Result<Self> {
        let ticking = Arc::new(AtomicBool::new(true));
        let running = Arc::clone(&ticking);
        std::thread::Builder::new()
            .name("janja-capture-tick".into())
            .spawn(move || {
                while running.load(Ordering::Relaxed) && signal.send(Signal::FrameReady).is_ok() {
                    std::thread::sleep(TICK);
                }
            })?;
        Ok(Self(ticking))
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

pub struct Duplication {
    gpu_device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutput1,
    duplication: Option<IDXGIOutputDuplication>,
    /// The monitor's place on the desktop, for the pointer.
    bounds: RECT,
    picture: ID3D11Texture2D,
    width: u32,
    height: u32,
    /// Whether `picture` holds a screen yet.
    filled: bool,
    _ticker: Option<Ticker>,
}

/// A copy of the newest picture, pointer included.
pub struct Picture {
    pub texture: ID3D11Texture2D,
    pub width: u32,
    pub height: u32,
    pub time_100ns: i64,
}

impl Duplication {
    pub fn start(gpu: &Gpu, monitor: isize, signal: Sender<Signal>) -> Result<Self> {
        Ok(Self {
            _ticker: Some(Ticker::start(signal)?),
            ..Self::open(&gpu.device, &gpu.context, monitor)?
        })
    }

    /// Without a ticker of its own: for whoever already wakes the video thread.
    pub fn open(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        monitor: isize,
    ) -> Result<Self> {
        let output = output_for(device, HMONITOR(monitor as _))?;
        // SAFETY: a description read from a live output.
        let desc = unsafe { output.GetDesc()? };
        if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
            && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
        {
            bail!("tela girada");
        }
        let bounds = desc.DesktopCoordinates;
        let width = (bounds.right - bounds.left).max(2) as u32;
        let height = (bounds.bottom - bounds.top).max(2) as u32;
        let duplication = duplicate_device(device, &output)?;
        let picture = own_texture(device, width, height, true)?;
        Ok(Self {
            gpu_device: device.clone(),
            context: context.clone(),
            output,
            duplication: Some(duplication),
            bounds,
            picture,
            width,
            height,
            filled: false,
            _ticker: None,
        })
    }

    /// Where the screen sits on the desktop.
    pub fn bounds(&self) -> RECT {
        self.bounds
    }

    /// The last screen picture taken, if any: still right when `latest` has nothing new.
    pub fn picture(&self) -> Option<&ID3D11Texture2D> {
        self.filled.then_some(&self.picture)
    }

    /// The newest picture, if the screen (or the pointer) changed since the last one.
    pub fn latest(&mut self) -> Result<Option<Picture>> {
        let Some(duplication) = self.duplication.clone() else {
            // Lost (a resolution change, the lock screen, a game taking the screen): retry.
            self.duplication = duplicate_device(&self.gpu_device, &self.output).ok();
            return Ok(None);
        };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        // SAFETY: out-parameters owned here; every acquired frame is released below.
        let acquired = unsafe { duplication.AcquireNextFrame(0, &mut info, &mut resource) };
        match acquired {
            Ok(()) => {}
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST => {
                self.duplication = None;
                return Ok(None);
            }
            Err(error) => return Err(error).context("duplicação da tela"),
        }
        let copied = resource
            .context("sem imagem")
            .and_then(|resource| Ok(resource.cast::<ID3D11Texture2D>()?))
            .map(|desktop| {
                // SAFETY: same size and format, both textures of this device.
                unsafe { self.context.CopyResource(&self.picture, &desktop) };
            });
        // SAFETY: pairs with the AcquireNextFrame above.
        let released = unsafe { duplication.ReleaseFrame() };
        copied?;
        if let Err(error) = released
            && error.code() == DXGI_ERROR_ACCESS_LOST
        {
            self.duplication = None;
        }
        self.filled = true;
        self.draw_pointer();
        Ok(Some(Picture {
            texture: self.picture.clone(),
            width: self.width,
            height: self.height,
            time_100ns: time_100ns(info.LastPresentTime),
        }))
    }

    /// The pointer, as Windows draws it, onto our copy (GDI can draw on this texture).
    fn draw_pointer(&self) {
        let Ok(surface) = self.picture.cast::<IDXGISurface1>() else {
            return;
        };
        // SAFETY: the DC is released right after drawing.
        unsafe {
            let Ok(dc) = surface.GetDC(false) else {
                return;
            };
            draw_pointer(dc, self.bounds);
            let _ = surface.ReleaseDC(None);
        }
    }
}

/// Draws the mouse pointer onto `dc`, which shows the desktop's `area`, if it is over it.
pub fn draw_pointer(dc: HDC, area: RECT) {
    let mut cursor = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: plain Win32 queries on a live DC; the icon's bitmaps are deleted.
    unsafe {
        if GetCursorInfo(&mut cursor).is_err() || cursor.flags.0 & CURSOR_SHOWING.0 == 0 {
            return;
        }
        let mut icon = ICONINFO::default();
        if GetIconInfo(cursor.hCursor.into(), &mut icon).is_err() {
            return;
        }
        let _ = DeleteObject(icon.hbmMask.into());
        if !icon.hbmColor.is_invalid() {
            let _ = DeleteObject(icon.hbmColor.into());
        }
        let at = POINT {
            x: cursor.ptScreenPos.x - icon.xHotspot as i32 - area.left,
            y: cursor.ptScreenPos.y - icon.yHotspot as i32 - area.top,
        };
        if at.x >= area.right - area.left || at.y >= area.bottom - area.top {
            return;
        }
        let _ = DrawIconEx(
            dc,
            at.x,
            at.y,
            cursor.hCursor.into(),
            0,
            0,
            0,
            None,
            DI_NORMAL,
        );
    }
}

/// The output of this device's adapter that shows `monitor`; none when the monitor hangs
/// off another graphics card.
fn output_for(device: &ID3D11Device, monitor: HMONITOR) -> Result<IDXGIOutput1> {
    let device: IDXGIDevice = device.cast()?;
    // SAFETY: enumeration over a live adapter.
    unsafe {
        let adapter = device.GetAdapter()?;
        for index in 0.. {
            let output = match adapter.EnumOutputs(index) {
                Ok(output) => output,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(error.into()),
            };
            if output.GetDesc()?.Monitor == monitor {
                return Ok(output.cast()?);
            }
        }
    }
    bail!("a tela está em outra placa de vídeo")
}

fn duplicate_device(
    device: &ID3D11Device,
    output: &IDXGIOutput1,
) -> Result<IDXGIOutputDuplication> {
    // SAFETY: a live output and device.
    Ok(unsafe { output.DuplicateOutput(device)? })
}

/// A picture texture of our own; `gdi` lets GDI draw on it (the pointer).
pub fn own_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    gdi: bool,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: if gdi {
            D3D11_RESOURCE_MISC_GDI_COMPATIBLE.0 as u32
        } else {
            0
        },
    };
    let mut texture = None;
    // SAFETY: a plain description and out-parameter.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
    texture.context("textura da tela")
}

/// A performance-counter time in the 100 ns ticks Windows.Graphics.Capture uses; "now"
/// when only the pointer moved (Windows gives no time then).
pub fn time_100ns(counter: i64) -> i64 {
    let mut frequency = 0;
    let mut now = 0;
    // SAFETY: plain out-parameters.
    unsafe {
        let _ = QueryPerformanceFrequency(&mut frequency);
        if counter == 0 {
            let _ = QueryPerformanceCounter(&mut now);
        }
    }
    let ticks = if counter == 0 { now } else { counter };
    if frequency <= 0 {
        return 0;
    }
    (i128::from(ticks) * 10_000_000 / i128::from(frequency)) as i64
}
