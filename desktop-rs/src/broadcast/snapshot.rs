//! Small pictures for the source picker, through GDI: a screen's or a window's content
//! scaled down to thumbnail size, and a window's icon.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HALFTONE, HBITMAP, HDC,
    HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    DI_NORMAL, DrawIconEx, GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, HICON, ICON_BIG, ICON_SMALL,
    ICON_SMALL2, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETICON,
};

/// An RGBA picture.
#[derive(Clone)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Picker thumbnails, as the current app makes them.
pub const THUMB_WIDTH: i32 = 320;
pub const THUMB_HEIGHT: i32 = 180;
const ICON_SIZE: i32 = 32;
/// Draws the window as DWM composes it (Chromium, games), not its old GDI content.
pub(super) const PW_RENDERFULLCONTENT: u32 = 2;
const ICON_TIMEOUT_MS: u32 = 100;

/// A 32-bit top-down DIB selected into its own DC; freed on drop.
pub(super) struct Canvas {
    pub(super) dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    pub(super) width: i32,
    pub(super) height: i32,
}

impl Canvas {
    pub(super) fn new(width: i32, height: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: GDI objects created here are owned by the canvas and freed in Drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let previous = SelectObject(dc, bitmap.into());
            Some(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    /// The pixels as GDI left them: BGRA rows, top first.
    pub(super) fn bgra(&self) -> &[u8] {
        // SAFETY: the DIB holds exactly width × height 32-bit pixels while the canvas lives.
        unsafe { std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize) }
    }

    /// BGRA → RGBA; pictures GDI leaves without alpha come out opaque.
    fn image(&self, keep_alpha: bool) -> Image {
        let size = (self.width * self.height * 4) as usize;
        // SAFETY: the DIB holds exactly width × height 32-bit pixels.
        let bgra = unsafe { std::slice::from_raw_parts(self.bits, size) };
        let has_alpha = keep_alpha && bgra.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0);
        let rgba = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| {
                let alpha = if has_alpha {
                    pixel[3]
                } else if keep_alpha && pixel[..3] == [0, 0, 0] {
                    0
                } else {
                    255
                };
                [pixel[2], pixel[1], pixel[0], alpha]
            })
            .collect();
        Image {
            width: self.width as usize,
            height: self.height as usize,
            rgba,
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: undoes Canvas::new.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// The thumbnail size of a `width` × `height` picture: fits in 320 × 180.
fn thumbnail_size(width: i32, height: i32) -> (i32, i32) {
    let scale = (f64::from(THUMB_WIDTH) / f64::from(width.max(1)))
        .min(f64::from(THUMB_HEIGHT) / f64::from(height.max(1)));
    (
        ((f64::from(width) * scale).round() as i32).max(1),
        ((f64::from(height) * scale).round() as i32).max(1),
    )
}

fn shrink(source: HDC, area: RECT) -> Option<Image> {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    if width <= 0 || height <= 0 {
        return None;
    }
    let (thumb_width, thumb_height) = thumbnail_size(width, height);
    let canvas = Canvas::new(thumb_width, thumb_height)?;
    // SAFETY: both DCs are valid for the call.
    unsafe {
        SetStretchBltMode(canvas.dc, HALFTONE);
        StretchBlt(
            canvas.dc,
            0,
            0,
            thumb_width,
            thumb_height,
            Some(source),
            area.left,
            area.top,
            width,
            height,
            SRCCOPY | CAPTUREBLT,
        )
        .ok()
        .ok()?;
    }
    Some(canvas.image(false))
}

/// A part of the desktop (a monitor), as a thumbnail.
pub fn screen(area: RECT) -> Option<Image> {
    // SAFETY: the screen DC is released before returning.
    unsafe {
        let screen = GetDC(None);
        let image = shrink(screen, area);
        ReleaseDC(None, screen);
        image
    }
}

/// A window's content (even when covered), as a thumbnail.
pub fn window(hwnd: HWND, width: i32, height: i32) -> Option<Image> {
    if width <= 0 || height <= 0 {
        return None;
    }
    // SAFETY: GDI objects made here are freed before returning.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        ReleaseDC(None, screen);
        let previous = SelectObject(dc, bitmap.into());
        let printed = PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
        let image = printed
            .then(|| {
                shrink(
                    dc,
                    RECT {
                        left: 0,
                        top: 0,
                        right: width,
                        bottom: height,
                    },
                )
            })
            .flatten();
        SelectObject(dc, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        image
    }
}

/// The window's icon, small, as its app shows it in the taskbar.
pub fn icon(hwnd: HWND) -> Option<Image> {
    let handle = window_icon(hwnd)?;
    let canvas = Canvas::new(ICON_SIZE, ICON_SIZE)?;
    // SAFETY: the icon belongs to the window and is only drawn.
    unsafe {
        DrawIconEx(
            canvas.dc, 0, 0, handle, ICON_SIZE, ICON_SIZE, 0, None, DI_NORMAL,
        )
        .ok()?;
    }
    Some(canvas.image(true))
}

fn window_icon(hwnd: HWND) -> Option<HICON> {
    for kind in [ICON_SMALL2, ICON_SMALL, ICON_BIG] {
        let mut result = 0usize;
        // SAFETY: a message with a short timeout, so a hung window can't block the list.
        unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                ICON_TIMEOUT_MS,
                Some(&mut result),
            );
        }
        if result != 0 {
            return Some(HICON(result as _));
        }
    }
    [GCLP_HICONSM, GCLP_HICON].into_iter().find_map(|index| {
        // SAFETY: reads the window class's icon handle.
        let handle = unsafe { GetClassLongPtrW(hwnd, index) };
        (handle != 0).then_some(HICON(handle as _))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_fit_in_the_picker_box() {
        assert_eq!(thumbnail_size(1920, 1080), (320, 180));
        assert_eq!(thumbnail_size(1080, 1920), (101, 180));
        assert_eq!(thumbnail_size(3440, 1440), (320, 134));
    }
}
