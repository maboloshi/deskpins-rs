//! Small Win32 dialog toolkit shared by the Options and About dialogs.
//!
//! Dialogs are created from an in-memory `DLGTEMPLATE` (no .rc dependency)
//! and populated with native controls at runtime.  Layout coordinates are
//! expressed in 96-DPI pixels and scaled per monitor, and a font is created
//! for the dialog's DPI.  The modal loop is ours so that it can call
//! `IsDialogMessage`, which provides Tab/Enter/Esc/mnemonic handling.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER, DT_SINGLELINE,
    DT_VCENTER, DeleteObject, DrawFocusRect, DrawTextW, FW_NORMAL, FillRect, GetMonitorInfoW,
    HBRUSH, HDC, HFONT, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_HOTKEY_CLASS, ICC_LINK_CLASS, ICC_STANDARD_CLASSES, ICC_TAB_CLASSES, ICC_UPDOWN_CLASS,
    INITCOMMONCONTROLSEX, INITCOMMONCONTROLSEX_ICC, InitCommonControlsEx, ODS_DISABLED, ODS_FOCUS,
    ODS_SELECTED,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateDialogIndirectParamW, CreateWindowExW, DLGPROC, DLGTEMPLATE, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, IsDialogMessageW, IsWindow,
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MSG, MessageBoxW,
    PostQuitMessage, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_LONG_PTR_INDEX, WINDOW_STYLE,
    WM_GETFONT, WM_SETFONT,
};
use windows::core::PCWSTR;

use crate::theme::{Palette, rgb};

pub const IDOK: i32 = 1;
pub const IDCANCEL: i32 = 2;

/// `DWLP_USER` on 64-bit Windows (value after DWLP_DLGPROC).
const DWLP_USER: i32 = if std::mem::size_of::<usize>() == 8 {
    16
} else {
    12
};

// --- Dialog window styles (raw values from winuser.h) ---

pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_TABSTOP: u32 = 0x0001_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;

pub const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;
pub const WS_EX_CONTROLPARENT: u32 = 0x0001_0000;

pub const DS_MODALFRAME: u32 = 0x0000_0080;
pub const DS_SETFONT: u32 = 0x0000_0040;

pub const BS_AUTOCHECKBOX: u32 = 0x0000_0003;
pub const BS_GROUPBOX: u32 = 0x0000_0007;
pub const BS_OWNERDRAW: u32 = 0x0000_000B;

pub const SS_LEFT: u32 = 0x0000_0000;
pub const SS_ICON: u32 = 0x0000_0003;
pub const SS_SUNKEN: u32 = 0x0000_1000;
pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;

pub const ES_NUMBER: u32 = 0x0000_2000;
pub const ES_AUTOHSCROLL: u32 = 0x0000_0080;
pub const CBS_DROPDOWNLIST: u32 = 0x0000_0003;

pub const UDS_SETBUDDYINT: u32 = 0x0000_0002;
pub const UDS_ARROWKEYS: u32 = 0x0000_0020;

pub const TCS_HOTTRACK: u32 = 0x0000_0040;
pub const TCS_FIXEDWIDTH: u32 = 0x0000_0400;
pub const TCS_OWNERDRAWFIXED: u32 = 0x0000_2000;

// --- Dialog template ---

/// In-memory `DLGTEMPLATE` with `DS_SETFONT` and no controls.
pub struct DialogTemplate {
    bytes: Vec<u8>,
}

