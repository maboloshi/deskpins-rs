//! Pin window — a small shaped popup placed on a target window's title bar.
//!
//! Each pin manages one topmost window. A WM_TIMER-based poll loop
//! keeps the pin positioned correctly and restores the `WS_EX_TOPMOST`
//! style if the target application removes it.
//!
//! The pin image is loaded from the embedded `pin.bmp` (16×16, 4-bit
//! indexed, magenta = transparent).  Palette entries for white / silver /
//! gray are recoloured at load time to match the user's chosen pin colour.
//!
//! **Proxy mode**: when the target window is hidden/minimized/VCL,
//! we find a visible child-owned window to use as the anchor.

use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GetWindowLongW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, KillTimer, PostMessageW, RegisterClassExW,
    SetTimer, SetWindowPos, ShowWindow,
    GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOOWNERZORDER, SWP_NOZORDER,
    SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WNDCLASSEXW, WINDOW_LONG_PTR_INDEX,
    WM_CREATE, WM_DESTROY, WM_LBUTTONDOWN,
    WM_NCDESTROY, WM_NCCREATE, WM_PAINT, WM_TIMER,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, StretchBlt, CombineRgn, CreateCompatibleDC,
    CreateDIBitmap, CreateRectRgn, DeleteDC, DeleteObject, EndPaint,
    GetDC, HRGN, ReleaseDC, SelectObject,
    SRCCOPY, RGN_COPY, RGN_OR, DIB_RGB_COLORS, CBM_INIT,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::core::PCWSTR;

use std::os::windows::ffi::OsStrExt;

use crate::theme;
use crate::win32_raw::{SetWindowRgn, GWL_STYLE, SetWindowLongPtrW, GetWindowLongPtrW};

// --- App messages (must match app.rs) ---
pub const WM_PIN_STATUS: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
pub const WM_PIN_ASSIGN_WND: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;
pub const WM_PIN_RESET_TIMER: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 5;
pub const WM_PIN_GET_PINNED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 6;

// --- Embedded pin bitmap (16×16, 4-bit indexed, magenta = transparent) ---

static BMP_DATA: &[u8] = include_bytes!("../resources/pin.bmp");

/// Display scale factor — pin is rendered at 2× the bitmap's native size.
const PIN_SCALE: i32 = 2;

/// Pre-loaded pin graphics — created once in `register_class`.
struct PinGfx {
    /// Original (non-recoloured) bitmap, for reference palette lookups.
    base_hbmp: windows::Win32::Graphics::Gdi::HBITMAP,
    /// Original BMP dimensions (before scaling).
    src_width: i32,
    src_height: i32,
    /// Display dimensions (src × PIN_SCALE).
    width: i32,
    height: i32,
    /// Window region: all non-magenta pixels.
    region: windows::Win32::Graphics::Gdi::HRGN,
    /// Palette indices for the three recolourable colours.
    idx_white: u8,
    idx_silver: u8,
    idx_gray: u8,
    /// Offset in BMP_DATA where pixel bits start.
    pixel_offset: usize,
    /// Bytes per row (padded to 4-byte boundary).
    row_bytes: usize,
}

static mut PIN_GFX: Option<PinGfx> = None;

/// Lighten a colour (50 % blend with white) — matches original `Util::Clr::light`.
fn lighten(c: u32) -> u32 {
    let r = (c & 0xFF) as u32;
    let g = ((c >> 8) & 0xFF) as u32;
    let b = ((c >> 16) & 0xFF) as u32;
    let lr = r + (255 - r) / 2;
    let lg = g + (255 - g) / 2;
    let lb = b + (255 - b) / 2;
    lr | (lg << 8) | (lb << 16)
}

