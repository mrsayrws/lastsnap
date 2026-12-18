//! Windows-native pieces: GDI capture, the native region-selection overlay,
//! clipboard paste simulation, startup registration and small shell helpers.

use anyhow::{anyhow, Result};
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::sync::Once;
use std::time::Duration;
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, BOOL, COLORREF, HANDLE, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE,
    WPARAM, ERROR_ALREADY_EXISTS,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, HDC,
    CreateFontW, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, GetDC, GetDIBits,
    GetStockObject, GetTextExtentPoint32W, InvalidateRect, ReleaseDC, RoundRect, SelectObject,
    SetBkMode, SetStretchBltMode, SetTextColor, StretchBlt, TextOutW, BI_RGB, BITMAPINFO,
    BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS, HALFTONE, NULL_BRUSH, PAINTSTRUCT, PS_SOLID,
    SRCCOPY, TRANSPARENT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SendInput, SetCapture, SetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN, VK_V,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowW,
    GetClassNameW, GetForegroundWindow, GetMessageW, GetSystemMetrics, GetWindowRect,
    GetWindowThreadProcessId, HMENU, IsIconic, IsWindowVisible, LoadCursorW, PostQuitMessage,
    RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage,
    SetCursor, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_CROSS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE, SW_SHOW, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_RBUTTONUP,
    WM_SETCURSOR, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static OVERLAY_INIT: Once = Once::new();
static PASTE_INPUT: std::sync::Mutex<()> = std::sync::Mutex::new(());

thread_local! {
    static OVERLAY: RefCell<Option<OverlayState>> = const { RefCell::new(None) };
}

pub fn init_dpi() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn set_main_hwnd(hwnd: isize) {
    MAIN_HWND.store(hwnd, Ordering::SeqCst);
}

unsafe extern "system" fn find_own_main_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != GetCurrentProcessId() {
        return BOOL(1);
    }
    let mut buf = [0u16; 64];
    let n = GetClassNameW(hwnd, &mut buf);
    if n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == "Window Class" {
        *(lparam.0 as *mut isize) = hwnd.0 as isize;
        return BOOL(0);
    }
    BOOL(1)
}

pub fn main_hwnd() -> isize {
    let h = MAIN_HWND.load(Ordering::SeqCst);
    if h != 0 {
        return h;
    }
    unsafe {
        // eframe/winit registers the main window under the class
        // "Window Class". Match it in this process only, so another
        // LastSnap window (for example Setup, open at the same time) is
        // never mistaken for the main app window.
        let mut found: isize = 0;
        let _ = EnumWindows(
            Some(find_own_main_window),
            LPARAM(&mut found as *mut isize as isize),
        );
        if found != 0 {
            MAIN_HWND.store(found, Ordering::SeqCst);
            return found;
        }
        FindWindowW(PCWSTR::null(), w!("LastSnap"))
            .map(|h| {
                let raw = h.0 as isize;
                if raw != 0 {
                    MAIN_HWND.store(raw, Ordering::SeqCst);
                }
                raw
            })
            .unwrap_or(0)
    }
}

pub fn main_hwnd_raw() -> HWND {
    HWND(main_hwnd() as *mut c_void)
}

/// When the main window is "hidden" it is actually parked far off-screen but
/// kept WS_VISIBLE. A truly hidden window never receives WM_PAINT, which
/// freezes eframe's repaint loop and therefore all event handling. Parking
/// keeps the UI loop alive while staying out of screenshots and sight.
static PARKED: AtomicBool = AtomicBool::new(false);
static PARK_X: AtomicI32 = AtomicI32::new(0);
static PARK_Y: AtomicI32 = AtomicI32::new(0);

