//! Ctrl+Alt+Esc ends remote control at once, whatever window has focus: a low-level
//! keyboard hook, installed only while someone is in control. Injected keys are ignored,
//! so the controller can neither fire it nor hold it down.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::thread;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub const VK_ESCAPE: u16 = 0x1B;
const CONTROLS: [u32; 3] = [0x11, 0xA2, 0xA3];
const ALTS: [u32; 3] = [0x12, 0xA4, 0xA5];

pub fn is_panic(vk: u16, ctrl: bool, alt: bool, injected: bool) -> bool {
    vk == VK_ESCAPE && ctrl && alt && !injected
}

type Callback = Box<dyn Fn() + Send>;

/// The hook procedure is a plain function, so what it calls lives here; one hook at a time.
static ON_PANIC: Mutex<Option<Callback>> = Mutex::new(None);
/// Physical (never injected) modifier state, as the hook has seen it.
static CTRL_DOWN: AtomicBool = AtomicBool::new(false);
static ALT_DOWN: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_KEYBOARD_LL, lparam points at a KBDLLHOOKSTRUCT for this call.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let injected = (info.flags.0 & LLKHF_INJECTED.0) != 0;
        let message = wparam.0 as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        if !injected && (down || up) {
            if CONTROLS.contains(&info.vkCode) {
                CTRL_DOWN.store(down, Ordering::Relaxed);
            } else if ALTS.contains(&info.vkCode) {
                ALT_DOWN.store(down, Ordering::Relaxed);
            }
        }
        let ctrl = CTRL_DOWN.load(Ordering::Relaxed);
        let alt = ALT_DOWN.load(Ordering::Relaxed);
        if down && is_panic(info.vkCode as u16, ctrl, alt, injected) {
            if let Some(on_panic) = ON_PANIC.lock().ok().as_deref().and_then(Option::as_ref) {
                on_panic();
            }
        }
    }
    // SAFETY: passes the event on unchanged, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// The installed hook; dropping it removes the hook and stops its thread.
pub struct PanicKey {
    thread_id: u32,
    thread: Option<thread::JoinHandle<()>>,
}

pub fn install(on_panic: impl Fn() + Send + 'static) -> PanicKey {
    if let Ok(mut slot) = ON_PANIC.lock() {
        *slot = Some(Box::new(on_panic));
    }
    CTRL_DOWN.store(false, Ordering::Relaxed);
    ALT_DOWN.store(false, Ordering::Relaxed);
    let (ready, started) = channel();
    let thread = thread::Builder::new()
        .name("remote-panic-key".into())
        .spawn(move || {
            // SAFETY: a low-level hook needs this thread to pump messages, which it does below.
            let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) };
            // SAFETY: plain query.
            let _ = ready.send(unsafe { GetCurrentThreadId() });
            let mut message = MSG::default();
            // SAFETY: standard message loop; ends on WM_QUIT (PanicKey::drop) or an error.
            while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {}
            if let Ok(hook) = hook {
                // SAFETY: removes the hook this thread installed.
                let _ = unsafe { UnhookWindowsHookEx(hook) };
            }
        })
        .ok();
    let thread_id = started.recv().unwrap_or(0);
    PanicKey { thread_id, thread }
}

impl Drop for PanicKey {
    fn drop(&mut self) {
        if self.thread_id != 0 {
            // SAFETY: asks the hook thread's message loop to end.
            let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Ok(mut slot) = ON_PANIC.lock() {
            *slot = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_physical_ctrl_alt_esc_counts() {
        assert!(is_panic(VK_ESCAPE, true, true, false));
        assert!(!is_panic(VK_ESCAPE, true, true, true));
        assert!(!is_panic(VK_ESCAPE, true, false, false));
        assert!(!is_panic(VK_ESCAPE, false, true, false));
        assert!(!is_panic(0x41, true, true, false));
    }
}