impl DialogTemplate {
    pub fn new(style: u32, ex_style: u32, cx: i16, cy: i16) -> Self {
        let mut bytes = Vec::with_capacity(64);
        bytes.extend_from_slice(&style.to_le_bytes());
        bytes.extend_from_slice(&ex_style.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes()); // cdit
        bytes.extend_from_slice(&0i16.to_le_bytes()); // x
        bytes.extend_from_slice(&0i16.to_le_bytes()); // y
        bytes.extend_from_slice(&cx.to_le_bytes());
        bytes.extend_from_slice(&cy.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes()); // menu
        bytes.extend_from_slice(&0u16.to_le_bytes()); // window class
        bytes.extend_from_slice(&0u16.to_le_bytes()); // title
        // DS_SETFONT payload
        bytes.extend_from_slice(&9u16.to_le_bytes()); // point size
        bytes.extend_from_slice(&400u16.to_le_bytes()); // weight
        bytes.push(0); // italic
        bytes.push(1); // DEFAULT_CHARSET
        for unit in "Segoe UI".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes.extend_from_slice(&0u16.to_le_bytes());
        Self { bytes }
    }

    fn as_ptr(&self) -> *const DLGTEMPLATE {
        self.bytes.as_ptr().cast()
    }
}

// --- Dialog lifecycle ---

pub fn init_common_controls() {
    let flags = ICC_STANDARD_CLASSES.0
        | ICC_TAB_CLASSES.0
        | ICC_UPDOWN_CLASS.0
        | ICC_HOTKEY_CLASS.0
        | ICC_LINK_CLASS.0;
    let data = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: INITCOMMONCONTROLSEX_ICC(flags),
    };
    unsafe {
        let _ = InitCommonControlsEx(&data);
    }
}

/// Create a hidden dialog. The window procedure is expected to build its
/// controls in `WM_INITDIALOG` using the `state` pointer.
pub fn create_dialog(
    template: &DialogTemplate,
    owner: HWND,
    proc: DLGPROC,
    state: *mut c_void,
) -> Option<HWND> {
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    unsafe {
        CreateDialogIndirectParamW(
            instance,
            template.as_ptr(),
            owner,
            proc,
            LPARAM(state as isize),
        )
        .ok()
        .filter(|hwnd| !hwnd.is_invalid())
    }
}

/// Modal message loop for a modeless dialog. Returns `false` when the
/// application received `WM_QUIT`.
pub fn run_modal_loop(dlg: HWND) -> bool {
    let mut msg = MSG::default();
    loop {
        if unsafe { !IsWindow(dlg).as_bool() } {
            return true;
        }
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 == 0 {
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            return false;
        }
        if ret.0 < 0 {
            return false;
        }
        if !unsafe { IsDialogMessageW(dlg, &msg) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

pub fn set_state(hwnd: HWND, state: *mut c_void) {
    unsafe {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_USER), state as isize);
    }
}

pub fn state_ptr<T>(hwnd: HWND) -> *mut T {
    unsafe { GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_USER)) as *mut T }
}

// --- DPI helpers ---

/// Scale a 96-DPI pixel value for the given DPI.
pub fn scale(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

/// DPI of the monitor under the cursor (fallback: system DPI).
pub fn cursor_monitor_dpi() -> u32 {
    let mut pt = POINT::default();
    let mut x = 0u32;
    let mut y = 0u32;
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok() {
                return x.max(96);
            }
        }
        GetDpiForSystem().max(96)
    }
}

pub fn create_ui_font(dpi: u32, bold: bool) -> HFONT {
    let height = -((9 * dpi as i32 + 36) / 72);
    let weight = if bold { 700 } else { FW_NORMAL.0 as i32 };
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            0,
            0,
            CLEARTYPE_QUALITY.0 as u32,
            0,
            windows::core::w!("Segoe UI"),
        )
    }
}

pub fn destroy_font(font: HFONT) {
    if !font.is_invalid() {
        unsafe {
            let _ = DeleteObject(font);
        }
    }
}

