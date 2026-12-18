//! One window on Windows 10, without the yellow border Windows.Graphics.Capture draws
//! there: what Chromium does too.
//!
//! While nothing covers the window, it is cut out of its screen's Desktop Duplication
//! picture: fast, and right for games and videos. When another window covers part of it
//! (or it hangs off its screen), the window is asked to draw itself with `PrintWindow`
//! instead: slower, and some games and videos come out black that way, so only then.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use anyhow::Result;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GW_HWNDPREV, GWL_EXSTYLE, GetAncestor, GetWindow, GetWindowLongW, GetWindowRect,
    IsIconic, IsWindow, IsWindowVisible, WS_EX_TRANSPARENT,
};

use super::capture::{Captured, Signal};
use super::duplication::{Duplication, Ticker, draw_pointer, own_texture, time_100ns};
use super::gpu::Gpu;
use super::snapshot::{Canvas, PW_RENDERFULLCONTENT};

/// The slowest path draws at most this often: it costs the window's app a redraw.
const COPY_EVERY: Duration = Duration::from_millis(33);

pub struct WindowCopy {
    window: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// The duplication of the screen the window is on, and that screen.
    screen: Option<(isize, Duplication)>,
    /// Off in a test, to try the copy path anywhere.
    use_screen: bool,
    /// The window's picture, at the window's size.
    picture: Option<(ID3D11Texture2D, u32, u32)>,
    canvas: Option<Canvas>,
    /// Whether the last picture was cut from the screen.
    was_on_screen: bool,
    last_copy: Option<Instant>,
    closed: bool,
    signal: Sender<Signal>,
    _ticker: Ticker,
}

impl WindowCopy {
    pub fn start(gpu: &Gpu, window: isize, signal: Sender<Signal>) -> Result<Self> {
        Ok(Self {
            window: HWND(window as _),
            device: gpu.device.clone(),
            context: gpu.context.clone(),
            screen: None,
            use_screen: true,
            picture: None,
            canvas: None,
            was_on_screen: false,
            last_copy: None,
            closed: false,
            _ticker: Ticker::start(signal.clone())?,
            signal,
        })
    }

    /// Always through `PrintWindow`, to test that path anywhere.
    #[cfg(test)]
    pub fn copy_only(gpu: &Gpu, window: isize, signal: Sender<Signal>) -> Result<Self> {
        Ok(Self {
            use_screen: false,
            ..Self::start(gpu, window, signal)?
        })
    }

    pub fn latest(&mut self) -> Result<Option<Captured>> {
        // SAFETY: read-only queries on a handle; a stale one answers no.
        let (alive, minimized) = unsafe {
            (
                IsWindow(Some(self.window)).as_bool(),
                IsIconic(self.window).as_bool(),
            )
        };
        if !alive {
            if !self.closed {
                self.closed = true;
                let _ = self.signal.send(Signal::SourceClosed);
            }
            return Ok(None);
        }
        if minimized {
            return Ok(None);
        }
        let Some(area) = visible_bounds(self.window) else {
            return Ok(None);
        };
        if self.on_screen(area) {
            return self.cut_from_screen(area);
        }
        self.was_on_screen = false;
        self.copy_window(area)
    }