pub fn hide_main_window() {
    let hwnd = main_hwnd_raw();
    crate::debug_log("platform: hide_main_window");
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        if !PARKED.load(Ordering::SeqCst) {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() {
                PARK_X.store(r.left, Ordering::SeqCst);
                PARK_Y.store(r.top, Ordering::SeqCst);
            }
            PARKED.store(true, Ordering::SeqCst);
        }
        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            -32000,
            -32000,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn show_main_window() {
    let hwnd = main_hwnd_raw();
    crate::debug_log("platform: show_main_window");
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        if PARKED.swap(false, Ordering::SeqCst) {
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                PARK_X.load(Ordering::SeqCst),
                PARK_Y.load(Ordering::SeqCst),
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let cmd = if IsIconic(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, cmd);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
    }
}

pub fn hide_console_window() {
    // Release builds use the windows subsystem, this is just a safety net for
    // debug builds launched from shortcuts.
}

#[derive(Clone)]
pub struct Capture {
    pub width: u32,
    pub height: u32,
    pub origin_x: i32,
    pub origin_y: i32,
    pub rgba: Vec<u8>,
}

impl Capture {
    pub fn to_rgba_image(&self) -> image::RgbaImage {
        image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
            .expect("capture buffer is always valid")
    }
}

pub fn capture_virtual_screen() -> Result<Capture> {
    unsafe {
        let x = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYVIRTUALSCREEN);
        if w <= 0 || h <= 0 {
            return Err(anyhow!("Could not measure the virtual screen."));
        }
        let screen = GetDC(HWND::default());
        if screen.0.is_null() {
            return Err(anyhow!("Could not get the screen device context."));
        }
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        if mem.0.is_null() || bmp.0.is_null() {
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem);
            ReleaseDC(HWND::default(), screen);
            return Err(anyhow!("Could not allocate the capture bitmap."));
        }
        let old = SelectObject(mem, bmp);
        let blt = BitBlt(
            mem,
            0,
            0,
            w,
            h,
            screen,
            x,
            y,
            windows::Win32::Graphics::Gdi::ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0),
        );
        let _ = SelectObject(mem, old);
        if blt.is_err() {
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem);
            ReleaseDC(HWND::default(), screen);
            return Err(anyhow!("BitBlt failed while capturing the screen."));
        }

        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;

        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = GetDIBits(
            screen,
            bmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
        if lines == 0 {
            return Err(anyhow!("GetDIBits failed while reading the capture."));
        }
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        Ok(Capture {
            width: w as u32,
            height: h as u32,
            origin_x: x,
            origin_y: y,
            rgba: buf,
        })
    }
}

pub fn crop_capture(cap: &Capture, x: i32, y: i32, w: i32, h: i32) -> Option<Capture> {
    let x = x.max(0);
    let y = y.max(0);
    let w = w.min(cap.width as i32 - x);
    let h = h.min(cap.height as i32 - y);
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    let src_stride = cap.width as usize * 4;
    let dst_stride = w as usize * 4;
    for row in 0..h as usize {
        let src_off = (y as usize + row) * src_stride + x as usize * 4;
        let dst_off = row * dst_stride;
        rgba[dst_off..dst_off + dst_stride]
            .copy_from_slice(&cap.rgba[src_off..src_off + dst_stride]);
    }
    Some(Capture {
        width: w as u32,
        height: h as u32,
        origin_x: cap.origin_x + x,
        origin_y: cap.origin_y + y,
        rgba,
    })
}

/// Native, frozen-screen selection overlay.
///
/// The capture is shown dimmed; the selected region is revealed at full
/// brightness with a 2px white border, handle squares, a live size badge and
/// a magnifier. Returns `None` when the user pressed Esc or right-clicked.
pub fn select_region(cap: &Capture) -> Result<Option<Capture>> {
    unsafe {
        ensure_overlay_class()?;
        let w = cap.width as i32;
        let h = cap.height as i32;

        let (orig_dc, orig_bmp, orig_old) = create_capture_dib(cap, false)?;
        let (dim_dc, dim_bmp, dim_old) = create_capture_dib(cap, true)?;

        let font = CreateFontW(
            -15,
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Segoe UI"),
        );
        let small_font = CreateFontW(
            -12,
            0,
            0,
            0,
            500,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Segoe UI"),
        );

        let state = OverlayState {
            capture: cap.clone(),
            w,
            h,
            orig_dc,
            dim_dc,
            orig_bmp,
            dim_bmp,
            orig_old,
            dim_old,
            font,
            small_font,
            start: None,
            cursor: (w / 2, h / 2),
            dragging: false,
            result: None,
        };
        OVERLAY.with(|cell| *cell.borrow_mut() = Some(state));

        let module = GetModuleHandleW(None)?;
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("LastSnapOverlay"),
            w!("LastSnap Capture"),
            WS_POPUP,
            cap.origin_x,
            cap.origin_y,
            w,
            h,
            HWND::default(),
            HMENU::default(),
            HINSTANCE(module.0),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        crate::debug_log("overlay: shown");

        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        crate::debug_log("overlay: loop done");
        let _ = DestroyWindow(hwnd);
        crate::debug_log("overlay: destroyed");

        let result = OVERLAY
            .with(|cell| cell.borrow_mut().take())
            .and_then(|state| state.result.clone());
        Ok(result)
    }
}

