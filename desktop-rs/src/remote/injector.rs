//! Injects the allowed viewer's input with SendInput, on a thread of its own, mapped
//! onto the shared monitor or window. Every event passes the Gate first.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Instant;

use std::time::Duration;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos,
    GA_ROOT, GetAncestor, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, IsIconic,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WHEEL_DELTA,
    WindowFromPoint,
};

use super::area::{ScreenRect, to_screen};
use super::event::{MouseButton, RemoteInputEvent};
use super::gate::{Action, Gate};
use super::keys::is_extended;

/// What is being shared, as capture::Target names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Monitor(isize),
    Window(isize),
}

enum Command {
    Activate(String),
    Deactivate,
    Blocked(Option<ScreenRect>),
    Input(String, RemoteInputEvent),
}

/// Dropping it lets go of everything held and stops the thread.
pub struct Injector {
    commands: Sender<Command>,
}

impl Injector {
    pub fn start(area: Area) -> Self {
        let (commands, receiver) = channel();
        thread::Builder::new()
            .name("remote-input".into())
            .spawn(move || run(area, receiver))
            .expect("spawn remote-input thread");
        Self { commands }
    }

    pub fn activate(&self, user_id: &str) {
        let _ = self.commands.send(Command::Activate(user_id.to_owned()));
    }

    pub fn deactivate(&self) {
        let _ = self.commands.send(Command::Deactivate);
    }

    /// Where the control bar is, so the controller can't click it.
    pub fn set_blocked(&self, rect: Option<ScreenRect>) {
        let _ = self.commands.send(Command::Blocked(rect));
    }

    pub fn push(&self, user_id: &str, event: RemoteInputEvent) {
        let _ = self.commands.send(Command::Input(user_id.to_owned(), event));
    }
}

fn run(area: Area, commands: Receiver<Command>) {
    let mut gate = Gate::new(Instant::now());
    while let Ok(command) = commands.recv() {
        match command {
            Command::Activate(user_id) => gate.activate(&user_id),
            Command::Deactivate => inject(&gate.deactivate()),
            Command::Blocked(rect) => gate.set_blocked(rect),
            Command::Input(user_id, event) => {
                if !gate.is_active() {
                    continue;
                }
                let point = landing(area, &event);
                if let Some(actions) = gate.plan(&user_id, &event, point, Instant::now()) {
                    inject(&actions);
                }
            }
        }
    }
    inject(&gate.deactivate());
}

/// Where a pointer event lands, or for a key whether the shared window is in front
/// (Some((0, 0)) as "yes"); None drops a press (releases still go through the Gate).
fn landing(area: Area, event: &RemoteInputEvent) -> Option<(i32, i32)> {
    let (x, y) = match event {
        RemoteInputEvent::Move { x, y } | RemoteInputEvent::Button { x, y, .. } => (*x, *y),
        RemoteInputEvent::Wheel { .. } => return wheel_landing(area),
        _ => return keyboard_allowed(area).then_some((0, 0)),
    };
    let point = to_screen(area_rect(area)?, x, y)?;
    window_allows(area, point).then_some(point)
}

/// The wheel scrolls whatever is under the cursor: only when that spot is in the area.
fn wheel_landing(area: Area) -> Option<(i32, i32)> {
    let mut cursor = POINT::default();
    // SAFETY: GetCursorPos writes one POINT into `cursor`.
    unsafe { GetCursorPos(&mut cursor) }.ok()?;
    let point = (cursor.x, cursor.y);
    (area_rect(area)?.contains(point) && window_allows(area, point)).then_some(point)
}

pub fn area_rect(area: Area) -> Option<ScreenRect> {
    match area {
        Area::Monitor(handle) => {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            // SAFETY: `info` is a properly sized MONITORINFO the call fills in.
            unsafe { GetMonitorInfoW(HMONITOR(handle as _), &mut info) }.as_bool().then(|| rect(info.rcMonitor))
        }
        Area::Window(handle) => {
            let hwnd = HWND(handle as _);
            // SAFETY: plain query on a window handle; a stale handle just fails.
            if unsafe { IsIconic(hwnd) }.as_bool() {
                return None;
            }
            let mut bounds = RECT::default();
            // SAFETY: DWMWA_EXTENDED_FRAME_BOUNDS writes one RECT into `bounds`.
            unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&raw mut bounds).cast(),
                    size_of::<RECT>() as u32,
                )
            }
            .ok()?;
            Some(rect(bounds))
        }
    }
}