    /// Whether the window can be cut out of its screen: all of it on one screen we can
    /// duplicate, and nothing over it.
    fn on_screen(&mut self, area: RECT) -> bool {
        if !self.use_screen {
            return false;
        }
        // SAFETY: plain lookup.
        let monitor =
            unsafe { MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        if self.screen.as_ref().is_none_or(|(on, _)| *on != monitor) {
            self.was_on_screen = false;
            self.screen = Duplication::open(&self.device, &self.context, monitor)
                .inspect_err(|error| eprintln!("janja: janela sem recorte da tela: {error:#}"))
                .ok()
                .map(|duplication| (monitor, duplication));
        }
        self.screen
            .as_ref()
            .is_some_and(|(_, screen)| inside(area, screen.bounds()))
            && !covered(self.window, area)
    }

    fn cut_from_screen(&mut self, area: RECT) -> Result<Option<Captured>> {
        let Some((_, screen)) = self.screen.as_mut() else {
            return Ok(None);
        };
        let fresh = screen.latest()?;
        // Nothing new on the screen: the window's last cut still stands, unless it last
        // came from the other path (then the screen's last picture is cut again).
        if fresh.is_none() && self.was_on_screen {
            return Ok(None);
        }
        let Some(source) = screen.picture().cloned() else {
            return Ok(None);
        };
        let bounds = screen.bounds();
        let time = fresh.map_or_else(|| time_100ns(0), |picture| picture.time_100ns);
        let (width, height) = size(area);
        let target = self.picture_of(width, height)?;
        let region = D3D11_BOX {
            left: (area.left - bounds.left) as u32,
            top: (area.top - bounds.top) as u32,
            front: 0,
            right: (area.right - bounds.left) as u32,
            bottom: (area.bottom - bounds.top) as u32,
            back: 1,
        };
        // SAFETY: the box lies inside the screen's texture (checked by `inside`) and the
        // target has the box's size; same format, same device.
        unsafe {
            self.context
                .CopySubresourceRegion(&target, 0, 0, 0, 0, &source, 0, Some(&region));
        }
        self.was_on_screen = true;
        Ok(Some(captured(target, width, height, time)))
    }

    /// The window drawing itself into a bitmap, uploaded to the picture.
    fn copy_window(&mut self, area: RECT) -> Result<Option<Captured>> {
        if self
            .last_copy
            .is_some_and(|copied| copied.elapsed() < COPY_EVERY)
        {
            return Ok(None);
        }
        self.last_copy = Some(Instant::now());
        // PrintWindow draws the whole window rect, invisible resize borders included.
        let mut outer = RECT::default();
        // SAFETY: fills a plain struct.
        if unsafe { GetWindowRect(self.window, &mut outer) }.is_err() {
            return Ok(None);
        }
        let (outer_width, outer_height) = size(outer);
        let window = self.window;
        let Some(canvas) = self.canvas_of(outer_width, outer_height) else {
            return Ok(None);
        };
        // SAFETY: a live window drawn into our own DC.
        let printed =
            unsafe { PrintWindow(window, canvas.dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)) };
        if !printed.as_bool() {
            return Ok(None);
        }
        draw_pointer(canvas.dc, outer);
        let shown = clip(area, outer);
        let (width, height) = size(shown);
        if width < 2 || height < 2 {
            return Ok(None);
        }
        let pitch = canvas.width as u32 * 4;
        let start = ((shown.top - outer.top) as u32 * pitch + (shown.left - outer.left) as u32 * 4)
            as usize;
        let pixels = canvas.bgra()[start..].as_ptr();
        let target = self.picture_of(width, height)?;
        // SAFETY: `pixels` walks `height` rows of `pitch` bytes inside the canvas, the
        // target is a default-usage texture of exactly `width` × `height`.
        unsafe {
            self.context
                .UpdateSubresource(&target, 0, None, pixels.cast(), pitch, 0);
        }
        Ok(Some(captured(target, width, height, time_100ns(0))))
    }

    fn picture_of(&mut self, width: u32, height: u32) -> Result<ID3D11Texture2D> {
        if let Some((texture, w, h)) = &self.picture
            && (*w, *h) == (width, height)
        {
            return Ok(texture.clone());
        }
        let texture = own_texture(&self.device, width, height, false)?;
        self.picture = Some((texture.clone(), width, height));
        Ok(texture)
    }

    fn canvas_of(&mut self, width: u32, height: u32) -> Option<&Canvas> {
        let stale = self
            .canvas
            .as_ref()
            .is_none_or(|canvas| (canvas.width as u32, canvas.height as u32) != (width, height));
        if stale {
            self.canvas = Canvas::new(width as i32, height as i32);
        }
        self.canvas.as_ref()
    }
}