unsafe fn ensure_overlay_class() -> Result<()> {
    let mut result = Ok(());
    OVERLAY_INIT.call_once(|| {
        let module = match GetModuleHandleW(None) {
            Ok(m) => m,
            Err(e) => {
                result = Err(anyhow!(e.to_string()));
                return;
            }
        };
        let cursor = LoadCursorW(None, IDC_CROSS).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(overlay_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: HINSTANCE(module.0),
            hIcon: Default::default(),
            hCursor: cursor,
            hbrBackground: Default::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: w!("LastSnapOverlay"),
            hIconSm: Default::default(),
        };
        let atom = RegisterClassExW(&wc);
        if atom == 0 {
            let err = GetLastError();
            // ERROR_CLASS_ALREADY_EXISTS = 1410
            if err.0 != 1410 {
                result = Err(anyhow!("RegisterClassExW failed: {}", err.0));
            }
        }
    });
    result
}

struct OverlayState {
    capture: Capture,
    w: i32,
    h: i32,
    orig_dc: HDC,
    dim_dc: HDC,
    orig_bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    dim_bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    orig_old: windows::Win32::Graphics::Gdi::HGDIOBJ,
    dim_old: windows::Win32::Graphics::Gdi::HGDIOBJ,
    font: windows::Win32::Graphics::Gdi::HFONT,
    small_font: windows::Win32::Graphics::Gdi::HFONT,
    start: Option<(i32, i32)>,
    cursor: (i32, i32),
    dragging: bool,
    result: Option<Capture>,
}

impl Drop for OverlayState {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.orig_dc, self.orig_old);
            let _ = SelectObject(self.dim_dc, self.dim_old);
            let _ = DeleteObject(self.orig_bmp);
            let _ = DeleteObject(self.dim_bmp);
            let _ = DeleteDC(self.orig_dc);
            let _ = DeleteDC(self.dim_dc);
            let _ = DeleteObject(self.font);
            let _ = DeleteObject(self.small_font);
            let _ = &self.capture;
        }
    }
}

unsafe fn create_capture_dib(
    cap: &Capture,
    dim: bool,
) -> Result<(
    HDC,
    windows::Win32::Graphics::Gdi::HBITMAP,
    windows::Win32::Graphics::Gdi::HGDIOBJ,
)> {
    let screen = GetDC(HWND::default());
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = cap.width as i32;
    bi.bmiHeader.biHeight = -(cap.height as i32);
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits: *mut c_void = null_mut();
    let bmp = CreateDIBSection(
        screen,
        &bi,
        DIB_RGB_COLORS,
        &mut bits,
        HANDLE(null_mut()),
        0,
    )?;
    if bits.is_null() {
        let _ = DeleteObject(bmp);
        ReleaseDC(HWND::default(), screen);
        return Err(anyhow!("Could not allocate a DIB section."));
    }
    let count = cap.rgba.len() / 4;
    let dst = std::slice::from_raw_parts_mut(bits as *mut u8, count * 4);
    if dim {
        for i in 0..count {
            let s = i * 4;
            dst[s] = (cap.rgba[s + 2] as u32 * 108 / 255) as u8;
            dst[s + 1] = (cap.rgba[s + 1] as u32 * 108 / 255) as u8;
            dst[s + 2] = (cap.rgba[s] as u32 * 108 / 255) as u8;
            dst[s + 3] = 255;
        }
    } else {
        for i in 0..count {
            let s = i * 4;
            dst[s] = cap.rgba[s + 2];
            dst[s + 1] = cap.rgba[s + 1];
            dst[s + 2] = cap.rgba[s];
            dst[s + 3] = 255;
        }
    }
    let dc = CreateCompatibleDC(screen);
    let old = SelectObject(dc, bmp);
    ReleaseDC(HWND::default(), screen);
    Ok((dc, bmp, old))
}

unsafe fn selection_rect(st: &OverlayState) -> Option<(i32, i32, i32, i32)> {
    let (sx, sy) = st.start?;
    let (cx, cy) = st.cursor;
    let x = sx.min(cx).clamp(0, st.w);
    let y = sy.min(cy).clamp(0, st.h);
    let x2 = sx.max(cx).clamp(0, st.w);
    let y2 = sy.max(cy).clamp(0, st.h);
    let w = x2 - x;
    let h = y2 - y;
    if w > 0 && h > 0 {
        Some((x, y, w, h))
    } else {
        None
    }
}

