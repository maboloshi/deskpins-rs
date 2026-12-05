//! Pin window — a small shaped popup placed on a target window's title bar.
//!
//! Each pin manages one topmost window. A WM_TIMER-based poll loop
//! keeps the pin positioned correctly and restores the `WS_EX_TOPMOST`
//! style if the target application removes it.
//!
//! The pin image is loaded from the embedded `pin.bmp` (64×64, 4-bit
//! indexed, magenta = transparent).  Every palette entry is recoloured at
//! load time to the user's chosen pin colour by keeping its shading and
//! swapping hue/saturation, so the artwork looks the same in any colour.
//!
//! **Proxy mode**: when the target window is hidden/minimized/VCL,
//! we find a visible child-owned window to use as the anchor.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CBM_INIT, COLORONCOLOR, CombineRgn, CreateCompatibleDC, CreateDIBitmap,
    CreateRectRgn, DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint, GDI_REGION_TYPE, GetDC,
    HALFTONE, HRGN, InvalidateRect, RGN_COPY, RGN_OR, ReleaseDC, SRCCOPY, SelectObject,
    SetStretchBltMode, SetWindowRgn, StretchBlt,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GWL_EXSTYLE, GWL_STYLE,
    GetWindowLongPtrW, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
    HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible, KillTimer,
    LoadCursorFromFileW, PostMessageW, RegisterClassExW, SM_CXSIZE, SM_CYCAPTION, SMTO_ABORTIFHUNG,
    SMTO_BLOCK, SW_HIDE, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SendMessageTimeoutW, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TITLEBARINFOEX, WINDOW_LONG_PTR_INDEX, WM_DESTROY,
    WM_GETTITLEBARINFOEX, WM_LBUTTONDOWN, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_TIMER,
    WNDCLASSEXW, WS_EX_CONTEXTHELP, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
};
use windows::core::PCWSTR;

use std::os::windows::ffi::OsStrExt;
use std::sync::{Mutex, OnceLock};

// --- App messages (must match app.rs) ---
pub const WM_PIN_STATUS: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
pub const WM_PIN_RESET_TIMER: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 5;
pub const WM_PIN_GET_PINNED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 6;
/// New edge length in DIPs; applied to the pin that already exists.
pub const WM_PIN_SET_SIZE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 7;
/// New pin colour, in the config's 0xBBGGRR format.
pub const WM_PIN_SET_COLOR: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 8;

// --- Embedded pin bitmap (64×64, 4-bit indexed, magenta = transparent) ---

static BMP_DATA: &[u8] = include_bytes!("../resources/pin.bmp");

/// Pre-loaded pin graphics — created once in `register_class`.
struct PinGfx {
    /// Source dimensions of the artwork.
    src_width: i32,
    src_height: i32,
    /// Palette entries that carry the artwork: (index, r, g, b).
    colours: Vec<(u8, u8, u8, u8)>,
    /// Palette index used as the transparent colour.
    magenta_idx: Option<u8>,
    /// Offset in BMP_DATA where pixel bits start.
    pixel_offset: usize,
    /// Bytes per row (padded to 4-byte boundary).
    row_bytes: usize,
}

// GDI handles are only touched on the engine thread.
unsafe impl Send for PinGfx {}
unsafe impl Sync for PinGfx {}

static PIN_GFX: OnceLock<PinGfx> = OnceLock::new();

/// Saturation at which the artwork is drawn as-is; a pin colour with less
/// saturation washes the artwork out, a fully saturated one keeps it.
const PIN_REFERENCE_SATURATION: f32 = 0.9;

/// Smallest edge length a pin is ever drawn at, in pixels.  Only reachable on
/// a window narrower than the pin, where covering the caption buttons would be
/// worse than a small pin.
const PIN_MIN_PX: i32 = 8;

/// Edge length in pixels of a pin configured as `dip` DIPs wide.
fn size_for_dip(dip: u32, dpi: u32) -> i32 {
    (((dip as i32) * (dpi as i32) + 48) / 96).max(PIN_MIN_PX)
}

/// The rectangles a pin is placed against, in screen pixels.
#[derive(Clone, Copy)]
struct CaptionFrame {
    /// Title bar top.
    top: i32,
    /// Title bar height.
    height: i32,
    /// Right edge of the title bar, where the caption buttons end.
    right: i32,
    /// Visible window edges.
    window_left: i32,
    window_right: i32,
    /// Caption buttons the window draws.
    button_count: i32,
    button_width: i32,
}

