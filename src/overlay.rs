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

use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, ReleaseCapture, SetCapture,
    VK_ESCAPE, mouse_event,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyCursor, DestroyWindow, GetCursorPos, GetWindowLongPtrW,
    HCURSOR, KillTimer, LoadCursorFromFileW, PostMessageW, RegisterClassExW, SW_SHOWNOACTIVATE,
    SetCursor, SetCursorPos, SetTimer, SetWindowLongPtrW, ShowWindow, WINDOW_LONG_PTR_INDEX,
    WM_CAPTURECHANGED, WM_DESTROY, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY,
    WM_RBUTTONDOWN, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WindowFromPoint,
};
use windows::core::PCWSTR;

pub const WM_PIN_REQ: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;

/// Window position for the 1×1 overlay (Win8+ workaround; 0,0 doesn't
/// receive synthetic clicks on modern Windows).
const OVERLAY_X: i32 = 100;
const OVERLAY_Y: i32 = 100;

/// The overlay never takes focus, so `Esc` has to be polled.
const ESC_POLL_TIMER: usize = 1;
const ESC_POLL_INTERVAL_MS: u32 = 100;
/// How many poll ticks the arming click may be missing before the overlay
/// gives up.  The click is delivered within a frame or two, so reaching this
/// means the click was never delivered (for example because the physical
/// button was still down when it was injected).
const ARM_TIMEOUT_TICKS: u32 = 15;

/// Window extra-byte offset of the "already closing" flag.  `nIndex` is a
/// byte offset, so this sits right after the `OverlayData` pointer.  It is
/// read without touching `OverlayData`, which is freed as soon as the window
/// is destroyed.
const CLOSING_SLOT: i32 = std::mem::size_of::<*mut std::ffi::c_void>() as i32;

unsafe fn is_closing(hwnd: HWND) -> bool {
    unsafe { GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(CLOSING_SLOT)) != 0 }
}

unsafe fn mark_closing(hwnd: HWND) {
    unsafe {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(CLOSING_SLOT), 1);
    }
}

unsafe fn escape_pressed() -> bool {
    unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000 != 0 }
}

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
        // Slot 0: pointer to OverlayData.  Slot 1: closing flag.
        cbWndExtra: (2 * std::mem::size_of::<*mut std::ffi::c_void>()) as i32,
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) != 0 }
}

struct OverlayData {
    callback_wnd: HWND,
    /// false → next click is the synthetic "init" click that calls SetCapture.
    /// true  → next click selects the target window.
    got_init_down: bool,
    /// Poll ticks elapsed without the arming click.
    unarmed_ticks: u32,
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
            // Non-activating: taking the foreground for a 1x1 transparent
            // window loads the whole text-input stack (and every installed
            // IME) into the process, which costs tens of megabytes.
            WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR::from_raw(name.as_ptr()),
            windows::core::w!("DeskPinOverlay"),
            WS_POPUP,
            OVERLAY_X,
            OVERLAY_Y,
            1,
            1,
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
        unarmed_ticks: 0,
        place_cursor,
    });
    let ptr = Box::into_raw(data);
    unsafe {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(0), ptr as isize);
    }

    // Arm the Esc poll before showing anything: the overlay never takes
    // focus, so this timer is its only keyboard way out.  If Windows refuses
    // it, do not put an overlay on screen that cannot be cancelled.
    if unsafe { SetTimer(hwnd, ESC_POLL_TIMER, ESC_POLL_INTERVAL_MS, None) } == 0 {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return None;
    }

    // Show the overlay …
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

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

unsafe extern "system" fn overlay_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        return LRESULT(1);
    }

    let data_ptr = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(0)) as *mut OverlayData;

    if msg == WM_NCDESTROY {
        if !data_ptr.is_null() {
            let data = Box::from_raw(data_ptr);
            // Loaded for this window only; the class cursor is a separate
            // handle that lives as long as the class does.
            if !data.place_cursor.is_invalid() {
                let _ = DestroyCursor(data.place_cursor);
            }
            SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(0), 0);
        }
        return LRESULT(0);
    }

    if data_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    // `WM_CAPTURECHANGED` must not touch `OverlayData`: `DestroyWindow`
    // frees it, and the message is also delivered from inside our own
    // `ReleaseCapture` call while the data is still borrowed.  `WM_TIMER`
    // only reads the arming state, which is still alive at that point.
    if msg == WM_CAPTURECHANGED || msg == WM_TIMER {
        if !is_closing(hwnd) {
            let cancel = if msg == WM_CAPTURECHANGED {
                // Never touch `OverlayData` here: losing the capture can
                // re-enter this procedure, and the data may already be freed.
                true
            } else if escape_pressed() {
                true
            } else {
                let data = &mut *data_ptr;
                if data.got_init_down {
                    false
                } else {
                    data.unarmed_ticks += 1;
                    data.unarmed_ticks > ARM_TIMEOUT_TICKS
                }
            };
            if cancel {
                mark_closing(hwnd);
                let _ = ReleaseCapture();
                let _ = DestroyWindow(hwnd);
            }
        }
        return LRESULT(0);
    }

    let data = &mut *data_ptr;

    match msg {
        WM_LBUTTONDOWN => {
            if !data.got_init_down {
                // First click (synthetic): just capture the mouse.
                data.got_init_down = true;
                let _ = SetCapture(hwnd);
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
            let _ = ClientToScreen(hwnd, &mut screen_pt);

            let hit = WindowFromPoint(screen_pt);

            if !hit.is_invalid() {
                let _ = PostMessageW(
                    data.callback_wnd,
                    WM_PIN_REQ,
                    WPARAM(screen_pt.x as usize),
                    LPARAM(screen_pt.y as isize),
                );
            }

            mark_closing(hwnd);
            let _ = ReleaseCapture();
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }

        WM_RBUTTONDOWN => {
            mark_closing(hwnd);
            let _ = ReleaseCapture();
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }

        WM_DESTROY => {
            let _ = KillTimer(hwnd, ESC_POLL_TIMER);
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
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
    let cursor =
        unsafe { LoadCursorFromFileW(PCWSTR::from_raw(wide.as_ptr())).unwrap_or_default() };
    let _ = std::fs::remove_file(&path);
    cursor
}

fn to_wide(s: &str) -> Vec<u16> {
    std::ffi::OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