impl OverlayState {
    unsafe fn paint(&self, hdc: HDC) {
        let _ = BitBlt(hdc, 0, 0, self.w, self.h, self.dim_dc, 0, 0, SRCCOPY);

        let sel = selection_rect(self);
        if let Some((x, y, sw, sh)) = sel {
            let _ = BitBlt(hdc, x, y, sw, sh, self.orig_dc, x, y, SRCCOPY);
            let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00FF_FFFF));
            let old_pen = SelectObject(hdc, pen);
            let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
            let _ = windows::Win32::Graphics::Gdi::Rectangle(hdc, x, y, x + sw + 1, y + sh + 1);
            let _ = SelectObject(hdc, old_brush);
            let _ = SelectObject(hdc, old_pen);
            let _ = DeleteObject(pen);

            let brush = CreateSolidBrush(COLORREF(0x00FF_FFFF));
            let old_b = SelectObject(hdc, brush);
            for (hx, hy) in [
                (x, y),
                (x + sw, y),
                (x, y + sh),
                (x + sw, y + sh),
            ] {
                let mut r = RECT {
                    left: hx - 4,
                    top: hy - 4,
                    right: hx + 4,
                    bottom: hy + 4,
                };
                let _ = windows::Win32::Graphics::Gdi::FillRect(hdc, &r, brush);
                r.left += 1;
                let _ = &r;
            }
            let _ = SelectObject(hdc, old_b);
            let _ = DeleteObject(brush);

            let label = format!("{}  ×  {}  px", sw, sh);
            let bw = badge_width(hdc, &label, self.font) + 28;
            let bx = (x + sw / 2 - bw / 2).clamp(8, (self.w - bw - 8).max(8));
            let by = if y > 44 { y - 40 } else { (y + sh + 12).min(self.h - 40) };
            draw_badge(hdc, bx, by, &label, self.font);
        }

        // Top hint.
        let hint = "Drag to capture   ·   Enter to confirm   ·   Esc to cancel";
        let hw = badge_width(hdc, hint, self.font) + 36;
        let hx = (self.w - hw) / 2;
        draw_badge(hdc, hx, 22, hint, self.font);

        // Magnifier.
        let zoom = 128;
        let src = 38;
        let (cx, cy) = self.cursor;
        let mx = if cx > self.w / 2 {
            cx - zoom - 26
        } else {
            cx + 26
        }
        .clamp(10, (self.w - zoom - 10).max(10));
        let my = if cy > self.h / 2 {
            cy - zoom - 44
        } else {
            cy + 26
        }
        .clamp(10, (self.h - zoom - 10).max(10));
        let mut sx = cx - src / 2;
        let mut sy = cy - src / 2;
        sx = sx.clamp(0, (self.w - src).max(0));
        sy = sy.clamp(0, (self.h - src).max(0));
        let _ = SetStretchBltMode(hdc, HALFTONE);
        let _ = StretchBlt(
            hdc, mx, my, zoom, zoom, self.orig_dc, sx, sy, src, src, SRCCOPY,
        );
        let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00FF_FFFF));
        let old_pen = SelectObject(hdc, pen);
        let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        let _ = windows::Win32::Graphics::Gdi::Rectangle(hdc, mx, my, mx + zoom + 1, my + zoom + 1);
        let cross = CreatePen(PS_SOLID, 1, COLORREF(0x00FF_FFFF));
        let old_cross = SelectObject(hdc, cross);
        let ccx = mx + zoom / 2;
        let ccy = my + zoom / 2;
        let _ = windows::Win32::Graphics::Gdi::MoveToEx(hdc, ccx - 12, ccy, None);
        let _ = windows::Win32::Graphics::Gdi::LineTo(hdc, ccx + 12, ccy);
        let _ = windows::Win32::Graphics::Gdi::MoveToEx(hdc, ccx, ccy - 12, None);
        let _ = windows::Win32::Graphics::Gdi::LineTo(hdc, ccx, ccy + 12);
        let _ = SelectObject(hdc, old_cross);
        let _ = DeleteObject(cross);
        let _ = SelectObject(hdc, old_brush);
        let _ = SelectObject(hdc, old_pen);
        let _ = DeleteObject(pen);

        let coord = format!("{}, {}   ·   {} × {}", cx, cy, self.capture.width, self.capture.height);
        let cw = badge_width(hdc, &coord, self.small_font) + 22;
        draw_badge_small(hdc, mx, (my + zoom + 8).min(self.h - 34), &coord, self.small_font, cw);
    }
}