/// Where a pin of `size` pixels belongs on a caption band.
///
/// Vertical: centred on the band, but never above it.  A pin taller than the
/// bar bleeds into the client area — the pin has to look attached to the
/// window, not floating over whatever sits above it.
///
/// Horizontal: left of the caption buttons, with a gap that follows the bar
/// height, and never outside the visible window.  On a narrow window the pin
/// slides left over the title text, and when even that does not fit it is
/// shrunk rather than allowed to cover the buttons.
///
/// Returns the pin's top-left corner and its final edge length.
fn place_pin(frame: CaptionFrame, size: i32, dpi: u32) -> (i32, i32, i32) {
    let margin = (2 * dpi as i32 / 96).max(1);
    let gap = (frame.height / 4).max(margin);
    let buttons_left = frame.right - frame.button_count * frame.button_width;
    let room = (buttons_left - gap - (frame.window_left + margin))
        .min(frame.window_right - frame.window_left - 2 * margin);
    let size = size.min(room.max(PIN_MIN_PX));
    let x = (buttons_left - gap - size).max(frame.window_left + margin);
    let y = (frame.top + (frame.height - size) / 2).max(frame.top);
    (x, y, size)
}

fn dpi_of(hwnd: HWND) -> u32 {
    unsafe { GetDpiForWindow(hwnd).max(96) }
}

/// Split a colour into hue / saturation / value, each 0..=1.
fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let r = r as f32 / 255.0;
    let g = g as f32 / 255.0;
    let b = b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    let hue = if chroma == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / chroma).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / chroma + 2.0) / 6.0
    } else {
        ((r - g) / chroma + 4.0) / 6.0
    };
    let saturation = if max == 0.0 { 0.0 } else { chroma / max };
    (hue, saturation, max)
}

/// Pack hue / saturation / value back into a `0x00BBGGRR` colour.
fn hsv_to_colour(h: f32, s: f32, v: f32) -> u32 {
    let channel = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        let f = v - v * s * (k.min(4.0 - k)).clamp(0.0, 1.0);
        (f * 255.0).round() as u32
    };
    // Standard conversion: red is f(5), green f(3), blue f(1).
    channel(1.0) | (channel(3.0) << 8) | (channel(5.0) << 16)
}

/// Recolour one palette entry for the chosen pin colour: the entry keeps its
/// brightness, takes the pin colour's hue and follows its saturation, so the
/// drawn shading survives any colour (and a grey choice gives a grey pin).
fn recolour_entry(r: u8, g: u8, b: u8, hue: f32, saturation: f32) -> u32 {
    let (_, entry_saturation, value) = rgb_to_hsv(r, g, b);
    if entry_saturation < 0.1 {
        return (r as u32) | ((g as u32) << 8) | ((b as u32) << 16);
    }
    let saturation = (entry_saturation * saturation / PIN_REFERENCE_SATURATION).min(1.0);
    hsv_to_colour(hue, saturation, value)
}

/// One-time initialisation: parse the embedded BMP and find palette entries.
unsafe fn init_pin_gfx() {
    if PIN_GFX.get().is_some() {
        return;
    }

    let data = BMP_DATA;
    if data.len() < 54 {
        return;
    }
    if &data[0..2] != b"BM" {
        return;
    }

    let pixel_offset = u32::from_le_bytes([data[10], data[11], data[12], data[13]]) as usize;
    let width = i32::from_le_bytes([data[18], data[19], data[20], data[21]]);
    let height = i32::from_le_bytes([data[22], data[23], data[24], data[25]]);
    let bit_count = u16::from_le_bytes([data[28], data[29]]);

    if bit_count != 4 {
        return;
    }
    if width <= 0 || height <= 0 {
        return;
    }

    let palette_entries = 16usize;
    let palette_offset = 54;
    let row_bytes = ((width as usize) * 4).div_ceil(32) * 4;

    let mut colours: Vec<(u8, u8, u8, u8)> = Vec::new();
    let mut magenta_idx: Option<u8> = None;

    for i in 0..palette_entries {
        let off = palette_offset + i * 4;
        let b = data[off];
        let g = data[off + 1];
        let r = data[off + 2];
        if (r, g, b) == (255, 0, 255) {
            magenta_idx = Some(i as u8);
        } else {
            colours.push((i as u8, r, g, b));
        }
    }

    if colours.is_empty() {
        return;
    }

    let _ = PIN_GFX.set(PinGfx {
        src_width: width,
        src_height: height,
        colours,
        magenta_idx,
        pixel_offset,
        row_bytes,
    });
}

