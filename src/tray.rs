//! Tiny native notification-area icon. Uses Shell_NotifyIcon directly so the
//! app stays small and there is no event-loop integration required.

use crate::events::{self, AppEvent};
use crate::platform;
use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::Once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, PostMessageW, PostQuitMessage,
    RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, TranslateMessage,
    WNDCLASSEXW, MF_SEPARATOR, MF_STRING, SM_CXSMICON, SM_CYSMICON, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WM_APP, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_NULL,
    WM_RBUTTONUP,
};

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static TRAY_CLASS_INIT: Once = Once::new();
const TRAY_CALLBACK: u32 = WM_APP + 11;
const TRAY_ICON_ID: u32 = 1;

pub fn start() {
    std::thread::Builder::new()
        .name("lastsnap-tray".into())
        .spawn(|| unsafe {
            if let Err(_e) = run_tray() {
                // The app is still fully usable without a tray icon.
            }
        })
        .ok();
}

pub fn stop() {
    let h = TRAY_HWND.swap(0, Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(
                windows::Win32::Foundation::HWND(h as *mut core::ffi::c_void),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

unsafe fn run_tray() -> windows::core::Result<()> {
    let module = GetModuleHandleW(None)?;
    TRAY_CLASS_INIT.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(tray_wndproc),
            hInstance: windows::Win32::Foundation::HINSTANCE(module.0),
            lpszClassName: w!("LastSnapTrayWindow"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });

    let hwnd = CreateWindowExW(
        Default::default(),
        w!("LastSnapTrayWindow"),
        w!("LastSnap Tray"),
        Default::default(),
        0,
        0,
        0,
        0,
        windows::Win32::Foundation::HWND::default(),
        windows::Win32::UI::WindowsAndMessaging::HMENU::default(),
        windows::Win32::Foundation::HINSTANCE(module.0),
        None,
    )?;
    TRAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    let taskbar_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
    TASKBAR_CREATED.store(taskbar_msg, Ordering::SeqCst);
    add_icon(hwnd);

    let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    Ok(())
}

unsafe fn add_icon(hwnd: HWND) {
    let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 32) as u32;
    let _ = GetSystemMetrics(SM_CYSMICON);
    let rgba = platform::app_icon_rgba(size);
    let icon = platform::create_hicon_from_rgba(&rgba, size).unwrap_or_default();
    TRAY_ICON.store(icon.0 as isize, Ordering::SeqCst);

    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: TRAY_CALLBACK,
        hIcon: icon,
        ..Default::default()
    };
    let tip = "LastSnap  ·  Ctrl+Shift+S to capture";
    for (i, ch) in tip.encode_utf16().take(127).enumerate() {
        nid.szTip[i] = ch;
    }
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    crate::debug_log("tray: add_icon");
}

unsafe fn remove_icon(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    let icon = TRAY_ICON.swap(0, Ordering::SeqCst);
    if icon != 0 {
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(
            windows::Win32::UI::WindowsAndMessaging::HICON(icon as *mut core::ffi::c_void),
        );
    }
}

unsafe fn show_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else { return };
    let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open LastSnap"));
    let _ = AppendMenuW(menu, MF_STRING, 2, w!("Capture region\tCtrl+Shift+S"));
    let _ = AppendMenuW(menu, MF_STRING, 3, w!("Clipboard history\tCtrl+Shift+V"));
    let _ = AppendMenuW(menu, MF_STRING, 4, w!("Settings"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, 5, w!("Quit LastSnap"));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    )
    .0 as u32;
    let _ = DestroyMenu(menu);
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    dispatch(cmd);
}

fn dispatch(cmd: u32) {
    crate::debug_log(&format!("tray: dispatch {}", cmd));
    match cmd {
        1 => events::send(AppEvent::Show),
        2 => events::send(AppEvent::Capture),
        3 => events::send(AppEvent::Clipboard),
        4 => events::send(AppEvent::Settings),
        5 => events::send(AppEvent::Quit),
        _ => {}
    }
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_msg = TASKBAR_CREATED.load(Ordering::SeqCst);
    if taskbar_msg != 0 && msg == taskbar_msg {
        add_icon(hwnd);
        return LRESULT(0);
    }
    match msg {
        TRAY_CALLBACK => {
            let mouse_msg = lparam.0 as u32 & 0xFFFF;
            if mouse_msg == WM_LBUTTONDBLCLK {
                events::send(AppEvent::Show);
            } else if mouse_msg == WM_RBUTTONUP || mouse_msg == WM_CONTEXTMENU {
                show_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            dispatch((wparam.0 & 0xFFFF) as u32);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_icon(hwnd);
            TRAY_HWND.store(0, Ordering::SeqCst);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