unsafe fn badge_width(hdc: HDC, text: &str, font: windows::Win32::Graphics::Gdi::HFONT) -> i32 {
    let wide = to_wide(text);
    let old = SelectObject(hdc, font);
    let mut size = SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &wide, &mut size);
    let _ = SelectObject(hdc, old);
    size.cx
}

unsafe fn draw_badge(hdc: HDC, x: i32, y: i32, text: &str, font: windows::Win32::Graphics::Gdi::HFONT) {
    let wide = to_wide(text);
    let old_font = SelectObject(hdc, font);
    let mut size = SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &wide, &mut size);
    let h = 30;
    let w = size.cx + 28;
    let bg = CreateSolidBrush(COLORREF(0x0016_1618));
    let pen = CreatePen(PS_SOLID, 1, COLORREF(0x0040_4044));
    let old_b = SelectObject(hdc, bg);
    let old_p = SelectObject(hdc, pen);
    let _ = RoundRect(hdc, x, y, x + w, y + h, 14, 14);
    let _ = SelectObject(hdc, old_p);
    let _ = SelectObject(hdc, old_b);
    let _ = DeleteObject(pen);
    let _ = DeleteObject(bg);
    let _ = SetBkMode(hdc, TRANSPARENT);
    let _ = SetTextColor(hdc, COLORREF(0x00F5_F5F5));
    let _ = TextOutW(hdc, x + 14, y + (h - size.cy) / 2, &wide);
    let _ = SelectObject(hdc, old_font);
}

unsafe fn draw_badge_small(
    hdc: HDC,
    x: i32,
    y: i32,
    text: &str,
    font: windows::Win32::Graphics::Gdi::HFONT,
    width: i32,
) {
    let wide = to_wide(text);
    let old_font = SelectObject(hdc, font);
    let mut size = SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &wide, &mut size);
    let h = 24;
    let bg = CreateSolidBrush(COLORREF(0x0016_1618));
    let pen = CreatePen(PS_SOLID, 1, COLORREF(0x0040_4044));
    let old_b = SelectObject(hdc, bg);
    let old_p = SelectObject(hdc, pen);
    let _ = RoundRect(hdc, x, y, x + width, y + h, 12, 12);
    let _ = SelectObject(hdc, old_p);
    let _ = SelectObject(hdc, old_b);
    let _ = DeleteObject(pen);
    let _ = DeleteObject(bg);
    let _ = SetBkMode(hdc, TRANSPARENT);
    let _ = SetTextColor(hdc, COLORREF(0x00C8_C8CC));
    let _ = TextOutW(hdc, x + (width - size.cx) / 2, y + (h - size.cy) / 2, &wide);
    let _ = SelectObject(hdc, old_font);
}

