//! Optional low-level keyboard hook that turns Ctrl+V into the LastSnap
//! clipboard palette. It is only installed while the user has enabled the
//! option in Settings, and it never intercepts keys while LastSnap itself is
//! focused (so text fields inside the app keep normal Ctrl+V).

use crate::events::{self, AppEvent};
use crate::platform;
use crossbeam_channel::{bounded, Receiver, Sender};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, PeekMessageW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_REMOVE, WH_KEYBOARD_LL, WM_KEYDOWN,
    WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

static ENABLED: AtomicBool = AtomicBool::new(false);
static KEY_DOWN: AtomicBool = AtomicBool::new(false);
static SWALLOW_UP: AtomicBool = AtomicBool::new(false);
static LAST_FIRE_MS: AtomicU64 = AtomicU64::new(0);

pub struct CtrlVHook {
    tx: Sender<bool>,
    join: Option<JoinHandle<()>>,
}

impl CtrlVHook {
    pub fn start() -> Option<Self> {
        let (tx, rx) = bounded::<bool>(4);
        let join = std::thread::Builder::new()
            .name("lastsnap-ctrlv-hook".into())
            .spawn(move || hook_thread(rx))
            .ok()?;
        Some(Self {
            tx,
            join: Some(join),
        })
    }

    pub fn stop(&mut self) {
        let _ = self.tx.send(false);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for CtrlVHook {
    fn drop(&mut self) {
        self.stop();
    }
}

fn hook_thread(rx: Receiver<bool>) {
    unsafe {
        let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), HINSTANCE::default(), 0)
        {
            Ok(h) => h,
            Err(_) => return,
        };
        ENABLED.store(true, Ordering::SeqCst);
        loop {
            match rx.try_recv() {
                Ok(false) | Err(crossbeam_channel::TryRecvError::Disconnected) => break,
                _ => {}
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(6));
        }
        ENABLED.store(false, Ordering::SeqCst);
        let _ = UnhookWindowsHookEx(hook);
        KEY_DOWN.store(false, Ordering::SeqCst);
        SWALLOW_UP.store(false, Ordering::SeqCst);
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 || !ENABLED.load(Ordering::Relaxed) {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    // Never intercept synthetic keystrokes (ours or automation tools), so the
    // palette's own Ctrl+V paste is delivered to the target app untouched.
    if (kb.flags.0 & LLKHF_INJECTED.0) != 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let vk = kb.vkCode;
    let msg = wparam.0 as u32;

    if vk == VK_V.0 as u32 {
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

        if up {
            KEY_DOWN.store(false, Ordering::SeqCst);
            if SWALLOW_UP.swap(false, Ordering::SeqCst) {
                return LRESULT(1);
            }
            return CallNextHookEx(None, code, wparam, lparam);
        }

        if down {
            let ctrl = key_down(VK_CONTROL.0 as i32);
            let shift = key_down(VK_SHIFT.0 as i32);
            let alt = key_down(VK_MENU.0 as i32);
            let win = key_down(VK_LWIN.0 as i32) || key_down(VK_RWIN.0 as i32);
            let our_window = platform::main_hwnd() == platform::foreground_hwnd();
            if ctrl && !shift && !alt && !win && !our_window {
                let first = !KEY_DOWN.swap(true, Ordering::SeqCst);
                SWALLOW_UP.store(true, Ordering::SeqCst);
                if first {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    let last = LAST_FIRE_MS.load(Ordering::Relaxed);
                    if now.saturating_sub(last) > 180 {
                        LAST_FIRE_MS.store(now, Ordering::Relaxed);
                        events::send(AppEvent::CtrlV);
                    }
                }
                return LRESULT(1);
            }
        }
    }

    CallNextHookEx(None, code, wparam, lparam)
}

fn key_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}