/// Build a window region matching the pin bitmap drawn at `size` pixels.
unsafe fn build_region(gfx: &PinGfx, size: i32) -> windows::Win32::Graphics::Gdi::HRGN {
    let width = gfx.src_width.max(1);
    let height = gfx.src_height.max(1);
    let mut region = CreateRectRgn(0, 0, 0, 0);
    if let Some(magenta) = gfx.magenta_idx {
        let data = BMP_DATA;
        for y in 0..height {
            let row_off = gfx.pixel_offset + (y as usize) * gfx.row_bytes;
            let top = (height - 1 - y) * size / height;
            let bottom = (height - y) * size / height;
            let mut x = 0i32;
            while x < width {
                while x < width {
                    let byte = data[row_off + (x as usize) / 2];
                    let idx = if x % 2 == 0 { byte >> 4 } else { byte & 0x0F };
                    if idx != magenta {
                        break;
                    }
                    x += 1;
                }
                if x >= width {
                    break;
                }
                let seg_start = x;
                while x < width {
                    let byte = data[row_off + (x as usize) / 2];
                    let idx = if x % 2 == 0 { byte >> 4 } else { byte & 0x0F };
                    if idx == magenta {
                        break;
                    }
                    x += 1;
                }
                let rect = CreateRectRgn(seg_start * size / width, top, x * size / width, bottom);
                CombineRgn(region, region, rect, RGN_OR);
                let _ = DeleteObject(rect);
            }
        }
    } else {
        let _ = DeleteObject(region);
        region = CreateRectRgn(0, 0, size, size);
    }
    region
}

/// One master window region per pin size.  `build_region` walks the bitmap and
/// issues a GDI call per opaque run, which is far too much work to repeat for
/// every pin; the size only changes between displays.
struct RegionCache(Mutex<Vec<(i32, HRGN)>>);

// GDI handles are only touched on the engine thread.
unsafe impl Send for RegionCache {}
unsafe impl Sync for RegionCache {}

static REGIONS: OnceLock<RegionCache> = OnceLock::new();

unsafe fn master_region(size: i32) -> Option<HRGN> {
    let gfx = PIN_GFX.get()?;
    let cache = REGIONS.get_or_init(|| RegionCache(Mutex::new(Vec::new())));
    let mut regions = cache.0.lock().ok()?;
    if let Some((_, region)) = regions.iter().find(|(s, _)| *s == size) {
        return Some(*region);
    }
    let region = build_region(gfx, size);
    regions.push((size, region));
    Some(region)
}

/// Shapes `pin` like the pin bitmap.  `SetWindowRgn` takes ownership of the
/// handle it is given, so each window receives a copy and the cached master
/// stays valid for the next pin.
unsafe fn apply_region(pin: HWND, size: i32) -> bool {
    let Some(master) = master_region(size) else {
        return false;
    };
    let copy = CreateRectRgn(0, 0, 0, 0);
    if copy.is_invalid() {
        return false;
    }
    if CombineRgn(copy, master, copy, RGN_COPY) == GDI_REGION_TYPE(0) {
        let _ = DeleteObject(copy);
        return false;
    }
    if SetWindowRgn(pin, copy, false) == 0 {
        let _ = DeleteObject(copy);
        return false;
    }
    true
}

/// Build a recoloured HBITMAP for the given pin colour.
unsafe fn make_coloured_bitmap(pin_color: u32) -> Option<windows::Win32::Graphics::Gdi::HBITMAP> {
    let gfx = PIN_GFX.get()?;
    // Config stores 0xBBGGRR; the palette is patched in RGB below.
    let pin_color = (pin_color & 0xFF) << 16 | (pin_color & 0xFF00) | (pin_color >> 16) & 0xFF;
    let (hue, saturation, _) = rgb_to_hsv(
        ((pin_color >> 16) & 0xFF) as u8,
        ((pin_color >> 8) & 0xFF) as u8,
        (pin_color & 0xFF) as u8,
    );

    // Copy BMP data and patch palette entries.
    let mut buf = BMP_DATA.to_vec();
    let palette_off = 54;
    for &(idx, r, g, b) in &gfx.colours {
        let clr = recolour_entry(r, g, b, hue, saturation);
        let off = palette_off + (idx as usize) * 4;
        buf[off] = (clr & 0xFF) as u8; // B
        buf[off + 1] = ((clr >> 8) & 0xFF) as u8; // G
        buf[off + 2] = ((clr >> 16) & 0xFF) as u8; // R
    }
    // The key colour never paints a pixel, but HALFTONE blends it into the
    // scaled edges; give it the pin's dark shade so the rim stays in the
    // artwork's palette instead of glowing magenta.
    if let Some(idx) = gfx.magenta_idx {
        let rim = hsv_to_colour(hue, saturation.min(1.0), 0.2);
        let off = palette_off + (idx as usize) * 4;
        buf[off] = (rim & 0xFF) as u8;
        buf[off + 1] = ((rim >> 8) & 0xFF) as u8;
        buf[off + 2] = ((rim >> 16) & 0xFF) as u8;
    }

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
    /// Configured edge length in DIPs, from the options dialog.
    size_dip: u32,
    /// Edge length in pixels for the target display's DPI.
    size: i32,
    /// Title bar measured for the owner at its current size and DPI.
    caption: Option<CaptionCache>,
    set_topmost: bool,
    /// Caption position the pin was last moved to.  The tracker polls every
    /// `track_rate` milliseconds, but a window that is not moving keeps the
    /// same caption position, so the `SetWindowPos` call is redundant then
    /// (it is what makes an idle pin cost ~0.3 ms per tick).
    last_pos: Option<(i32, i32)>,
}