unsafe extern "system" fn overlay_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => LRESULT(1),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            OVERLAY.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    st.paint(hdc);
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            OVERLAY.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.cursor = (x, y);
                }
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            OVERLAY.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.start = Some((x, y));
                    st.cursor = (x, y);
                    st.dragging = true;
                }
            });
            SetCapture(hwnd);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            let mut finished = false;
            OVERLAY.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.cursor = (x, y);
                    st.dragging = false;
                    if let Some((sx, sy, sw, sh)) = selection_rect(st) {
                        if sw >= 4 && sh >= 4 {
                            st.result = crop_capture(&st.capture, sx, sy, sw, sh);
                            finished = true;
                        } else {
                            st.start = None;
                        }
                    } else {
                        st.start = None;
                    }
                }
            });
            let _ = ReleaseCapture();
            if finished {
                let _ = PostQuitMessage(0);
            } else {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let _ = PostQuitMessage(0);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            if vk == VK_ESCAPE.0 as u32 {
                let _ = PostQuitMessage(0);
            } else if vk == VK_RETURN.0 as u32 {
                let mut finished = false;
                OVERLAY.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if let Some((sx, sy, sw, sh)) = selection_rect(st) {
                            if sw >= 4 && sh >= 4 {
                                st.result = crop_capture(&st.capture, sx, sy, sw, sh);
                                finished = true;
                            }
                        }
                    }
                });
                if finished {
                    let _ = PostQuitMessage(0);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if let Ok(cur) = LoadCursorW(None, IDC_CROSS) {
                SetCursor(cur);
            }
            LRESULT(1)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn mouse_xy(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

/// Draw the LastSnap mark as RGBA at the requested size. A white rounded tile
/// with a black camera; readable on both light and dark taskbars.
pub fn app_icon_rgba(size: u32) -> Vec<u8> {
    let ss = 4u32;
    let n = size * ss;
    let mut img = image::RgbaImage::from_pixel(n, n, image::Rgba([255, 255, 255, 0]));

    let tile_min = 0.04 * n as f32;
    let tile_max = 0.96 * n as f32;
    let tile_r = 0.22 * n as f32;
    let body = (0.215 * n as f32, 0.365 * n as f32, 0.785 * n as f32, 0.725 * n as f32);
    let body_r = 0.085 * n as f32;
    let bump = (0.36 * n as f32, 0.275 * n as f32, 0.64 * n as f32, 0.40 * n as f32);
    let lens_cx = 0.5 * n as f32;
    let lens_cy = 0.55 * n as f32;
    let lens_r = 0.115 * n as f32;
    let inner_r = 0.064 * n as f32;
    let dot_cx = 0.69 * n as f32;
    let dot_cy = 0.425 * n as f32;
    let dot_r = 0.018 * n as f32;

    for y in 0..n {
        for x in 0..n {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let tile = inside_rounded(fx, fy, tile_min, tile_min, tile_max, tile_max, tile_r);
            if !tile {
                continue;
            }
            let mut black = false;
            if inside_rounded(fx, fy, body.0, body.1, body.2, body.3, body_r) {
                black = true;
            }
            if fx >= bump.0 && fx <= bump.2 && fy >= bump.1 && fy <= bump.3 {
                black = true;
            }
            let d = ((fx - lens_cx).powi(2) + (fy - lens_cy).powi(2)).sqrt();
            if d <= lens_r {
                black = false;
            }
            if d <= inner_r {
                black = true;
            }
            if d <= lens_r * 0.30 {
                black = false;
            }
            if ((fx - dot_cx).powi(2) + (fy - dot_cy).powi(2)).sqrt() <= dot_r {
                black = false;
            }
            img.put_pixel(x, y, if black { image::Rgba([10, 10, 12, 255]) } else { image::Rgba([245, 245, 247, 255]) });
        }
    }
    let resized = image::imageops::resize(&img, size, size, image::imageops::FilterType::Lanczos3);
    resized.into_raw()
}

fn inside_rounded(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

/// Create an HICON from straight-alpha RGBA. Used by the tray icon.
pub fn create_hicon_from_rgba(rgba: &[u8], size: u32) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    unsafe {
        let n = size as usize;
        if rgba.len() < n * n * 4 {
            return None;
        }
        let screen = GetDC(HWND::default());
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = size as i32;
        bi.bmiHeader.biHeight = -(size as i32);
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut c_void = null_mut();
        let color = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, HANDLE(null_mut()), 0).ok()?;
        ReleaseDC(HWND::default(), screen);
        if bits.is_null() {
            let _ = DeleteObject(color);
            return None;
        }
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, n * n * 4);
        for i in 0..n * n {
            dst[i * 4] = rgba[i * 4 + 2];
            dst[i * 4 + 1] = rgba[i * 4 + 1];
            dst[i * 4 + 2] = rgba[i * 4];
            dst[i * 4 + 3] = rgba[i * 4 + 3];
        }

        let row_bytes = ((size + 15) / 16 * 2) as usize;
        let mut mask = vec![0u8; row_bytes * n];
        for y in 0..n {
            for x in 0..n {
                if rgba[(y * n + x) * 4 + 3] < 16 {
                    mask[y * row_bytes + x / 8] |= 0x80 >> (x % 8);
                }
            }
        }
        let mask_bmp = windows::Win32::Graphics::Gdi::CreateBitmap(
            size as i32,
            size as i32,
            1,
            1,
            Some(mask.as_ptr() as *const c_void),
        );
        let info = windows::Win32::UI::WindowsAndMessaging::ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color,
        };
        let icon = windows::Win32::UI::WindowsAndMessaging::CreateIconIndirect(&info).ok();
        let _ = DeleteObject(mask_bmp);
        let _ = DeleteObject(color);
        icon
    }
}

// ---------------------------------------------------------------------------
// Clipboard paste simulation
// ---------------------------------------------------------------------------

fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

pub fn send_ctrl_v() {
    let _guard = PASTE_INPUT.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let inputs = [
            key_input(VK_CONTROL, false),
            key_input(VK_V, false),
            key_input(VK_V, true),
            key_input(VK_CONTROL, true),
        ];
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

pub fn foreground_hwnd() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

/// Work area `(x, y, width, height)` in physical pixels of the monitor that
/// currently holds the mouse cursor. Used to place the Ctrl+V palette.
pub fn cursor_monitor_work_area() -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if mon.0.is_null() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            let r = info.rcWork;
            Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
        } else {
            None
        }
    }
}

pub fn focus_window(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let h = HWND(hwnd as *mut c_void);
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        // Windows only lets the foreground process hand focus to another
        // window. Tapping ALT marks us as the last input source, which lifts
        // the foreground lock. This must run while the palette (or main
        // window) still holds the foreground, i.e. before we park ourselves.
        let tap = [key_input(VK_MENU, false), key_input(VK_MENU, true)];
        SendInput(&tap, size_of::<INPUT>() as i32);
        let _ = windows::Win32::UI::WindowsAndMessaging::BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        let _ = SetFocus(h);
        std::thread::sleep(Duration::from_millis(55));
    }
}

/// Hand focus back to `target_hwnd` while we still own it, park LastSnap and
/// then send Ctrl+V from a worker thread. Returns without waiting so the UI
/// stays responsive; the actual paste lands ~50 ms later.
pub fn paste_into_window(target_hwnd: isize) {
    crate::debug_log(&format!("paste_into_window target={:x}", target_hwnd));
    if target_hwnd != 0 && target_hwnd != main_hwnd() {
        focus_window(target_hwnd);
    }
    hide_main_window();
    std::thread::Builder::new()
        .name("lastsnap-paste-key".into())
        .spawn(|| {
            std::thread::sleep(Duration::from_millis(45));
            send_ctrl_v();
        })
        .ok();
}

// ---------------------------------------------------------------------------
// Startup, system integration and shell helpers
// ---------------------------------------------------------------------------

pub fn set_startup(enabled: bool) -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")?;
    if enabled {
        let exe = std::env::current_exe()?;
        let value = format!("\"{}\" --background", exe.display());
        key.set_value("LastSnap", &value)?;
    } else {
        let _ = key.delete_value("LastSnap");
    }
    Ok(())
}

pub fn is_startup_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .and_then(|k| k.get_value::<String, _>("LastSnap"))
        .is_ok()
}

/// Windows 10/11 setting "Use the Print Screen key to open screen snipping".
/// 0 disables the OS Snipping Tool trigger so Print Screen can be ours.
pub fn set_printscreen_for_snipping(enabled: bool) -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey("Control Panel\\Keyboard")?;
    key.set_value("PrintScreenKeyForSnippingTool", &(if enabled { 1u32 } else { 0u32 }))?;
    Ok(())
}

pub fn current_printscreen_for_snipping() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Control Panel\\Keyboard")
        .and_then(|k| k.get_value::<u32, _>("PrintScreenKeyForSnippingTool"))
        .map(|v| v != 0)
        .unwrap_or(true)
}

fn hidden_command(program: &str, args: &[&str]) -> std::process::Output {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap_or_else(|_| std::process::Output {
            status: Default::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
}

/// Remove a per-user Store app (for example Microsoft.ScreenSketch).
/// Reversible at any time from the Microsoft Store.
pub fn remove_appx(package_name: &str) -> bool {
    let script = format!(
        "$p = Get-AppxPackage -Name '{}' -ErrorAction SilentlyContinue; if ($p) {{ $p | Remove-AppxPackage -ErrorAction SilentlyContinue }}",
        package_name.replace('\'', "")
    );
    let out = hidden_command(
        "powershell.exe",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ],
    );
    out.status.success()
}

pub fn appx_installed(package_name: &str) -> bool {
    let script = format!(
        "if (Get-AppxPackage -Name '{}' -ErrorAction SilentlyContinue) {{ 'yes' }} else {{ 'no' }}",
        package_name.replace('\'', "")
    );
    let out = hidden_command(
        "powershell.exe",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ],
    );
    String::from_utf8_lossy(&out.stdout).trim().eq_ignore_ascii_case("yes")
}

