//! Pin-mode overlay — a 1×1 transparent, topmost window that captures
//! mouse clicks and determines which window to pin.
//!
//! Strategy matches the original C++ DeskPins:
//! 1. Register the window class with a crosshair cursor (`hCursor`).
//! 2. Create a 1×1 window at (100,100) — the Win8+ workaround position.
//! 3. Synthesise a left-button-down at that position so the overlay
//!    receives `WM_LBUTTONDOWN` *before* `SetCapture`.  This triggers
//!    the first-click path which calls `SetCapture` from within a mouse
//!    message handler — the only reliable way on modern Windows.
//! 4. The user's next click (anywhere) is captured, determines the
//!    target window, and posts `WM_PIN_REQ` to the callback.

use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, PostMessageW,
    RegisterClassExW, SetCursorPos, ShowWindow,
    WindowFromPoint, WNDCLASSEXW,
    WM_LBUTTONDOWN, WM_RBUTTONDOWN, WM_NCDESTROY, WM_NCCREATE,
    WM_MOUSEMOVE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
    SW_SHOW, SetCursor, HCURSOR,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    mouse_event, MOUSEEVENTF_LEFTDOWN,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::core::PCWSTR;
use std::os::windows::ffi::OsStrExt;

use crate::win32_raw::{ReleaseCapture, SetCapture, ClientToScreen, SetWindowLongPtrW, GetWindowLongPtrW};

pub const WM_PIN_REQ: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;

/// Window position for the 1×1 overlay (Win8+ workaround; 0,0 doesn't
/// receive synthetic clicks on modern Windows).
const OVERLAY_X: i32 = 100;
const OVERLAY_Y: i32 = 100;

pub fn register_class(instance: windows::Win32::Foundation::HINSTANCE) -> bool {
    let name = to_wide("DeskPinsOverlayWnd");

    // Load the custom placepin cursor from embedded resource data.
    let place_cursor = load_placepin_cursor();

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(overlay_window_proc),
        hInstance: instance,
        hCursor: place_cursor,
        lpszClassName: PCWSTR::from_raw(name.as_ptr()),
        cbWndExtra: std::mem::size_of::<*mut std::ffi::c_void>() as i32,
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) != 0 }
}

struct OverlayData {
    callback_wnd: HWND,
    /// false → next click is the synthetic "init" click that calls SetCapture.
    /// true  → next click selects the target window.
    got_init_down: bool,
    /// Custom placepin cursor for WM_MOUSEMOVE during capture.
    place_cursor: HCURSOR,
}

pub fn enter_pin_mode(
    instance: windows::Win32::Foundation::HINSTANCE,
    callback: HWND,
) -> Option<HWND> {
    let name = to_wide("DeskPinsOverlayWnd");

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW,
            PCWSTR::from_raw(name.as_ptr()),
            windows::core::w!("DeskPinOverlay"),
            WS_POPUP | WS_VISIBLE,
            OVERLAY_X, OVERLAY_Y, 1, 1,
            None,
            None,
            instance,
            None,
        )
    };
    let hwnd = match hwnd {
        Ok(h) if !h.is_invalid() => h,
        _ => return None,
    };

    // Store per-window data (got_init_down defaults to false).
    let place_cursor = load_placepin_cursor();

    let data = Box::new(OverlayData {
        callback_wnd: callback,
        got_init_down: false,
        place_cursor,
    });
    let ptr = Box::into_raw(data);
    unsafe {
        SetWindowLongPtrW(hwnd, 0, ptr as isize);
    }

    // Show the overlay …
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }

    // … then synthesise a left-button-down on it so that its WM_LBUTTONDOWN
    // handler calls SetCapture.  This mirrors the original DeskPins
    // approach: moving the cursor to the overlay, injecting a click, and
    // restoring the cursor position.
    unsafe {
        let mut saved_pos = POINT::default();
        let _ = GetCursorPos(&mut saved_pos);
        let _ = SetCursorPos(OVERLAY_X, OVERLAY_Y);
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        let _ = SetCursorPos(saved_pos.x, saved_pos.y);
    }

    Some(hwnd)
}

pub fn is_active() -> bool {
    let name = to_wide("DeskPinsOverlayWnd");
    unsafe {
        match windows::Win32::UI::WindowsAndMessaging::FindWindowW(
            PCWSTR::from_raw(name.as_ptr()),
            PCWSTR::null(),
        ) {
            Ok(h) => !h.is_invalid(),
            _ => false,
        }
    }
}

unsafe extern "system" fn overlay_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        return LRESULT(1);
    }

    let data_ptr = GetWindowLongPtrW(hwnd, 0) as *mut OverlayData;

    if msg == WM_NCDESTROY {
        if !data_ptr.is_null() {
            let _ = Box::from_raw(data_ptr);
            SetWindowLongPtrW(hwnd, 0, 0);
        }
        return LRESULT(0);
    }

    if data_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let data = &mut *data_ptr;

    match msg {
        WM_LBUTTONDOWN => {
            if !data.got_init_down {
                // First click (synthetic): just capture the mouse.
                data.got_init_down = true;
                SetCapture(hwnd);
                return LRESULT(0);
            }

            // Second click (real): determine the window under the cursor.
            // Use i16 cast for sign-extension — negative coordinates
            // occur when clicking above the overlay (e.g. maximized title bar).
            let pt = POINT {
                x: ((lparam.0 as u32) & 0xFFFF) as i16 as i32,
                y: (((lparam.0 as u32) >> 16) & 0xFFFF) as i16 as i32,
            };
            let mut screen_pt = pt;
            ClientToScreen(hwnd, &mut screen_pt);

            let hit = WindowFromPoint(screen_pt);

            if !hit.is_invalid() {
                PostMessageW(
                    data.callback_wnd,
                    WM_PIN_REQ,
                    WPARAM(screen_pt.x as usize),
                    LPARAM(screen_pt.y as isize),
                );
            }

            ReleaseCapture();
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }

        WM_RBUTTONDOWN => {
            ReleaseCapture();
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            // During capture, WM_SETCURSOR is NOT sent — we must set the
            // cursor manually on every mouse-move.
            if !data.place_cursor.is_invalid() {
                SetCursor(data.place_cursor);
            }
            LRESULT(0)
        }

        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- Embedded placepin cursor ---
static PLACEPIN_CUR: &[u8] = include_bytes!("../resources/placepin.cur");

/// Load the placepin cursor from embedded .cur data via temp file.
fn load_placepin_cursor() -> HCURSOR {
    load_cursor_from_bytes(PLACEPIN_CUR)
}

/// Write cursor bytes to a temp file and load via LoadCursorFromFileW.
fn load_cursor_from_bytes(data: &[u8]) -> HCURSOR {
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    // Create a temp file in the system temp directory.
    let mut path = std::env::temp_dir();
    path.push(format!("deskpins_cursor_{}.cur", std::process::id()));
    if let Ok(mut f) = std::fs::File::create(&path) {
        let _ = f.write_all(data);
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let cursor = unsafe {
        crate::win32_raw::LoadCursorFromFileW(
            windows::core::PCWSTR::from_raw(wide.as_ptr()),
        )
    };
    let _ = std::fs::remove_file(&path);
    if cursor.is_invalid() {
        HCURSOR::default()
    } else {
        cursor
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    std::ffi::OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
