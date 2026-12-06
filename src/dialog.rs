//! Small Win32 dialog toolkit shared by the Options and About dialogs.
//!
//! Dialogs are created from an in-memory `DLGTEMPLATE` (no .rc dependency)
//! and populated with native controls at runtime.  Layout coordinates are
//! expressed in 96-DPI pixels and scaled per monitor, and a font is created
//! for the dialog's DPI.  The modal loop is ours so that it can call
//! `IsDialogMessage`, which provides Tab/Enter/Esc/mnemonic handling.

use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DRAW_TEXT_FORMAT,
    DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawFocusRect, DrawTextW, FW_NORMAL,
    FillRect, GetDC, GetMonitorInfoW, GetTextFaceW, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PS_SOLID, ReleaseDC, RoundRect,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ICC_HOTKEY_CLASS, ICC_LINK_CLASS, ICC_LISTVIEW_CLASSES, ICC_STANDARD_CLASSES,
    ICC_TAB_CLASSES, ICC_UPDOWN_CLASS, INITCOMMONCONTROLSEX, INITCOMMONCONTROLSEX_ICC,
    InitCommonControlsEx, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateDialogIndirectParamW, CreateWindowExW, DLGPROC, DLGTEMPLATE,
    DestroyWindow, DispatchMessageW, GWLP_USERDATA, GWLP_WNDPROC, GetClientRect, GetCursorPos,
    GetDlgCtrlID, GetMessageW, GetParent, GetWindowLongPtrW, IsDialogMessageW, IsWindow,
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MSG, MessageBoxW,
    PostQuitMessage, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, TranslateMessage, WINDOW_EX_STYLE,
    WINDOW_LONG_PTR_INDEX, WINDOW_STYLE, WM_CLOSE, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_GETFONT, WM_SETFONT, WNDPROC,
};
use windows::core::PCWSTR;

use crate::theme::{self, Brushes, Metrics, Palette};

pub const IDOK: i32 = 1;
pub const IDCANCEL: i32 = 2;

const DM_GETDEFID: u32 = 0x0400;
const DC_HASDEFID: u32 = 0x534B;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CTLCOLORDLG: u32 = 0x0136;
const WM_CTLCOLORSCROLLBAR: u32 = 0x0137;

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
        | ICC_LINK_CLASS.0
        | ICC_LISTVIEW_CLASSES.0;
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

/// Shape of the modal dialogs the application shows on top of a parent: a
/// fixed-size popup with a caption, a system menu and a font, centered on the
/// monitor under the cursor.
pub struct ModalSpec {
    pub style: u32,
    pub ex_style: u32,
    /// Dialog size in dialog units.
    pub template: (i16, i16),
    /// Client size in 96-DPI pixels, used to center the dialog.
    pub client: (i32, i32),
    /// Disable the parent while the dialog is open and hand it back the
    /// foreground afterwards.
    pub disables_parent: bool,
}

impl ModalSpec {
    pub fn new(template: (i16, i16), client: (i32, i32)) -> Self {
        Self {
            style: WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME,
            ex_style: WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            template,
            client,
            disables_parent: false,
        }
    }

    /// Take the parent out of the picture while the dialog is open, so it
    /// cannot be activated behind it.
    pub fn owning_parent(mut self) -> Self {
        self.disables_parent = true;
        self
    }
}