fn rect(r: RECT) -> ScreenRect {
    ScreenRect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

fn same_app(window: HWND, target: isize) -> bool {
    if window.0 as isize == target {
        return true;
    }
    let (mut a, mut b) = (0u32, 0u32);
    // SAFETY: both calls only write the owning process id.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut a));
        GetWindowThreadProcessId(HWND(target as _), Some(&mut b));
    }
    a != 0 && a == b
}

/// A window live takes a click only on its window or the same app's menus and popups.
fn window_allows(area: Area, (x, y): (i32, i32)) -> bool {
    let Area::Window(target) = area else { return true };
    // SAFETY: plain window queries.
    let root = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    same_app(root, target)
}

/// A window live takes keys only while its app is the one in front.
fn keyboard_allowed(area: Area) -> bool {
    let Area::Window(target) = area else { return true };
    // SAFETY: plain window query.
    same_app(unsafe { GetForegroundWindow() }, target)
}

fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

/// A screen pixel in SendInput's 0..65535 virtual-desktop coordinates.
fn absolute((x, y): (i32, i32)) -> (i32, i32) {
    // SAFETY: plain metric queries.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
        )
    };
    (((x - left) * 65535) / (width - 1), ((y - top) * 65535) / (height - 1))
}

fn inputs_for(action: &Action) -> Vec<INPUT> {
    match action {
        Action::MoveTo(point) => {
            let (dx, dy) = absolute(*point);
            vec![mouse(dx, dy, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)]
        }
        Action::Button { button, down } => {
            let flags = match (button, down) {
                (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
                (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
                (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
                (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
                (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
                (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
            };
            vec![mouse(0, 0, 0, flags)]
        }
        Action::Wheel { dx, dy } => {
            let notches = |lines: f32| (lines * WHEEL_DELTA as f32) as i32;
            let mut inputs = Vec::new();
            if *dy != 0.0 {
                inputs.push(mouse(0, 0, notches(*dy), MOUSEEVENTF_WHEEL));
            }
            if *dx != 0.0 {
                inputs.push(mouse(0, 0, notches(*dx), MOUSEEVENTF_HWHEEL));
            }
            inputs
        }
        Action::Key { vk, down } => {
            let mut flags = if *down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
            if is_extended(*vk) {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            vec![key(*vk, 0, flags)]
        }
        // Typed one character at a time by `inject`, never in one batch.
        Action::Text(_) => Vec::new(),
    }
}

/// Apps like the new Notepad mix up a burst of characters sent in one SendInput
/// ("0123456789" came out "6666666789"), so text goes a character per call, a pause apart.
const BETWEEN_CHARACTERS: Duration = Duration::from_millis(4);

/// The UTF-16 units of each character, a surrogate pair kept together.
fn text_chunks(text: &str) -> Vec<Vec<u16>> {
    text.chars().map(|c| c.encode_utf16(&mut [0; 2]).to_vec()).collect()
}

fn send(inputs: &[INPUT]) {
    if !inputs.is_empty() {
        // SAFETY: `inputs` is a valid slice of initialized INPUT structures.
        unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    }
}

fn inject(actions: &[Action]) {
    let mut pending: Vec<INPUT> = Vec::new();
    for action in actions {
        let Action::Text(text) = action else {
            pending.extend(inputs_for(action));
            continue;
        };
        send(&std::mem::take(&mut pending));
        for chunk in text_chunks(text) {
            let inputs: Vec<INPUT> = chunk
                .iter()
                .map(|&unit| key(0, unit, KEYEVENTF_UNICODE))
                .chain(chunk.iter().map(|&unit| key(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)))
                .collect();
            send(&inputs);
            std::thread::sleep(BETWEEN_CHARACTERS);
        }
    }
    send(&pending);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_text_one_character_at_a_time() {
        assert_eq!(
            text_chunks("aç😀"),
            vec![vec![0x61], vec![0xE7], vec![0xD83D, 0xDE00]]
        );
    }
}