pub fn open_uri(uri: &str) -> bool {
    unsafe {
        let file = HSTRING::from(uri);
        let verb = HSTRING::from("open");
        let result = ShellExecuteW(
            HWND::default(),
            &verb,
            &file,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        );
        result.0 as isize > 32
    }
}

pub fn start_menu_dir() -> std::path::PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
}

pub fn create_shortcut(
    lnk_path: &Path,
    target: &Path,
    args: &str,
    description: &str,
) -> Result<()> {
    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let target_w = HSTRING::from(target.to_string_lossy().to_string());
        link.SetPath(&target_w)?;
        link.SetArguments(&HSTRING::from(args))?;
        link.SetDescription(&HSTRING::from(description))?;
        link.SetIconLocation(&target_w, 0)?;
        let persist: IPersistFile = link.cast()?;
        persist.Save(&HSTRING::from(lnk_path.to_string_lossy().to_string()), true)?;
    }
    Ok(())
}

pub fn remove_file_quiet(path: &Path) {
    let _ = std::fs::remove_file(path);
}

// ---------------------------------------------------------------------------
// Single instance + named events
// ---------------------------------------------------------------------------

pub fn acquire_single_instance() -> Option<HANDLE> {
    unsafe {
        match windows::Win32::System::Threading::CreateMutexW(
            None,
            BOOL(1),
            w!("Local\\LastSnapSingleInstance"),
        ) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    None
                } else {
                    Some(handle)
                }
            }
            Err(_) => Some(HANDLE(null_mut())),
        }
    }
}

pub fn create_show_event() -> Option<HANDLE> {
    unsafe {
        windows::Win32::System::Threading::CreateEventW(
            None,
            BOOL(0),
            BOOL(0),
            w!("Local\\LastSnapShowEvent"),
        )
        .ok()
    }
}

pub fn signal_show_event() {
    unsafe {
        if let Ok(handle) = windows::Win32::System::Threading::OpenEventW(
            windows::Win32::System::Threading::EVENT_MODIFY_STATE,
            false,
            w!("Local\\LastSnapShowEvent"),
        ) {
            let _ = windows::Win32::System::Threading::SetEvent(handle);
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
    }
}

pub fn wait_event(handle: HANDLE) -> bool {
    unsafe {
        windows::Win32::System::Threading::WaitForSingleObject(handle, 0)
            == windows::Win32::Foundation::WAIT_OBJECT_0
    }
}

pub fn once_reset(handle: &mut Option<HANDLE>) {
    let _ = handle;
}

/// Blocking wait for the single-instance "show" event.
pub fn wait_event_blocking(handle: HANDLE) -> bool {
    unsafe {
        windows::Win32::System::Threading::WaitForSingleObject(handle, 0xFFFF_FFFF)
            == windows::Win32::Foundation::WAIT_OBJECT_0
    }
}

/// Same as [`wait_event_blocking`], but taking the raw handle address so the
/// value can be moved into a worker thread.
pub fn wait_event_addr(addr: isize) -> bool {
    wait_event_blocking(HANDLE(addr as *mut c_void))
}

pub fn main_window_visible() -> bool {
    let hwnd = main_hwnd_raw();
    if hwnd.0.is_null() || PARKED.load(Ordering::SeqCst) {
        return false;
    }
    unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

pub fn main_window_parked() -> bool {
    PARKED.load(Ordering::SeqCst)
}

static LAST_EXTERNAL_HWND: AtomicIsize = AtomicIsize::new(0);

/// The most recent foreground window that did not belong to LastSnap itself.
pub fn last_external_hwnd() -> isize {
    LAST_EXTERNAL_HWND.load(Ordering::Relaxed)
}

/// Tiny background watcher so the palette knows where to paste back to even
/// when it was opened from inside LastSnap.
pub fn start_foreground_watcher() {
    std::thread::Builder::new()
        .name("lastsnap-fg-watch".into())
        .spawn(|| {
            let mut was_ours = false;
            loop {
                std::thread::sleep(Duration::from_millis(220));
                let fg = foreground_hwnd();
                let ours = fg != 0 && fg == main_hwnd();
                if ours {
                    if !was_ours && main_window_parked() {
                        // The user activated the parked window from the
                        // taskbar or Alt+Tab: bring it back on screen.
                        show_main_window();
                    }
                } else if fg != 0 {
                    LAST_EXTERNAL_HWND.store(fg, Ordering::Relaxed);
                }
                was_ours = ours;
            }
        })
        .ok();
}

#[allow(dead_code)]
fn _unused(_: HGLOBAL) {}