pub fn set_font(control: HWND, font: HFONT) {
    if !control.is_invalid() && !font.is_invalid() {
        unsafe {
            SendMessageW(control, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        }
    }
}

/// Size the dialog for a client area of `client_w` x `client_h` at 96 DPI,
/// then center it on the work area of the monitor under the cursor.
pub fn center_dialog(hwnd: HWND, client_w: i32, client_h: i32, style: u32, ex_style: u32) {
    let dpi = cursor_monitor_dpi();
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(client_w, dpi),
        bottom: scale(client_h, dpi),
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(
            &mut rect,
            WINDOW_STYLE(style),
            false,
            WINDOW_EX_STYLE(ex_style),
            dpi,
        );
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;

    let mut pt = POINT::default();
    let mut monitor_rect = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                monitor_rect = info.rcWork;
            }
        }
        let x = monitor_rect.left + ((monitor_rect.right - monitor_rect.left) - width) / 2;
        let y = monitor_rect.top + ((monitor_rect.bottom - monitor_rect.top) - height) / 2;
        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn resize_for_dpi(hwnd: HWND, suggested: RECT) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            suggested.left,
            suggested.top,
            suggested.right - suggested.left,
            suggested.bottom - suggested.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

// --- Controls ---

pub struct ChildSpec {
    pub class: PCWSTR,
    pub text: String,
    pub style: u32,
    pub ex_style: u32,
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub fn create_child(parent: HWND, spec: &ChildSpec, font: HFONT) -> HWND {
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
    let text = wide(&spec.text);
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(spec.ex_style),
            spec.class,
            PCWSTR::from_raw(text.as_ptr()),
            WINDOW_STYLE(WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | spec.style),
            spec.x,
            spec.y,
            spec.width,
            spec.height,
            parent,
            windows::Win32::UI::WindowsAndMessaging::HMENU(spec.id as isize as *mut c_void),
            instance,
            None,
        )
    };
    match hwnd {
        Ok(hwnd) if !hwnd.is_invalid() => {
            set_font(hwnd, font);
            hwnd
        }
        _ => HWND::default(),
    }
}