// --- Public API ---

pub fn register_class(instance: windows::Win32::Foundation::HINSTANCE) -> bool {
    // Initialise global pin graphics (first call only)
    unsafe {
        init_pin_gfx();
    }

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

/// Creates a pin for `target` and shows it, shaped and positioned, in one go.
///
/// The window is created at its final size and place on purpose.  A fresh pin
/// that is resized right after creation pays for the window manager's slow
/// path once (measured at 24-45 ms on a 150 % display), while the very same
/// call repeated immediately costs ~3 ms; creating it correctly costs nothing
/// and also means the first paint is already clipped to the pin shape.
///
/// Returns `None` when the pin could not be put on screen, and leaves no
/// window behind.  Without the tracking timer a pin would never follow its
/// target or notice it closing.
///
/// `bring_to_front` hands the foreground to `target` as well; the manual click
/// path wants that (the original DeskPins does it, and the user just clicked
/// the window), Auto-Pin must not.
pub fn create_pin(
    instance: windows::Win32::Foundation::HINSTANCE,
    callback: HWND,
    pin_color: u32,
    pin_size_dip: u32,
    target: HWND,
    poll_rate_ms: u32,
    bring_to_front: bool,
) -> Option<HWND> {
    PIN_GFX.get()?;

    // Hidden and minimised targets are followed through a visible child
    // window instead; that proxy is picked on the first tracking tick.
    let proxy_mode = !unsafe { IsWindowVisible(target).as_bool() } || is_window_rect_empty(target);
    let already_topmost =
        (unsafe { GetWindowLongW(target, GWL_EXSTYLE) } & WS_EX_TOPMOST.0 as i32) != 0;

    let mut data = Box::new(PinData {
        callback_wnd: callback,
        target_wnd: target,
        proxy_wnd: HWND(std::ptr::null_mut()),
        proxy_mode,
        pin_color,
        size_dip: pin_size_dip,
        size: 0,
        caption: None,
        set_topmost: !already_topmost,
        // Left for the first tracking tick to confirm: it costs one cheap
        // `SetWindowPos` on a position that is already right, and it corrects
        // the pin if the window manager adjusted the requested rectangle.
        last_pos: None,
    });
    let (x, y, size) = unsafe { compute_placement(target, &mut data) };
    data.size = size;

    let name = class_name();
    let hwnd = unsafe {
        CreateWindowExW(
            // A pin is a decoration: it must never take the foreground, which
            // would also pull the text-input stack into the process.
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR::from_raw(name.as_ptr()),
            windows::core::w!("DeskPin"),
            WS_POPUP,
            x,
            y,
            size,
            size,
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

    let ptr = Box::into_raw(data);
    unsafe {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(0), ptr as isize);
        // Owned by the window it decorates, so it never floats above other
        // applications' topmost windows on its own.
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(-8), target.0 as isize);
        apply_region(hwnd, size);
    }
    if bring_to_front {
        hand_foreground_over(target);
    }

    if !already_topmost {
        unsafe {
            let _ = SetWindowPos(
                target,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    if unsafe { SetTimer(hwnd, 1, poll_rate_ms, None) } == 0 {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return None;
    }
    Some(hwnd)
}

/// Hands `target` the foreground after a manual pin click.
///
/// The original DeskPins calls `SetForegroundWindow` on its engine thread
/// right after showing the pin.  Here that call runs on a throwaway thread,
/// because Windows completes the switch out of band and the calling thread can
/// sit in the call for a while; the pin's first `WM_PAINT` is queued behind
/// it, and that wait is what used to make a fresh pin appear late.
///
/// The call happens once the pin exists and is owned by `target`, but before
/// the `HWND_TOPMOST` raise.  Activating the window first also makes that
/// raise cheap: the first `SetWindowPos(HWND_TOPMOST)` on a window was
/// measured at ~190 ms on a 150 % display, the same call on an already
/// activated window at ~45 ms, so the pin paints sooner as well.
///
/// A pin created for Auto-Pin must not do this: the window appeared on its
/// own, and stealing the foreground from whatever the user is typing into
/// would be hostile.
fn hand_foreground_over(target: HWND) {
    let raw = target.0 as isize;
    std::thread::spawn(move || unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
        let target = HWND(raw as *mut _);
        let _ = SetForegroundWindow(target);
    });
}

/// Destroys every pin window.
///
/// This runs on the shutdown path, before the engine thread is joined, so it
/// must not be able to spin forever: a `while (FindWindowW(...))` loop would
/// retry the same window endlessly if `DestroyWindow` ever failed, leaving the
/// process unable to exit.  Take a snapshot instead and stop at the first
/// window that refuses to die.
pub fn remove_all_pins() {
    for pin in enumerate_pins() {
        if unsafe { DestroyWindow(pin) }.is_err() {
            break;
        }
    }
}

pub fn get_target(pin: HWND) -> Option<HWND> {
    let ptr = get_data(pin);
    if ptr.is_null() {
        return None;
    }
    let target = unsafe { (*ptr).target_wnd };
    if target.is_invalid() {
        None
    } else {
        Some(target)
    }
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
            if h.is_invalid() {
                break;
            }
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
            if len > 0 {
                return String::from_utf16_lossy(&buf[..len as usize]);
            }
        }
    }
    String::from("(no title)")
}

// --- Window procedure ---

unsafe extern "system" fn pin_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        return LRESULT(1);
    }

    let data_ptr = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(0)) as *mut PinData;
    if msg == WM_NCDESTROY {
        if !data_ptr.is_null() {
            let _ = Box::from_raw(data_ptr);
            SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(0), 0);
        }
        return LRESULT(0);
    }
    if data_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let data = &mut *data_ptr;

    match msg {
        WM_DESTROY => {
            if data.set_topmost && !data.target_wnd.is_invalid() {
                // Post this instead of sending it.  `SetWindowPos` on a window
                // owned by another thread is a synchronous send: win32k waits
                // for that thread to handle `WM_WINDOWPOSCHANGING` before it
                // returns.  Measured here: 3-6 ms against a thread that pumps
                // its queue, ~190 ms against one that pumps every 20 ms, 3.3 s
                // against one that never pumps.  Sending it from `WM_DESTROY`
                // held the whole engine thread (and this window's own
                // teardown) for that long; `SWP_ASYNCWINDOWPOS` lets the
                // target's thread apply the change on its own time while this
                // thread finishes destroying the pin.
                let _ = SetWindowPos(
                    data.target_wnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_ASYNCWINDOWPOS | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            let _ = KillTimer(hwnd, 1);
            let _ = PostMessageW(
                data.callback_wnd,
                WM_PIN_STATUS,
                WPARAM(hwnd.0 as usize),
                LPARAM(0),
            );
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == 1 {
                poll_tick(hwnd, data);
            }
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
        WM_PIN_RESET_TIMER => {
            if !data.target_wnd.is_invalid() {
                SetTimer(hwnd, 1, wparam.0 as u32, None);
            }
            LRESULT(0)
        }
        WM_PIN_SET_SIZE => {
            data.size_dip = wparam.0 as u32;
            let owner = pin_owner(data);
            if !owner.is_invalid() {
                position_on_caption(hwnd, data, owner);
            }
            LRESULT(0)
        }
        WM_PIN_SET_COLOR => {
            data.pin_color = wparam.0 as u32;
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_PIN_GET_PINNED => LRESULT(data.target_wnd.0 as isize),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- Helpers ---

/// The window whose title bar the pin currently decorates: the target itself,
/// or the visible proxy found for a hidden / minimised target.
fn pin_owner(data: &PinData) -> HWND {
    if data.proxy_mode && !data.proxy_wnd.is_invalid() {
        data.proxy_wnd
    } else {
        data.target_wnd
    }
}

unsafe fn poll_tick(pin: HWND, data: &mut PinData) {
    if !IsWindow(data.target_wnd).as_bool() {
        let _ = DestroyWindow(pin);
        return;
    }

    if data.proxy_mode
        && (data.proxy_wnd.is_invalid() || !IsWindowVisible(data.proxy_wnd).as_bool())
        && !select_proxy(pin, data)
    {
        return;
    }

    let owner = pin_owner(data);

    let owner_visible = IsWindowVisible(owner).as_bool() && !IsIconic(owner).as_bool();
    let pin_visible = IsWindowVisible(pin).as_bool();
    if owner_visible != pin_visible {
        let _ = ShowWindow(
            pin,
            if owner_visible {
                SW_SHOWNOACTIVATE
            } else {
                SW_HIDE
            },
        );
    }
    if !owner_visible {
        return;
    }

    let ex_style = GetWindowLongW(data.target_wnd, GWL_EXSTYLE);
    if ex_style & (WS_EX_TOPMOST.0 as i32) == 0 {
        let _ = SetWindowPos(
            data.target_wnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        data.set_topmost = true;
    }
    position_on_caption(pin, data, owner);
}

unsafe fn select_proxy(pin: HWND, data: &mut PinData) -> bool {
    if !IsWindow(data.target_wnd).as_bool() {
        return false;
    }
    let _thread = GetWindowThreadProcessId(data.target_wnd, None);
    let mut child =
        windows::Win32::UI::WindowsAndMessaging::FindWindowExW(data.target_wnd, None, None, None);
    while let Ok(c) = child {
        if c.is_invalid() {
            break;
        }
        if IsWindowVisible(c).as_bool() && !IsIconic(c).as_bool() && !is_window_rect_empty(c) {
            data.proxy_wnd = c;
            SetWindowLongPtrW(pin, WINDOW_LONG_PTR_INDEX(-8), c.0 as isize);
            let _ = SetWindowPos(c, pin, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            return true;
        }
        child =
            windows::Win32::UI::WindowsAndMessaging::FindWindowExW(data.target_wnd, c, None, None);
    }
    false
}

/// The title bar inside a window rectangle, cached for the owner's current
/// size and DPI: the bar only moves or resizes together with the window, so a
/// moving window keeps the offsets and a resize invalidates them.
#[derive(Clone, Copy)]
struct CaptionOffsets {
    /// Title bar top, relative to the window rectangle.
    top: i32,
    /// Title bar height in pixels.
    height: i32,
    /// Distance from the window's right edge to the title bar's right edge.
    right: i32,
    /// Distance from the window rectangle's left edge to the visible edge.
    visible_left: i32,
    /// Distance from the window rectangle's right edge to the visible edge.
    visible_right: i32,
}

#[derive(Clone, Copy)]
struct CaptionCache {
    owner: HWND,
    width: i32,
    height: i32,
    dpi: u32,
    offsets: CaptionOffsets,
}

/// The window's visible frame.  `GetWindowRect` includes the resize border
/// that DWM draws outside the visible edge, which on a 150 % display is about
/// 11 px of frame a decoration must not be placed in.
unsafe fn visible_frame(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    let _ = GetWindowRect(hwnd, &mut rect);
    let mut extended = RECT::default();
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        (&raw mut extended).cast(),
        std::mem::size_of::<RECT>() as u32,
    )
    .is_ok()
        && extended.right > extended.left
        && extended.bottom > extended.top
    {
        return extended;
    }
    rect
}

/// The window's title bar rectangle in screen coordinates.
///
/// `WM_GETTITLEBARINFOEX` is a synchronous send to another process, so it is
/// bounded by a timeout: a hung application would otherwise stall every pin
/// that decorates it.  The answer is cached by [`caption_offsets`], so this
/// runs once per window geometry rather than once per tracking tick.
unsafe fn query_title_bar(hwnd: HWND) -> Option<RECT> {
    let mut info = TITLEBARINFOEX {
        cbSize: std::mem::size_of::<TITLEBARINFOEX>() as u32,
        ..Default::default()
    };
    let mut result = 0usize;
    let answered = SendMessageTimeoutW(
        hwnd,
        WM_GETTITLEBARINFOEX,
        WPARAM(0),
        LPARAM(&raw mut info as isize),
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        50,
        Some(&mut result),
    )
    .0 != 0;
    let bar = info.rcTitleBar;
    (answered && bar.right > bar.left && bar.bottom > bar.top).then_some(bar)
}

/// Where the title bar sits inside `win`, measured once per window geometry.
///
/// `GetTitleBarInfo` reports the bar of windows that draw their own caption
/// (WinUI 3, Chromium) as well as the classic frame; when it does not answer,
/// the system caption height anchored at the visible top is a usable stand-in.
///
/// Deriving the bar from the client rectangle instead would fold a menu bar
/// into the "title bar", and the pin would then be centred over the menu.
unsafe fn measure_caption(owner: HWND, win: &RECT, dpi: u32) -> CaptionOffsets {
    let visible = visible_frame(owner);
    let bar_height = unsafe { GetSystemMetricsForDpi(SM_CYCAPTION, dpi) }.max(1);
    match query_title_bar(owner) {
        Some(bar) => CaptionOffsets {
            top: bar.top - win.top,
            height: bar.bottom - bar.top,
            right: win.right - bar.right,
            visible_left: visible.left - win.left,
            visible_right: win.right - visible.right,
        },
        None => CaptionOffsets {
            top: visible.top - win.top,
            height: bar_height,
            right: win.right - visible.right,
            visible_left: visible.left - win.left,
            visible_right: win.right - visible.right,
        },
    }
}

unsafe fn caption_offsets(
    owner: HWND,
    win: &RECT,
    dpi: u32,
    cache: &mut Option<CaptionCache>,
) -> CaptionOffsets {
    let width = win.right - win.left;
    let height = win.bottom - win.top;
    if let Some(cached) = cache
        && cached.owner == owner
        && cached.width == width
        && cached.height == height
        && cached.dpi == dpi
    {
        return cached.offsets;
    }
    let offsets = measure_caption(owner, win, dpi);
    *cache = Some(CaptionCache {
        owner,
        width,
        height,
        dpi,
        offsets,
    });
    offsets
}

/// Screen position and edge length the pin wants for its current owner.
unsafe fn compute_placement(owner: HWND, data: &mut PinData) -> (i32, i32, i32) {
    let mut win = RECT::default();
    let _ = GetWindowRect(owner, &mut win);
    let dpi = dpi_of(owner);
    let caption = caption_offsets(owner, &win, dpi, &mut data.caption);

    let style = GetWindowLongW(owner, GWL_STYLE);
    let ex_style = GetWindowLongW(owner, GWL_EXSTYLE);
    let button_count = caption_button_count(style, ex_style);
    let button_w = GetSystemMetricsForDpi(SM_CXSIZE, dpi);

    let frame = CaptionFrame {
        top: win.top + caption.top,
        height: caption.height,
        right: win.right - caption.right,
        window_left: win.left + caption.visible_left,
        window_right: win.right - caption.visible_right,
        button_count,
        button_width: button_w,
    };
    place_pin(frame, size_for_dip(data.size_dip, dpi), dpi)
}

unsafe fn position_on_caption(pin: HWND, data: &mut PinData, owner: HWND) {
    let (x, y, size) = compute_placement(owner, data);
    if size != data.size {
        data.size = size;
        size_and_position_pin(pin, data);
        let _ = InvalidateRect(pin, None, false);
        data.last_pos = None;
    }

    // The tracker polls several times a second even when nothing moves; skip
    // the window-manager round trip in that case.  A failed call is not
    // recorded, so the next tick tries again.
    if data.last_pos == Some((x, y)) {
        return;
    }
    if SetWindowPos(
        pin,
        HWND::default(),
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
    )
    .is_ok()
    {
        data.last_pos = Some((x, y));
    }
}

/// How many caption buttons the window draws, which decides how far left of
/// the corner the pin sits.
///
/// Windows shows "minimise" and "maximise" independently, and the context-help
/// button only where there is a system menu but neither of those two.  Being
/// one button off shifts every pin of that window by a whole button width.
fn caption_button_count(style: i32, ex_style: i32) -> i32 {
    let style = style as u32;
    let ex_style = ex_style as u32;
    if style & WS_SYSMENU.0 == 0 {
        return 0;
    }
    let has_min = style & WS_MINIMIZEBOX.0 != 0;
    let has_max = style & WS_MAXIMIZEBOX.0 != 0;
    let mut count = 1;
    count += i32::from(has_min);
    count += i32::from(has_max);
    if ex_style & WS_EX_CONTEXTHELP.0 != 0 && !has_min && !has_max {
        count += 1;
    }
    count
}

unsafe fn size_and_position_pin(pin: HWND, data: &PinData) {
    if PIN_GFX.get().is_none() {
        return;
    }

    let _ = SetWindowPos(
        pin,
        HWND::default(),
        0,
        0,
        data.size,
        data.size,
        SWP_NOMOVE | SWP_NOZORDER,
    );

    apply_region(pin, data.size);
}

unsafe fn paint_pin(pin: HWND, data: &PinData) {
    let Some(gfx) = PIN_GFX.get() else {
        return;
    };

    // Build a recoloured bitmap for this pin's colour.
    let coloured = match make_coloured_bitmap(data.pin_color) {
        Some(h) => h,
        None => return,
    };

    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
    let dc = BeginPaint(pin, &mut ps);
    let mem_dc = CreateCompatibleDC(dc);
    if mem_dc.is_invalid() {
        let _ = DeleteObject(coloured);
        let _ = EndPaint(pin, &ps);
        return;
    }
    let old_bmp = SelectObject(mem_dc, coloured);
    // The artwork is drawn down to the pin size; HALFTONE keeps the shading
    // instead of dropping every other pixel (the default COLORONCOLOR).
    SetStretchBltMode(dc, HALFTONE);
    let _ = StretchBlt(
        dc,
        0,
        0,
        data.size,
        data.size,
        mem_dc,
        0,
        0,
        gfx.src_width,
        gfx.src_height,
        SRCCOPY,
    );
    SetStretchBltMode(dc, COLORONCOLOR);
    SelectObject(mem_dc, old_bmp);
    let _ = DeleteDC(mem_dc);
    let _ = DeleteObject(coloured);
    let _ = EndPaint(pin, &ps);
}

fn get_data(pin: HWND) -> *const PinData {
    unsafe { GetWindowLongPtrW(pin, WINDOW_LONG_PTR_INDEX(0)) as *const PinData }
}

fn is_window_rect_empty(hwnd: HWND) -> bool {
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc).is_err() } {
        return true;
    }
    rc.right - rc.left <= 0 || rc.bottom - rc.top <= 0
}

fn to_wide(s: &str) -> Vec<u16> {
    std::ffi::OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

// --- Embedded removepin cursor ---
static REMOVEPIN_CUR: &[u8] = include_bytes!("../resources/removepin.cur");

/// Load the removepin cursor from embedded .cur data via temp file.
fn load_removepin_cursor() -> windows::Win32::UI::WindowsAndMessaging::HCURSOR {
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
    let cursor =
        unsafe { LoadCursorFromFileW(PCWSTR::from_raw(wide.as_ptr())).unwrap_or_default() };
    let _ = std::fs::remove_file(&path);
    cursor
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYS_MENU: u32 = WS_SYSMENU.0;
    const MIN: u32 = WS_MINIMIZEBOX.0;
    const MAX: u32 = WS_MAXIMIZEBOX.0;
    const HELP: u32 = WS_EX_CONTEXTHELP.0;

    #[test]
    fn a_window_without_a_system_menu_has_no_caption_buttons() {
        assert_eq!(caption_button_count(0, 0), 0);
        assert_eq!(caption_button_count(0, HELP as i32), 0);
        assert_eq!(caption_button_count(MIN as i32, 0), 0);
    }

    #[test]
    fn minimise_and_maximise_each_add_a_button() {
        assert_eq!(caption_button_count(SYS_MENU as i32, 0), 1);
        assert_eq!(caption_button_count((SYS_MENU | MIN) as i32, 0), 2);
        assert_eq!(caption_button_count((SYS_MENU | MAX) as i32, 0), 2);
        assert_eq!(caption_button_count((SYS_MENU | MIN | MAX) as i32, 0), 3);
    }

    #[test]
    fn the_help_button_only_appears_without_minimise_and_maximise() {
        assert_eq!(caption_button_count(SYS_MENU as i32, HELP as i32), 2);
        assert_eq!(
            caption_button_count((SYS_MENU | MIN) as i32, HELP as i32),
            2
        );
        assert_eq!(
            caption_button_count((SYS_MENU | MIN | MAX) as i32, HELP as i32),
            3
        );
    }

    /// A caption band at `top` that is `height` tall and ends at `right`, on a
    /// window spanning `window_left..window_right`.
    fn frame(
        top: i32,
        height: i32,
        right: i32,
        window_left: i32,
        window_right: i32,
        button_count: i32,
        button_width: i32,
    ) -> CaptionFrame {
        CaptionFrame {
            top,
            height,
            right,
            window_left,
            window_right,
            button_count,
            button_width,
        }
    }

    #[test]
    fn the_pin_sits_left_of_the_caption_buttons() {
        // 96 DPI, three 22 px buttons, a 24 px pin in a 29 px bar: gap 7 px.
        assert_eq!(
            place_pin(frame(200, 29, 1000, 0, 1000, 3, 22), 24, 96),
            (1000 - 66 - 7 - 24, 202, 24)
        );
    }

    #[test]
    fn a_pin_taller_than_the_bar_bleeds_downwards_only() {
        // Centring a 48 px pin in a 29 px bar would put it above the window, so
        // it is pushed back down to the bar's top and overhangs the client.
        assert_eq!(
            place_pin(frame(200, 29, 1000, 0, 1000, 3, 22), 48, 96),
            (1000 - 66 - 7 - 48, 200, 48)
        );
    }

    #[test]
    fn a_narrow_window_pulls_the_pin_left_of_the_buttons() {
        assert_eq!(
            place_pin(frame(200, 29, 150, 0, 150, 3, 22), 48, 96),
            (150 - 66 - 7 - 48, 200, 48)
        );
    }

    #[test]
    fn a_window_narrower_than_the_pin_shrinks_it_before_it_covers_the_buttons() {
        // 100 px window, 66 px of buttons, 7 px gap and a 2 px margin leave
        // 25 px for the pin.
        assert_eq!(
            place_pin(frame(200, 29, 100, 0, 100, 3, 22), 48, 96),
            (2, 202, 25)
        );
    }

    #[test]
    fn a_window_narrower_than_its_own_buttons_keeps_a_minimum_pin() {
        assert_eq!(
            place_pin(frame(200, 29, 20, 0, 20, 3, 22), 48, 96),
            (2, 210, 8)
        );
    }

    #[test]
    fn the_pin_metrics_scale_with_the_display_dpi() {
        // At 144 DPI the buttons are 46 px wide and a 24 DIP pin is 36 px.
        assert_eq!(
            place_pin(frame(200, 29, 1000, 0, 1000, 3, 46), 48, 144),
            (1000 - 138 - 7 - 48, 200, 48)
        );
    }

    #[test]
    fn the_configured_size_is_converted_from_dips() {
        assert_eq!(size_for_dip(16, 96), 16);
        assert_eq!(size_for_dip(24, 96), 24);
        assert_eq!(size_for_dip(32, 96), 32);
        assert_eq!(size_for_dip(16, 144), 24);
        assert_eq!(size_for_dip(24, 144), 36);
        assert_eq!(size_for_dip(32, 144), 48);
    }
}