/// Create and run a modal dialog around `state`.
///
/// The dialog is created from `spec` (its window procedure builds the controls
/// in `WM_INITDIALOG`), `prepare` shows it, and the modal loop runs until it
/// closes.  The state comes back with the dialog's outcome: `None` when the
/// dialog could not be created (the error has been reported), otherwise
/// whether the application is still running and the state the caller reads its
/// result from.
pub fn run_modal_dialog<T>(
    parent: HWND,
    spec: &ModalSpec,
    proc: DLGPROC,
    state: Box<T>,
    prepare: impl FnOnce(&mut T, HWND),
) -> Option<(bool, Box<T>)> {
    let template = DialogTemplate::new(
        spec.style | DS_SETFONT,
        spec.ex_style,
        spec.template.0,
        spec.template.1,
    );
    let state_ptr = Box::into_raw(state);
    let Some(dlg) = create_dialog(&template, parent, proc, state_ptr as *mut c_void) else {
        unsafe {
            drop(Box::from_raw(state_ptr));
        }
        message_box(parent, &crate::lang::get("err_wnd_class"), true);
        return None;
    };

    center_dialog(dlg, spec.client.0, spec.client.1, spec.style, spec.ex_style);

    unsafe {
        if spec.disables_parent {
            let _ = EnableWindow(parent, false);
        }
        prepare(&mut *state_ptr, dlg);
    }

    let quit = run_modal_loop(dlg);
    close(dlg);
    unsafe {
        if spec.disables_parent {
            let _ = EnableWindow(parent, true);
            // Closing the child would otherwise hand the foreground back to
            // whatever window was active before it opened (a browser, say),
            // leaving the parent behind that window.
            let _ = SetForegroundWindow(parent);
        }
    }

    Some((quit, unsafe { Box::from_raw(state_ptr) }))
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

/// Font for combo boxes and their dropdown lists.
///
/// GDI links `Segoe UI` to a CJK face for the text the dialog manager draws,
/// but a combo box's list box paints through its own DC and falls back to the
/// legacy bitmap font (`SimSun` on a Chinese system).  Asking for the CJK UI
/// face directly keeps the list items in the same face as the rest of the
/// dialog; the face is only requested when the system actually has it.
pub fn create_combo_font(dpi: u32) -> HFONT {
    let height = -((9 * dpi as i32 + 36) / 72);
    unsafe {
        let font = create_face_font(
            height,
            FW_NORMAL.0 as i32,
            windows::core::w!("Microsoft YaHei UI"),
        );
        if face_name(font).is_some_and(|name| name.eq_ignore_ascii_case("Microsoft YaHei UI")) {
            return font;
        }
        destroy_font(font);
        create_face_font(height, FW_NORMAL.0 as i32, windows::core::w!("Segoe UI"))
    }
}

/// Font for the control glyphs (chevrons) drawn by the dialog painters.
pub fn create_icon_font(dpi: u32) -> HFONT {
    let height = -scale(8, dpi).max(8);
    let font = unsafe {
        create_face_font(
            height,
            FW_NORMAL.0 as i32,
            windows::core::w!("Segoe MDL2 Assets"),
        )
    };
    if face_name(font).is_some_and(|name| name.eq_ignore_ascii_case("Segoe MDL2 Assets")) {
        font
    } else {
        destroy_font(font);
        HFONT::default()
    }
}

unsafe fn create_face_font(height: i32, weight: i32, face: PCWSTR) -> HFONT {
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
            face,
        )
    }
}