pub fn place(control: HWND, x: i32, y: i32, width: i32, height: i32) {
    if control.is_invalid() {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            control,
            HWND::default(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn set_text(control: HWND, text: &str) {
    if control.is_invalid() {
        return;
    }
    let text = wide(text);
    unsafe {
        let _ = SetWindowTextW(control, PCWSTR::from_raw(text.as_ptr()));
    }
}

pub fn window_text(control: HWND) -> String {
    if control.is_invalid() {
        return String::new();
    }
    let mut buf = [0u16; 512];
    let len = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(control, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

pub fn show(control: HWND, visible: bool) {
    if control.is_invalid() {
        return;
    }
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
            control,
            if visible {
                windows::Win32::UI::WindowsAndMessaging::SW_SHOW
            } else {
                windows::Win32::UI::WindowsAndMessaging::SW_HIDE
            },
        );
    }
}

pub fn close(hwnd: HWND) {
    if !hwnd.is_invalid() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

// --- Text / message helpers ---

/// Insert an `&` before `preferred` (case-insensitive).  If the text has no
/// Latin letter to use (the usual case for Chinese), append the customary
/// `(&X)` accelerator so the mnemonic stays reachable from a Latin keyboard.
pub fn with_mnemonic(text: &str, preferred: char) -> String {
    for (byte_idx, ch) in text.char_indices() {
        if ch.eq_ignore_ascii_case(&preferred) {
            let mut out = text.to_string();
            out.insert(byte_idx, '&');
            return out;
        }
    }
    format!("{text}(&{})", preferred.to_ascii_uppercase())
}

pub fn message_box(owner: HWND, text: &str, is_error: bool) {
    let text = wide(text);
    let title = wide(&crate::lang::get("app_name"));
    let icon = if is_error {
        MB_ICONERROR
    } else {
        MB_ICONINFORMATION
    };
    unsafe {
        MessageBoxW(
            owner,
            PCWSTR::from_raw(text.as_ptr()),
            PCWSTR::from_raw(title.as_ptr()),
            icon | MB_OK | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

/// Selects the font of `control` into `hdc` for the lifetime of the guard.
///
/// Owner-drawn items draw with the DC's default font unless the control's
/// own font is selected, which shows up as text that is too small at
/// non-96 DPI.
pub struct ControlFont(Option<(HDC, HGDIOBJ)>);

impl ControlFont {
    pub fn select(control: HWND, hdc: HDC) -> Self {
        let font =
            unsafe { SendMessageW(control, WM_GETFONT, WPARAM(0), LPARAM(0)) }.0 as *mut c_void;
        if font.is_null() {
            return Self(None);
        }
        let previous = unsafe { SelectObject(hdc, HGDIOBJ(font)) };
        if previous.is_invalid() {
            return Self(None);
        }
        Self(Some((hdc, previous)))
    }
}

impl Drop for ControlFont {
    fn drop(&mut self) {
        if let Some((hdc, previous)) = self.0 {
            unsafe {
                let _ = SelectObject(hdc, previous);
            }
        }
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Fill a rectangle with a solid colour.
pub fn fill_solid(hdc: HDC, rect: &RECT, color: u32) {
    unsafe {
        let brush: HBRUSH = CreateSolidBrush(windows::Win32::Foundation::COLORREF(color));
        if !brush.is_invalid() {
            FillRect(hdc, rect, brush);
            let _ = DeleteObject(brush);
        }
    }
}

/// Owner-drawn push button used in both dialogs.
pub fn draw_push_button(
    hdc: HDC,
    control: HWND,
    rect: &RECT,
    text: &str,
    item_state: u32,
    palette: &Palette,
) {
    let _font = ControlFont::select(control, hdc);
    let focused = item_state & ODS_FOCUS.0 != 0;
    let selected = item_state & ODS_SELECTED.0 != 0;
    let disabled = item_state & ODS_DISABLED.0 != 0;

    let mut background = palette.button_bg;
    if disabled {
        background = palette.window_bg;
    } else if selected {
        background = if palette.dark {
            rgb(70, 70, 70)
        } else {
            rgb(220, 220, 220)
        };
    }
    fill_solid(hdc, rect, background);

    let border = if palette.dark {
        rgb(110, 110, 110)
    } else {
        rgb(173, 173, 173)
    };
    let mut line = *rect;
    line.bottom = line.top + 1;
    fill_solid(hdc, &line, border);
    line = *rect;
    line.top = line.bottom - 1;
    fill_solid(hdc, &line, border);
    line = *rect;
    line.right = line.left + 1;
    fill_solid(hdc, &line, border);
    line = *rect;
    line.left = line.right - 1;
    fill_solid(hdc, &line, border);

    let text_color = if disabled {
        if palette.dark {
            rgb(120, 120, 120)
        } else {
            rgb(150, 150, 150)
        }
    } else {
        palette.text
    };
    let mut text_wide = wide(text);
    let text_len = text_wide.len().saturating_sub(1);
    let mut text_rect = *rect;
    text_rect.left += 4;
    text_rect.right -= 4;
    unsafe {
        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(text_color));
        SetBkMode(hdc, TRANSPARENT);
        let _ = DrawTextW(
            hdc,
            &mut text_wide[..text_len],
            &mut text_rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        if focused {
            let mut focus = *rect;
            focus.left += 4;
            focus.top += 4;
            focus.right -= 4;
            focus.bottom -= 4;
            let _ = DrawFocusRect(hdc, &focus);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_rounds_to_nearest_pixel() {
        assert_eq!(scale(10, 96), 10);
        assert_eq!(scale(10, 144), 15);
        assert_eq!(scale(133, 144), 200);
        assert_eq!(scale(1, 96), 1);
    }

    #[test]
    fn mnemonic_is_added_to_interactive_labels() {
        assert_eq!(with_mnemonic("Run on startup", 'R'), "&Run on startup");
        assert_eq!(with_mnemonic("Change…", 'C'), "&Change…");
        assert_eq!(with_mnemonic("确定", 'O'), "确定(&O)");
        assert_eq!(
            with_mnemonic("双击托盘图标进入钉窗模式", 'D'),
            "双击托盘图标进入钉窗模式(&D)"
        );
    }
}