fn captured(texture: ID3D11Texture2D, width: u32, height: u32, time_100ns: i64) -> Captured {
    Captured {
        _frame: None,
        texture,
        width,
        height,
        time_100ns,
    }
}

/// The window as it is seen, without the invisible resize borders around it.
fn visible_bounds(window: HWND) -> Option<RECT> {
    let mut bounds = RECT::default();
    // SAFETY: fills a plain struct.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut bounds as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if read.is_err() {
        // SAFETY: fills a plain struct.
        unsafe { GetWindowRect(window, &mut bounds) }.ok()?;
    }
    let (width, height) = size(bounds);
    (width >= 2 && height >= 2).then_some(bounds)
}

/// Whether a window above this one in the stacking order hides part of `area`.
fn covered(window: HWND, area: RECT) -> bool {
    // SAFETY: read-only walk up the z-order; stale handles end it.
    let mut above = unsafe { GetWindow(window, GW_HWNDPREV) };
    while let Ok(other) = above {
        if other.is_invalid() {
            return false;
        }
        if hides(other, window, area) {
            return true;
        }
        // SAFETY: as above.
        above = unsafe { GetWindow(other, GW_HWNDPREV) };
    }
    false
}

fn hides(other: HWND, window: HWND, area: RECT) -> bool {
    // SAFETY: read-only queries on window handles.
    unsafe {
        if !IsWindowVisible(other).as_bool() || IsIconic(other).as_bool() {
            return false;
        }
        // Click-through overlays (game and Discord overlays) aren't drawn over it.
        if GetWindowLongW(other, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 {
            return false;
        }
        // The window's own menus and dialogs belong in its picture.
        if GetAncestor(other, GA_ROOTOWNER) == window {
            return false;
        }
        let mut cloaked = 0u32;
        let cloak = DwmGetWindowAttribute(
            other,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        if cloak.is_ok() && cloaked != 0 {
            return false;
        }
    }
    visible_bounds(other).is_some_and(|bounds| overlaps(bounds, area))
}

fn size(rect: RECT) -> (u32, u32) {
    (
        (rect.right - rect.left).max(0) as u32,
        (rect.bottom - rect.top).max(0) as u32,
    )
}

fn inside(area: RECT, bounds: RECT) -> bool {
    area.left >= bounds.left
        && area.top >= bounds.top
        && area.right <= bounds.right
        && area.bottom <= bounds.bottom
}

fn overlaps(a: RECT, b: RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// `area` cut down to what lies within `bounds`.
fn clip(area: RECT, bounds: RECT) -> RECT {
    RECT {
        left: area.left.max(bounds.left),
        top: area.top.max(bounds.top),
        right: area.right.min(bounds.right),
        bottom: area.bottom.min(bounds.bottom),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_window_within_its_screen_is_inside_it() {
        let screen = rect(0, 0, 1920, 1080);
        assert!(inside(rect(0, 0, 1920, 1040), screen));
        assert!(inside(rect(100, 100, 900, 700), screen));
    }

    #[test]
    fn a_window_hanging_off_its_screen_is_not_inside_it() {
        let screen = rect(0, 0, 1920, 1080);
        assert!(!inside(rect(-10, 100, 900, 700), screen));
        assert!(!inside(rect(1500, 100, 2300, 700), screen));
    }

    #[test]
    fn windows_side_by_side_do_not_overlap() {
        assert!(!overlaps(rect(0, 0, 960, 1040), rect(960, 0, 1920, 1040)));
        assert!(overlaps(rect(0, 0, 961, 1040), rect(960, 0, 1920, 1040)));
    }

    #[test]
    fn clipping_keeps_only_the_shared_part() {
        let clipped = clip(rect(-7, 0, 500, 400), rect(-14, -7, 400, 300));
        assert_eq!(
            (clipped.left, clipped.top, clipped.right, clipped.bottom),
            (-7, 0, 400, 300)
        );
    }
}