/// Resolve the face GDI actually picked for a font, so a missing family can be
/// detected instead of rendering in whatever the font mapper substituted.
fn face_name(font: HFONT) -> Option<String> {
    if font.is_invalid() {
        return None;
    }
    unsafe {
        let dc = GetDC(HWND::default());
        if dc.is_invalid() {
            return None;
        }
        let previous = SelectObject(dc, HGDIOBJ(font.0));
        let mut buffer = [0u16; 64];
        let len = GetTextFaceW(dc, Some(&mut buffer));
        let _ = SelectObject(dc, previous);
        let _ = ReleaseDC(HWND::default(), dc);
        (len > 1).then(|| String::from_utf16_lossy(&buffer[..(len as usize - 1).min(buffer.len())]))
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

// --- Dialog chrome ---

/// Fonts, brushes and theme state every dialog keeps.
///
/// The dialogs follow the same recipe: create the UI fonts for their DPI,
/// hand the regular one to each control, apply the window and control
/// themes, and hand out the palette brushes from `WM_CTLCOLOR*`.  That state
/// lives here so a new dialog starts from the same chrome instead of
/// copying the steps; the dialog itself keeps its controls and behaviour.
pub struct DialogHost {
    pub dlg: HWND,
    pub dpi: u32,
    pub font: HFONT,
    pub bold_font: HFONT,
    pub brushes: Brushes,
}

impl DialogHost {
    /// A host that owns nothing yet: no dialog handle and no fonts.  A dialog
    /// builds it before its window exists, and `attach` creates the fonts once
    /// the window and its DPI are known, instead of creating them twice.
    pub fn placeholder() -> Self {
        Self {
            dlg: HWND::default(),
            dpi: 96,
            font: HFONT::default(),
            bold_font: HFONT::default(),
            brushes: Brushes::new(Palette::current()),
        }
    }

    /// Bind the host to its dialog and create the fonts for its DPI, before
    /// any control exists.
    pub fn attach(&mut self, dlg: HWND, dpi: u32) {
        self.dlg = dlg;
        self.set_dpi(dpi, &[]);
    }

    /// Recreate the fonts at `dpi` and hand the regular one to `controls`.
    ///
    /// Returns whether anything changed, so a dialog can skip its layout when
    /// the DPI stayed the same and the fonts are already there.
    pub fn set_dpi(&mut self, dpi: u32, controls: &[HWND]) -> bool {
        let dpi = dpi.max(96);
        if dpi == self.dpi && !self.font.is_invalid() {
            return false;
        }
        self.dpi = dpi;
        let old = (self.font, self.bold_font);
        self.font = create_ui_font(self.dpi, false);
        self.bold_font = create_ui_font(self.dpi, true);
        for control in controls {
            set_font(*control, self.font);
        }
        destroy_font(old.0);
        destroy_font(old.1);
        true
    }

    /// Apply the window and control themes and repaint the dialog.
    pub fn apply_theme(&self, controls: &[HWND]) {
        theme::apply_window_theme(self.dlg, self.brushes.palette.dark);
        for control in controls {
            theme::apply_control_theme(*control, self.brushes.palette.dark);
            unsafe {
                let _ = InvalidateRect(*control, None, true);
            }
        }
        unsafe {
            let _ = InvalidateRect(self.dlg, None, true);
        }
    }

    /// Follow a live light/dark switch.
    pub fn refresh_theme(&mut self, controls: &[HWND]) {
        self.brushes.recreate(Palette::current());
        self.apply_theme(controls);
    }

    /// Paint the text colours of a `WM_CTLCOLOR*` request and return the
    /// background brush the control should use.
    pub fn ctl_color(&self, hdc: HDC, background: u32, brush: HBRUSH) -> isize {
        unsafe {
            SetTextColor(hdc, COLORREF(self.brushes.palette.text));
            SetBkColor(hdc, COLORREF(background));
        }
        brush.0 as isize
    }

    /// `WM_CTLCOLORSTATIC` for a label on the dialog background.
    pub fn ctl_color_static(&self, hdc: HDC) -> isize {
        self.ctl_color(hdc, self.brushes.palette.window_bg, self.brushes.window())
    }

    /// `WM_CTLCOLORBTN` for the buttons the dialog hosts: push buttons sit on
    /// the button colour, the group boxes and check boxes on the dialog
    /// background.
    pub fn ctl_color_button(&self, hdc: HDC, is_push: bool) -> isize {
        if is_push {
            self.ctl_color(hdc, self.brushes.palette.button_bg, self.brushes.button())
        } else {
            self.ctl_color_static(hdc)
        }
    }

    /// Fill the dialog background for `WM_ERASEBKGND`.
    pub fn erase_background(&self, hdc: HDC) -> isize {
        let mut rect = RECT::default();
        if unsafe { GetClientRect(self.dlg, &mut rect) }.is_ok() {
            unsafe { FillRect(hdc, &rect, self.brushes.window()) };
        }
        1
    }

    /// Handle the messages every dialog answers the same way, so its window
    /// procedure only has to deal with what is specific to it.
    pub fn handle(&self, msg: u32, wparam: WPARAM, _lparam: LPARAM) -> Option<isize> {
        let hdc = HDC(wparam.0 as *mut c_void);
        match msg {
            WM_CTLCOLORDLG => {
                Some(self.ctl_color(hdc, self.brushes.palette.window_bg, self.brushes.window()))
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSCROLLBAR => {
                Some(self.ctl_color(hdc, self.brushes.palette.control_bg, self.brushes.control()))
            }
            WM_CTLCOLORSTATIC => Some(self.ctl_color_static(hdc)),
            WM_ERASEBKGND => Some(self.erase_background(hdc)),
            WM_CLOSE => {
                close(self.dlg);
                Some(0)
            }
            WM_DESTROY => Some(0),
            _ => None,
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

/// Creates the child controls of a dialog, scaling their 96-DPI rectangles for
/// the dialog's DPI.  Each dialog otherwise repeats the same closure around
/// [`create_child`].
pub struct Children {
    parent: HWND,
    font: HFONT,
    dpi: u32,
}

impl Children {
    pub fn new(parent: HWND, font: HFONT, dpi: u32) -> Self {
        Self { parent, font, dpi }
    }

    /// Create one child at a 96-DPI `(x, y, width, height)` rectangle.
    pub fn create(
        &self,
        class: PCWSTR,
        text: &str,
        style: u32,
        id: i32,
        rect: (i32, i32, i32, i32),
    ) -> HWND {
        let (x, y, width, height) = rect;
        create_child(
            self.parent,
            &ChildSpec {
                class,
                text: text.to_string(),
                style,
                ex_style: 0,
                id,
                x: scale(x, self.dpi),
                y: scale(y, self.dpi),
                width: scale(width, self.dpi),
                height: scale(height, self.dpi),
            },
            self.font,
        )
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

/// Draw one line of `text` with the font already selected into `hdc`.
fn draw_text(hdc: HDC, rect: &mut RECT, text: &str, format: DRAW_TEXT_FORMAT, color: u32) {
    let mut wide = wide(text);
    let len = wide.len().saturating_sub(1);
    unsafe {
        SetTextColor(hdc, COLORREF(color));
        SetBkMode(hdc, TRANSPARENT);
        let _ = DrawTextW(hdc, &mut wide[..len], rect, format);
    }
}

/// Draw one line of `text` with `control`'s own font.
///
/// An owner-drawn control paints through a DC that still carries the system
/// font, so its font has to be selected first; the wide string's terminator
/// has to be trimmed as well.  This does both, plus the transparent background
/// and the text colour every painter wants.
pub fn draw_text_in(
    control: HWND,
    hdc: HDC,
    rect: &mut RECT,
    text: &str,
    format: DRAW_TEXT_FORMAT,
    color: u32,
) {
    let _font = ControlFont::select(control, hdc);
    draw_text(hdc, rect, text, format, color);
}

/// Draw one line of `text` with an explicit font, for glyphs that use the icon
/// face instead of the control's text font.
pub fn draw_text_with_font(
    font: HFONT,
    hdc: HDC,
    rect: &mut RECT,
    text: &str,
    format: DRAW_TEXT_FORMAT,
    color: u32,
) {
    let previous = if font.is_invalid() {
        None
    } else {
        Some(unsafe { SelectObject(hdc, HGDIOBJ(font.0)) })
    };
    draw_text(hdc, rect, text, format, color);
    if let Some(previous) = previous {
        unsafe {
            let _ = SelectObject(hdc, previous);
        }
    }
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

/// Fill a rounded rectangle and draw its 1px border.
///
/// `diameter` is the corner diameter in device pixels, so callers scale a
/// 96-DPI value with [`scale`] first.
pub fn fill_round_rect(hdc: HDC, rect: &RECT, diameter: i32, fill: u32, border: u32) {
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return;
    }
    unsafe {
        let brush = CreateSolidBrush(COLORREF(fill));
        let pen = CreatePen(PS_SOLID, 1, COLORREF(border));
        let old_brush = SelectObject(hdc, HGDIOBJ(brush.0));
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = RoundRect(
            hdc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            diameter.max(0),
            diameter.max(0),
        );
        let _ = SelectObject(hdc, old_pen);
        let _ = SelectObject(hdc, old_brush);
        let _ = DeleteObject(pen);
        let _ = DeleteObject(brush);
    }
}

/// Whether `control` is the dialog's current default button.
///
/// The button style cannot be used: `BS_OWNERDRAW` (0x0B) already has the
/// `BS_DEFPUSHBUTTON` bit set, so every owner-drawn button would look
/// "default".  Ask the dialog for its default id instead.
fn is_default_button(control: HWND) -> bool {
    unsafe {
        let parent = GetParent(control).unwrap_or_default();
        if parent.is_invalid() {
            return false;
        }
        let result = SendMessageW(parent, DM_GETDEFID, WPARAM(0), LPARAM(0)).0 as u32;
        result >> 16 == DC_HASDEFID && (result & 0xFFFF) as i32 == GetDlgCtrlID(control)
    }
}

type ButtonProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// Track mouse hover on an owner-drawn button so it can repaint on enter/leave.
///
/// The original window procedure lives in `GWLP_USERDATA` with bit 0 reserved
/// for the hover flag; window procedures are at least 4-byte aligned, so the
/// bit is free.
pub fn install_button_hover(hwnd: HWND) {
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        let previous =
            SetWindowLongPtrW(hwnd, GWLP_WNDPROC, button_hover_proc as *const () as isize);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, previous & !1);
    }
}

pub fn is_button_hovered(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) & 1) != 0 }
}

unsafe extern "system" fn button_hover_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    let previous: WNDPROC = if raw & !1 == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, ButtonProc>((raw & !1) as usize) })
    };

    match msg {
        WM_MOUSEMOVE if raw & 1 == 0 => unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw | 1);
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut track);
            let _ = InvalidateRect(hwnd, None, false);
        },
        WM_MOUSELEAVE if raw & 1 != 0 => unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw & !1);
            let _ = InvalidateRect(hwnd, None, false);
        },
        _ => {}
    }
    unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) }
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
    let focused = item_state & ODS_FOCUS.0 != 0;
    let selected = item_state & ODS_SELECTED.0 != 0;
    let disabled = item_state & ODS_DISABLED.0 != 0;
    let dpi = unsafe { GetDpiForWindow(control).max(96) };
    let default = !disabled && is_default_button(control);
    let hovered = !disabled && !selected && is_button_hovered(control);

    let (background, border, text_color) = if disabled {
        (palette.window_bg, palette.border, palette.disabled_text)
    } else if default {
        let fill = if selected {
            palette.accent_pressed
        } else {
            palette.accent
        };
        (fill, fill, palette.accent_text)
    } else if selected {
        (palette.button_pressed, palette.border, palette.text)
    } else if hovered {
        (palette.button_hover, palette.border, palette.text)
    } else {
        (palette.button_bg, palette.border, palette.text)
    };

    // Clear the corners outside the rounded border with the dialog background.
    fill_solid(hdc, rect, palette.window_bg);
    fill_round_rect(hdc, rect, scale(Metrics::CORNER, dpi), background, border);

    let mut text_rect = *rect;
    text_rect.left += scale(Metrics::BUTTON_TEXT_PAD, dpi);
    text_rect.right -= scale(Metrics::BUTTON_TEXT_PAD, dpi);
    draw_text_in(
        control,
        hdc,
        &mut text_rect,
        text,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        text_color,
    );
    unsafe {
        if focused {
            let mut focus = *rect;
            let inset = scale(Metrics::FOCUS_INSET, dpi);
            focus.left += inset;
            focus.top += inset;
            focus.right -= inset;
            focus.bottom -= inset;
            let _ = DrawFocusRect(hdc, &focus);
        }
    }
}

/// Paint one owner-drawn push button from its `WM_DRAWITEM` payload.
pub fn draw_push_button_item(item: &DRAWITEMSTRUCT, palette: &Palette) {
    let text = window_text(item.hwndItem);
    draw_push_button(
        item.hDC,
        item.hwndItem,
        &item.rcItem,
        &text,
        item.itemState.0,
        palette,
    );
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