/// Darken a colour (50 %) — matches original `Util::Clr::dark`.
fn darken(c: u32) -> u32 {
    let r = (c & 0xFF) / 2;
    let g = ((c >> 8) & 0xFF) / 2;
    let b = ((c >> 16) & 0xFF) / 2;
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// One-time initialisation: parse the embedded BMP, find palette entries,
/// create a DDB and a window region.  Called from `register_class`.
unsafe fn init_pin_gfx() {
    if PIN_GFX.is_some() { return; }

    let data = BMP_DATA;
    if data.len() < 54 { return; }
    if &data[0..2] != b"BM" { return; }

    let pixel_offset = u32::from_le_bytes([data[10], data[11], data[12], data[13]]) as usize;
    let width        = i32::from_le_bytes([data[18], data[19], data[20], data[21]]);
    let height       = i32::from_le_bytes([data[22], data[23], data[24], data[25]]);
    let bit_count    = u16::from_le_bytes([data[28], data[29]]);

    if bit_count != 4 { return; }          // only indexed 4-bit supported
    if width <= 0 || height <= 0 { return; }

    let palette_entries = 16usize;
    let palette_offset = 54;               // after BITMAPFILEHEADER + BITMAPINFOHEADER
    let row_bytes = (((width as usize) * 4 + 31) / 32) * 4; // 4-bit rows, padded

    // --- Locate the three recolourable palette entries ---
    let mut idx_white: Option<u8>  = None;
    let mut idx_silver: Option<u8> = None;
    let mut idx_gray: Option<u8>   = None;

    for i in 0..palette_entries {
        let off = palette_offset + i * 4;
        let b = data[off];
        let g = data[off + 1];
        let r = data[off + 2];
        match (r, g, b) {
            (255, 255, 255) => idx_white  = Some(i as u8),
            (192, 192, 192) => idx_silver = Some(i as u8),
            (128, 128, 128) => idx_gray   = Some(i as u8),
            _ => {}
        }
    }

    let (idx_white, idx_silver, idx_gray) = match (idx_white, idx_silver, idx_gray) {
        (Some(w), Some(s), Some(g)) => (w, s, g),
        _ => return, // bitmap doesn't match expected palette
    };

    // Build a base DDB (un-recoloured) for reference.
    let dc = GetDC(None);
    let dib_ptr = data[14..].as_ptr();
    let base_hbmp = CreateDIBitmap(
        dc,
        Some(dib_ptr as *const _),
        CBM_INIT as u32,
        Some(data[pixel_offset..].as_ptr() as *const _),
        Some(dib_ptr as *const _),
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, dc);
    if base_hbmp.is_invalid() { return; }

    // --- Create window region by scanning for non-magenta pixels ---
    // Magenta palette index check: B=0xFF, G=0x00, R=0xFF
    let mut magenta_idx: Option<u8> = None;
    for i in 0..palette_entries {
        let off = palette_offset + i * 4;
        if data[off] == 0xFF && data[off + 1] == 0x00 && data[off + 2] == 0xFF {
            magenta_idx = Some(i as u8);
            break;
        }
    }

    let region = CreateRectRgn(0, 0, 0, 0);
    if let Some(magenta) = magenta_idx {
        for y in 0..height {
            let row_off = pixel_offset + (y as usize) * row_bytes;
            let mut x = 0i32;
            while x < width {
                // Skip magenta runs
                while x < width {
                    let byte = data[row_off + (x as usize) / 2];
                    let idx = if x % 2 == 0 { byte >> 4 } else { byte & 0x0F };
                    if idx != magenta { break; }
                    x += 1;
                }
                if x >= width { break; }
                let seg_start = x;
                while x < width {
                    let byte = data[row_off + (x as usize) / 2];
                    let idx = if x % 2 == 0 { byte >> 4 } else { byte & 0x0F };
                    if idx == magenta { break; }
                    x += 1;
                }
                // Flip Y (BMP is bottom-up, display is top-down), then scale by PIN_SCALE
                let rect = CreateRectRgn(
                    seg_start * PIN_SCALE,
                    (height - 1 - y) * PIN_SCALE,
                    x * PIN_SCALE,
                    (height - y) * PIN_SCALE,
                );
                CombineRgn(region, region, rect, RGN_OR);
                DeleteObject(rect);
            }
        }
    } else {
        // No magenta → entire bitmap is the region (scaled)
        DeleteObject(region);
        let full = CreateRectRgn(0, 0, width * PIN_SCALE, height * PIN_SCALE);
        PIN_GFX = Some(PinGfx {
            base_hbmp,
            src_width: width, src_height: height,
            width: width * PIN_SCALE, height: height * PIN_SCALE,
            region: full,
            idx_white, idx_silver, idx_gray,
            pixel_offset, row_bytes,
        });
        return;
    }

    PIN_GFX = Some(PinGfx {
        base_hbmp,
        src_width: width, src_height: height,
        width: width * PIN_SCALE, height: height * PIN_SCALE,
        region,
        idx_white, idx_silver, idx_gray,
        pixel_offset, row_bytes,
    });
}

/// Build a recoloured HBITMAP for the given pin colour.
unsafe fn make_coloured_bitmap(pin_color: u32) -> Option<windows::Win32::Graphics::Gdi::HBITMAP> {
    let gfx = PIN_GFX.as_ref()?;

    let lc = lighten(pin_color);
    let dc = darken(pin_color);

    // Copy BMP data and patch palette entries.
    let mut buf = BMP_DATA.to_vec();
    let palette_off = 54;
    let mut patch = |idx: u8, clr: u32| {
        let off = palette_off + (idx as usize) * 4;
        buf[off]     = (clr & 0xFF) as u8;           // B
        buf[off + 1] = ((clr >> 8) & 0xFF) as u8;    // G
        buf[off + 2] = ((clr >> 16) & 0xFF) as u8;   // R
    };
    patch(gfx.idx_white, lc);         // white  → light(pin_color)
    patch(gfx.idx_silver, pin_color); // silver → pin_color (the actual colour)
    patch(gfx.idx_gray, dc);          // gray   → dark(pin_color)

    let dc_screen = GetDC(None);
    let dib_ptr = buf[14..].as_ptr();
    let hbmp = CreateDIBitmap(
        dc_screen,
        Some(dib_ptr as *const _),
        CBM_INIT as u32,
        Some(buf[gfx.pixel_offset..].as_ptr() as *const _),
        Some(dib_ptr as *const _),
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, dc_screen);
    if hbmp.is_invalid() { None } else { Some(hbmp) }
}

// --- Per-pin data ---

struct PinData {
    callback_wnd: HWND,
    target_wnd: HWND,
    proxy_wnd: HWND,
    proxy_mode: bool,
    pin_color: u32,
}

// --- Public API ---

pub fn register_class(instance: windows::Win32::Foundation::HINSTANCE) -> bool {
    // Initialise global pin graphics (first call only)
    unsafe { init_pin_gfx(); }

    let remove_cursor = load_removepin_cursor();

    let name = to_wide("DeskPinsPinWnd");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(pin_window_proc),
        hInstance: instance,
        hCursor: remove_cursor,
        lpszClassName: PCWSTR::from_raw(name.as_ptr()),
        cbWndExtra: std::mem::size_of::<*mut std::ffi::c_void>() as i32,
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) != 0 }
}

