//! What can be shown: every monitor, then the windows people would pick (visible,
//! titled, not this app's), in the order they sit on screen, like Chromium's picker.

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use super::capture::Target;
use super::snapshot::{self, Image};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Screen,
    Window,
}

#[derive(Clone)]
pub struct Source {
    pub target: Target,
    pub kind: SourceKind,
    pub name: String,
    pub thumbnail: Option<Image>,
    pub icon: Option<Image>,
}

/// Screens and windows with their pictures; slow-ish (a few hundred ms), so off the UI thread.
pub fn list() -> Vec<Source> {
    let mut sources = screens();
    sources.extend(windows());
    sources
}

/// Chromium's names: "Tela inteira" alone, "Tela 1", "Tela 2"… with several.
pub fn screen_name(index: usize, count: usize) -> String {
    if count == 1 {
        "Tela inteira".into()
    } else {
        format!("Tela {}", index + 1)
    }
}

fn screens() -> Vec<Source> {
    let mut monitors: Vec<(HMONITOR, RECT)> = Vec::new();
    // SAFETY: the callback only pushes into the vector passed through `lparam`, which
    // outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&mut monitors as *mut _ as isize),
        );
    }
    let count = monitors.len();
    monitors
        .into_iter()
        .enumerate()
        .map(|(index, (monitor, area))| Source {
            target: Target::Monitor(monitor.0 as isize),
            kind: SourceKind::Screen,
            name: screen_name(index, count),
            thumbnail: snapshot::screen(area),
            icon: None,
        })
        .collect()
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    area: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the vector `screens` passed in; `area` is valid for this call.
    unsafe {
        let monitors = &mut *(data.0 as *mut Vec<(HMONITOR, RECT)>);
        monitors.push((monitor, *area));
    }
    true.into()
}

fn windows() -> Vec<Source> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: as for the monitors.
    unsafe {
        let _ = EnumWindows(
            Some(collect_window),
            LPARAM(&mut handles as *mut _ as isize),
        );
    }
    handles.into_iter().filter_map(window_source).collect()
}

unsafe extern "system" fn collect_window(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the vector `windows` passed in.
    unsafe {
        let handles = &mut *(data.0 as *mut Vec<HWND>);
        handles.push(hwnd);
    }
    true.into()
}

fn is_pickable(hwnd: HWND) -> bool {
    // SAFETY: read-only queries on a window handle; a stale one just answers no.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return false;
        }
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        let cloak = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        if cloak.is_ok() && cloaked != 0 {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid != std::process::id()
    }
}

fn title(hwnd: HWND) -> Option<String> {
    // SAFETY: the buffer is sized from the length the window reports.
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        if length <= 0 {
            return None;
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut buffer);
        let text = String::from_utf16_lossy(&buffer[..copied.max(0) as usize]);
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

fn window_size(hwnd: HWND) -> (i32, i32) {
    let mut bounds = RECT::default();
    // SAFETY: fills a plain struct.
    let read = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut bounds as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if read.is_err() {
        return (0, 0);
    }
    (bounds.right - bounds.left, bounds.bottom - bounds.top)
}

fn window_source(hwnd: HWND) -> Option<Source> {
    if !is_pickable(hwnd) {
        return None;
    }
    let name = title(hwnd)?;
    let (width, height) = window_size(hwnd);
    if width < 2 || height < 2 {
        return None;
    }
    Some(Source {
        target: Target::Window(hwnd.0 as isize),
        kind: SourceKind::Window,
        name,
        thumbnail: snapshot::window(hwnd, width, height),
        icon: snapshot::icon(hwnd),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_are_named_like_chromium_names_them() {
        assert_eq!(screen_name(0, 1), "Tela inteira");
        assert_eq!(screen_name(1, 2), "Tela 2");
    }

    #[test]
    #[ignore = "needs a desktop"]
    fn lists_this_pcs_screens_and_windows() {
        let sources = list();
        assert!(
            sources
                .iter()
                .any(|source| source.kind == SourceKind::Screen)
        );
        assert!(sources.iter().all(|source| !source.name.is_empty()));
        for source in &sources {
            println!(
                "{:?} {} thumb={} icon={}",
                source.kind,
                source.name,
                source.thumbnail.is_some(),
                source.icon.is_some()
            );
        }
    }
}