pub fn class_name() -> Vec<u16> {
    to_wide("DeskPinsPinWnd")
}

pub fn create_pin(
    instance: windows::Win32::Foundation::HINSTANCE,
    callback: HWND,
    pin_color: u32,
) -> Option<HWND> {
    let gfx = unsafe { PIN_GFX.as_ref()? };
    let name = class_name();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR::from_raw(name.as_ptr()),
            windows::core::w!("DeskPin"),
            WS_POPUP,
            100, 100, gfx.width, gfx.height,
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

    let data = Box::new(PinData {
        callback_wnd: callback,
        target_wnd: HWND(std::ptr::null_mut()),
        proxy_wnd: HWND(std::ptr::null_mut()),
        proxy_mode: false,
        pin_color,
    });
    let ptr = Box::into_raw(data);
    unsafe { SetWindowLongPtrW(hwnd, 0, ptr as isize); }

    let dark = theme::is_dark_mode();
    theme::apply_theme(hwnd, dark);

    Some(hwnd)
}

pub fn assign_target(pin: HWND, target: HWND, poll_rate_ms: u32) -> bool {
    let data_ptr = get_data_mut(pin);
    if data_ptr.is_null() { return false; }
    let data = unsafe { &mut *data_ptr };
    if !data.target_wnd.is_invalid() { return false; }
    data.target_wnd = target;

    if !unsafe { IsWindowVisible(target).as_bool() } || is_window_rect_empty(target) {
        data.proxy_mode = true;
    }

    let owner = if data.proxy_mode && !data.proxy_wnd.is_invalid() {
        data.proxy_wnd
    } else {
        target
    };
    unsafe { SetWindowLongPtrW(pin, -8, owner.0 as isize); }

    unsafe {
        let _ = SetWindowPos(target, HWND_TOPMOST, 0, 0, 0, 0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }

    unsafe { size_and_position_pin(pin); }

    unsafe {
        let _ = ShowWindow(pin, SW_SHOW);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(target);
    }

    unsafe { SetTimer(pin, 1, poll_rate_ms, None); }
    true
}

pub fn remove_all_pins() {
    loop {
        let name = class_name();
        let found = unsafe {
            windows::Win32::UI::WindowsAndMessaging::FindWindowW(
                PCWSTR::from_raw(name.as_ptr()),
                PCWSTR::null(),
            )
        };
        match found {
            Ok(h) if !h.is_invalid() => { let _ = unsafe { DestroyWindow(h) }; }
            _ => break,
        }
    }
}

pub fn get_target(pin: HWND) -> Option<HWND> {
    let ptr = get_data(pin);
    if ptr.is_null() { return None; }
    let target = unsafe { (*ptr).target_wnd };
    if target.is_invalid() { None } else { Some(target) }
}

pub fn enumerate_pins() -> Vec<HWND> {
    let mut pins = Vec::new();
    let class = class_name();
    unsafe {
        let mut found = windows::Win32::UI::WindowsAndMessaging::FindWindowW(
            PCWSTR::from_raw(class.as_ptr()),
            PCWSTR::null(),
        );
        while let Ok(h) = found {
            if h.is_invalid() { break; }
            pins.push(h);
            found = FindWindowExW(None, h, PCWSTR::from_raw(class.as_ptr()), PCWSTR::null());
        }
    }
    pins
}

pub fn get_target_title(pin: HWND) -> String {
    if let Some(target) = get_target(pin) {
        let mut buf = [0u16; 256];
        unsafe {
            let len = GetWindowTextW(target, &mut buf);
            if len > 0 { return String::from_utf16_lossy(&buf[..len as usize]); }
        }
    }
    String::from("(no title)")
}

// --- Window procedure ---

unsafe extern "system" fn pin_window_proc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE { return LRESULT(1); }

    let data_ptr = GetWindowLongPtrW(hwnd, 0) as *mut PinData;
    if msg == WM_NCDESTROY {
        if !data_ptr.is_null() {
            let _ = Box::from_raw(data_ptr);
            SetWindowLongPtrW(hwnd, 0, 0);
        }
        return LRESULT(0);
    }
    if data_ptr.is_null() { return DefWindowProcW(hwnd, msg, wparam, lparam); }
    let data = &mut *data_ptr;

    match msg {
        WM_CREATE => {
            PostMessageW(data.callback_wnd, WM_PIN_STATUS, WPARAM(hwnd.0 as usize), LPARAM(1));
            let mut rc = RECT::default();
            GetWindowRect(hwnd, &mut rc);
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            let sw = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN);
            let sh = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN);
            let _ = SetWindowPos(hwnd, HWND::default(), (sw - w) / 2, (sh - h) / 2, 0, 0,
                SWP_NOZORDER | SWP_NOSIZE);
            LRESULT(0)
        }
        WM_DESTROY => {
            if !data.target_wnd.is_invalid() {
                let _ = SetWindowPos(data.target_wnd, HWND_NOTOPMOST, 0, 0, 0, 0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            KillTimer(hwnd, 1);
            PostMessageW(data.callback_wnd, WM_PIN_STATUS, WPARAM(hwnd.0 as usize), LPARAM(0));
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == 1 { poll_tick(hwnd, data); }
            LRESULT(0)
        }
        WM_PAINT => {
            paint_pin(hwnd, data);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_PIN_ASSIGN_WND => {
            assign_target(hwnd, HWND(wparam.0 as *mut _), lparam.0 as u32);
            LRESULT(1)
        }
        WM_PIN_RESET_TIMER => {
            if !data.target_wnd.is_invalid() {
                SetTimer(hwnd, 1, wparam.0 as u32, None);
            }
            LRESULT(0)
        }
        WM_PIN_GET_PINNED => LRESULT(data.target_wnd.0 as isize),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- Helpers ---

unsafe fn poll_tick(pin: HWND, data: &mut PinData) {
    if !IsWindow(data.target_wnd).as_bool() { let _ = DestroyWindow(pin); return; }

    if data.proxy_mode
        && (data.proxy_wnd.is_invalid() || !IsWindowVisible(data.proxy_wnd).as_bool())
        && !select_proxy(pin, data)
    {
        return;
    }

    let owner = if data.proxy_mode && !data.proxy_wnd.is_invalid() {
        data.proxy_wnd
    } else {
        data.target_wnd
    };

    let owner_visible = IsWindowVisible(owner).as_bool() && !IsIconic(owner).as_bool();
    let pin_visible = IsWindowVisible(pin).as_bool();
    if owner_visible != pin_visible {
        let _ = ShowWindow(pin, if owner_visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
    if !owner_visible { return; }

    let ex_style = GetWindowLongW(data.target_wnd, GWL_EXSTYLE);
    if ex_style & (WS_EX_TOPMOST.0 as i32) == 0 {
        let _ = SetWindowPos(data.target_wnd, HWND_TOPMOST, 0, 0, 0, 0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    position_on_caption(pin, owner);
}

unsafe fn select_proxy(pin: HWND, data: &mut PinData) -> bool {
    if !IsWindow(data.target_wnd).as_bool() { return false; }
    let _thread = GetWindowThreadProcessId(data.target_wnd, None);
    let mut child = windows::Win32::UI::WindowsAndMessaging::FindWindowExW(
        data.target_wnd, None, None, None);
    while let Ok(c) = child {
        if c.is_invalid() { break; }
        if IsWindowVisible(c).as_bool() && !IsIconic(c).as_bool() && !is_window_rect_empty(c) {
            data.proxy_wnd = c;
            SetWindowLongPtrW(pin, -8, c.0 as isize);
            let _ = SetWindowPos(c, pin, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            return true;
        }
        child = windows::Win32::UI::WindowsAndMessaging::FindWindowExW(
            data.target_wnd, c, None, None);
    }
    false
}

unsafe fn position_on_caption(pin: HWND, owner: HWND) {
    let style = GetWindowLongW(owner, WINDOW_LONG_PTR_INDEX(GWL_STYLE));
    let ex_style = GetWindowLongW(owner, GWL_EXSTYLE);

    let mut btn_count = 0i32;
    let has_sysmenu = (style & windows::Win32::UI::WindowsAndMessaging::WS_SYSMENU.0 as i32) != 0;
    let has_min = (style & windows::Win32::UI::WindowsAndMessaging::WS_MINIMIZEBOX.0 as i32) != 0;
    let has_max = (style & windows::Win32::UI::WindowsAndMessaging::WS_MAXIMIZEBOX.0 as i32) != 0;
    let has_help = (ex_style & windows::Win32::UI::WindowsAndMessaging::WS_EX_CONTEXTHELP.0 as i32) != 0;

    if has_sysmenu {
        btn_count += 1;
        if has_min { btn_count += 1; }
        if has_max { btn_count += 1; }
        if has_help && (!has_min && !has_max) { btn_count += 1; }
    }

    let mut pin_rc = RECT::default();
    let mut owner_rc = RECT::default();
    GetWindowRect(pin, &mut pin_rc);
    GetWindowRect(owner, &mut owner_rc);

    let btn_w = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
        windows::Win32::UI::WindowsAndMessaging::SM_CXSIZE);
    let pin_w = pin_rc.right - pin_rc.left;
    // Extra 10 px padding so the pin doesn't overlap the caption buttons.
    let x = owner_rc.right - (btn_count * btn_w) - pin_w - 20;

    let _ = SetWindowPos(pin, HWND::default(), x, owner_rc.top + 3, 0, 0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
}

unsafe fn size_and_position_pin(pin: HWND) {
    let gfx = match PIN_GFX.as_ref() { Some(g) => g, _ => { return; } };

    // Set pin window size from the embedded bitmap.
    let _ = SetWindowPos(pin, HWND::default(), 0, 0, gfx.width, gfx.height,
        SWP_NOMOVE | SWP_NOZORDER);

    // Copy the pre-built region (SetWindowRgn takes ownership).
    let rgn_copy = CreateRectRgn(0, 0, 0, 0);
    CombineRgn(rgn_copy, gfx.region, HRGN::default(), RGN_COPY);
    SetWindowRgn(pin, rgn_copy, false);
}

unsafe fn paint_pin(pin: HWND, data: &PinData) {
    let gfx = match PIN_GFX.as_ref() { Some(g) => g, _ => { return; } };

    // Build a recoloured bitmap for this pin's colour.
    let coloured = match make_coloured_bitmap(data.pin_color) {
        Some(h) => h,
        None => return,
    };

    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
    if let dc = BeginPaint(pin, &mut ps) {
        let mem_dc = CreateCompatibleDC(dc);
        if mem_dc.is_invalid() {
            DeleteObject(coloured);
            EndPaint(pin, &ps);
            return;
        }
        let old_bmp = SelectObject(mem_dc, coloured);
        StretchBlt(dc, 0, 0, gfx.width, gfx.height,
                   mem_dc, 0, 0, gfx.src_width, gfx.src_height, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteDC(mem_dc);
        DeleteObject(coloured);
        EndPaint(pin, &ps);
    } else {
        DeleteObject(coloured);
    }
}

fn get_data(pin: HWND) -> *const PinData {
    unsafe { GetWindowLongPtrW(pin, 0) as *const PinData }
}

fn get_data_mut(pin: HWND) -> *mut PinData {
    unsafe { GetWindowLongPtrW(pin, 0) as *mut PinData }
}

fn is_window_rect_empty(hwnd: HWND) -> bool {
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc).is_err() } { return true; }
    rc.right - rc.left <= 0 || rc.bottom - rc.top <= 0
}

fn to_wide(s: &str) -> Vec<u16> {
    std::ffi::OsString::from(s).encode_wide().chain(std::iter::once(0)).collect()
}

// --- Embedded removepin cursor ---
static REMOVEPIN_CUR: &[u8] = include_bytes!("../resources/removepin.cur");

/// Load the removepin cursor from embedded .cur data via temp file.
fn load_removepin_cursor() -> windows::Win32::UI::WindowsAndMessaging::HCURSOR {
    use windows::Win32::UI::WindowsAndMessaging::HCURSOR;
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    let mut path = std::env::temp_dir();
    path.push(format!("deskpins_cursor_remove_{}.cur", std::process::id()));
    if let Ok(mut f) = std::fs::File::create(&path) {
        let _ = f.write_all(REMOVEPIN_CUR);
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
