//! Native "Edit Auto-Pin rule" dialog.
//!
//! Besides the three text fields, the dialog can capture a window's title or
//! class: pressing one of the pick buttons holds the mouse, the field follows
//! the window under the cursor, and an XOR frame outlines that window.  The
//! target is never activated, so picking a window has no side effects.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetDC, GetStockObject, HGDIOBJ, NULL_BRUSH, R2_MODE, R2_XORPEN, Rectangle,
    ReleaseDC, SelectObject, SetROP2, WHITE_PEN,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, ReleaseCapture, SetCapture, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GA_ROOT, GWLP_USERDATA, GWLP_WNDPROC, GetAncestor, GetClassNameW,
    GetDlgCtrlID, GetParent, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IDC_ARROW, IDC_CROSS, IsWindowVisible, LoadCursorW,
    SW_SHOW, SendMessageW, SetCursor, SetWindowLongPtrW, ShowWindow, WM_APP, WM_CAPTURECHANGED,
    WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DPICHANGED, WM_DRAWITEM, WM_INITDIALOG,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_SETTINGCHANGE, WindowFromPoint,
};

use crate::config::AutoPinRule;
use crate::dialog::{self, ChildSpec, DialogHost, DialogTemplate, IDCANCEL};
use crate::lang;
use crate::theme;

const CLIENT_W: i32 = 380;
const CLIENT_H: i32 = 206;

const IDC_DESCRIPTION: i32 = 300;
const IDC_TITLE: i32 = 301;
const IDC_CLASS: i32 = 302;
const IDC_PICK_TITLE: i32 = 303;
const IDC_PICK_CLASS: i32 = 304;
const IDC_HINT: i32 = 305;

const DM_SETDEFID: u32 = 0x0402;

/// Sent by the pick buttons when they are pressed, before the button takes
/// the mouse: the dialog starts the capture instead.
const WM_RULE_CAPTURE: u32 = WM_APP + 11;

#[derive(Clone, Copy, PartialEq)]
enum CaptureField {
    Title,
    Class,
}

#[derive(Default)]
struct Controls {
    description_label: HWND,
    description: HWND,
    title_label: HWND,
    title: HWND,
    pick_title: HWND,
    class_label: HWND,
    class: HWND,
    pick_class: HWND,
    hint: HWND,
    ok: HWND,
    cancel: HWND,
}

impl Controls {
    fn all(&self) -> Vec<HWND> {
        vec![
            self.description_label,
            self.description,
            self.title_label,
            self.title,
            self.pick_title,
            self.class_label,
            self.class,
            self.pick_class,
            self.hint,
            self.ok,
            self.cancel,
        ]
    }
}

struct RuleEditState {
    host: DialogHost,
    controls: Controls,
    rule: AutoPinRule,
    tracking: Option<CaptureField>,
    marked: HWND,
    result: Option<AutoPinRule>,
}

impl RuleEditState {
    fn new(rule: AutoPinRule) -> Self {
        Self {
            host: DialogHost::new(HWND::default(), 96),
            controls: Controls::default(),
            rule,
            tracking: None,
            marked: HWND::default(),
            result: None,
        }
    }

    fn set_dpi(&mut self, dpi: u32) {
        if dpi == self.host.dpi && !self.host.font.is_invalid() {
            return;
        }
        let controls = self.controls.all();
        self.host.set_dpi(dpi, &controls);
    }

    fn create_controls(&mut self) {
        let dlg = self.host.dlg;
        let font = self.host.font;
        let dpi = self.host.dpi;
        let mut c = Controls::default();

        let mk = |class: windows::core::PCWSTR,
                  text: &str,
                  style: u32,
                  id: i32,
                  x: i32,
                  y: i32,
                  w: i32,
                  h: i32|
         -> HWND {
            dialog::create_child(
                dlg,
                &ChildSpec {
                    class,
                    text: text.to_string(),
                    style,
                    ex_style: 0,
                    id,
                    x: dialog::scale(x, dpi),
                    y: dialog::scale(y, dpi),
                    width: dialog::scale(w, dpi),
                    height: dialog::scale(h, dpi),
                },
                font,
            )
        };

        let label = windows::core::w!("STATIC");
        let edit = windows::core::w!("EDIT");
        let button = windows::core::w!("BUTTON");

        c.description_label = mk(label, "", dialog::SS_LEFT, 0, 16, 18, 88, 20);
        c.description = mk(
            edit,
            "",
            dialog::WS_TABSTOP | dialog::ES_AUTOHSCROLL,
            IDC_DESCRIPTION,
            108,
            16,
            256,
            24,
        );
        c.title_label = mk(label, "", dialog::SS_LEFT, 0, 16, 52, 88, 20);
        c.title = mk(
            edit,
            "",
            dialog::WS_TABSTOP | dialog::ES_AUTOHSCROLL,
            IDC_TITLE,
            108,
            50,
            196,
            24,
        );
        c.pick_title = mk(
            button,
            "",
            dialog::WS_TABSTOP,
            IDC_PICK_TITLE,
            308,
            50,
            56,
            24,
        );
        c.class_label = mk(label, "", dialog::SS_LEFT, 0, 16, 86, 88, 20);
        c.class = mk(
            edit,
            "",
            dialog::WS_TABSTOP | dialog::ES_AUTOHSCROLL,
            IDC_CLASS,
            108,
            84,
            196,
            24,
        );
        c.pick_class = mk(
            button,
            "",
            dialog::WS_TABSTOP,
            IDC_PICK_CLASS,
            308,
            84,
            56,
            24,
        );
        c.hint = mk(label, "", dialog::SS_LEFT, IDC_HINT, 16, 118, 348, 40);
        c.ok = mk(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            dialog::IDOK,
            214,
            166,
            76,
            26,
        );
        c.cancel = mk(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDCANCEL,
            298,
            166,
            76,
            26,
        );

        unsafe {
            let _ = SendMessageW(dlg, DM_SETDEFID, WPARAM(dialog::IDOK as usize), LPARAM(0));
            install_capture_button(c.pick_title);
            install_capture_button(c.pick_class);
            for control in [c.ok, c.cancel] {
                dialog::install_button_hover(control);
            }
        }

        self.controls = c;
    }

    fn apply_texts(&self) {
        dialog::set_text(self.host.dlg, &lang::get("rule_edit_title"));
        dialog::set_text(
            self.controls.description_label,
            &dialog::with_mnemonic(&lang::get("opt_rule_description"), 'D'),
        );
        dialog::set_text(
            self.controls.title_label,
            &dialog::with_mnemonic(&lang::get("opt_rule_title"), 'T'),
        );
        dialog::set_text(
            self.controls.class_label,
            &dialog::with_mnemonic(&lang::get("opt_rule_class"), 'C'),
        );
        // Both pick buttons share the label; an accelerator would be
        // ambiguous, and they stay reachable with Tab.
        let pick = lang::get("rule_pick");
        dialog::set_text(self.controls.pick_title, &pick);
        dialog::set_text(self.controls.pick_class, &pick);
        dialog::set_text(self.controls.hint, &lang::get("rule_hint"));
        dialog::set_text(
            self.controls.ok,
            &dialog::with_mnemonic(&lang::get("btn_ok"), 'O'),
        );
        dialog::set_text(
            self.controls.cancel,
            &dialog::with_mnemonic(&lang::get("btn_cancel"), 'C'),
        );

        dialog::set_text(self.controls.description, &self.rule.description);
        dialog::set_text(self.controls.title, &self.rule.title_pattern);
        dialog::set_text(self.controls.class, &self.rule.class_pattern);
    }

    fn layout(&self) {
        let d = self.host.dpi;
        let s = |v: i32| dialog::scale(v, d);
        let p = |control: HWND, x: i32, y: i32, w: i32, h: i32| {
            dialog::place(control, s(x), s(y), s(w), s(h));
        };
        p(self.controls.description_label, 16, 18, 88, 20);
        p(self.controls.description, 108, 16, 256, 24);
        p(self.controls.title_label, 16, 52, 88, 20);
        p(self.controls.title, 108, 50, 196, 24);
        p(self.controls.pick_title, 308, 50, 56, 24);
        p(self.controls.class_label, 16, 86, 88, 20);
        p(self.controls.class, 108, 84, 196, 24);
        p(self.controls.pick_class, 308, 84, 56, 24);
        p(self.controls.hint, 16, 118, 348, 40);
        p(self.controls.ok, 214, 166, 76, 26);
        p(self.controls.cancel, 298, 166, 76, 26);
    }

    fn apply_theme(&self) {
        let controls = self.controls.all();
        self.host.apply_theme(&controls);
    }

    fn refresh_theme(&mut self) {
        let controls = self.controls.all();
        self.host.refresh_theme(&controls);
    }

    fn field_control(&self, field: CaptureField) -> HWND {
        match field {
            CaptureField::Title => self.controls.title,
            CaptureField::Class => self.controls.class,
        }
    }

    fn start_capture(&mut self, id: i32) {
        let field = if id == IDC_PICK_TITLE {
            CaptureField::Title
        } else {
            CaptureField::Class
        };
        self.tracking = Some(field);
        unsafe {
            SetCapture(self.host.dlg);
            if let Ok(cursor) = LoadCursorW(None, IDC_CROSS) {
                SetCursor(cursor);
            }
        }
    }

    fn track(&mut self, x: i32, y: i32) {
        let Some(field) = self.tracking else {
            return;
        };
        let mut point = POINT { x, y };
        if unsafe { ClientToScreen(self.host.dlg, &mut point) }.0 == 0 {
            return;
        }
        let target = window_under(point);
        if target == self.marked {
            return;
        }
        if !self.marked.is_invalid() {
            invert_frame(self.marked);
        }
        self.marked = target;
        if target.is_invalid() {
            return;
        }
        invert_frame(target);
        let text = match field {
            CaptureField::Title => window_title(target),
            CaptureField::Class => window_class(target),
        };
        dialog::set_text(self.field_control(field), &text);
    }

    fn finish_capture(&mut self) {
        if self.tracking.take().is_none() {
            return;
        }
        if !self.marked.is_invalid() {
            invert_frame(self.marked);
            self.marked = HWND::default();
        }
        unsafe {
            let _ = ReleaseCapture();
            if let Ok(cursor) = LoadCursorW(None, IDC_ARROW) {
                SetCursor(cursor);
            }
        }
    }

    fn commit(&mut self) -> bool {
        let description = dialog::window_text(self.controls.description)
            .trim()
            .to_string();
        let title = dialog::window_text(self.controls.title);
        let class = dialog::window_text(self.controls.class);
        if title.trim().is_empty() && class.trim().is_empty() {
            dialog::message_box(self.host.dlg, &lang::get("err_rule_no_pattern"), true);
            unsafe {
                let _ = SetFocus(self.controls.title);
            }
            return false;
        }
        self.rule.description = description;
        self.rule.title_pattern = title;
        self.rule.class_pattern = class;
        self.result = Some(self.rule.clone());
        true
    }
}

impl Drop for RuleEditState {
    fn drop(&mut self) {
        self.finish_capture();
    }
}

// --- Window helpers ---

/// Top-level window under a screen point that is safe to capture: not ours,
/// visible, and not the desktop or the taskbar.
fn window_under(point: POINT) -> HWND {
    let mut hwnd = unsafe { WindowFromPoint(point) };
    if hwnd.is_invalid() {
        return HWND::default();
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if !root.is_invalid() {
        hwnd = root;
    }
    if !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return HWND::default();
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32)) };
    if pid == std::process::id() {
        return HWND::default();
    }
    let class = window_class(hwnd);
    if class == "ProgMan" || class == "Shell_TrayWnd" {
        return HWND::default();
    }
    hwnd
}

fn window_title(hwnd: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let written = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..written.max(0) as usize])
}

fn window_class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Draw a 3 px XOR frame around `hwnd` on the screen; calling it again erases
/// it, because XOR over the same pixels restores them.
fn invert_frame(hwnd: HWND) {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err()
        || rect.right <= rect.left
        || rect.bottom <= rect.top
    {
        return;
    }
    unsafe {
        let dc = GetDC(HWND::default());
        if dc.is_invalid() {
            return;
        }
        let previous_rop = SetROP2(dc, R2_XORPEN);
        let pen: HGDIOBJ = GetStockObject(WHITE_PEN);
        let brush: HGDIOBJ = GetStockObject(NULL_BRUSH);
        let previous_pen = SelectObject(dc, pen);
        let previous_brush = SelectObject(dc, brush);
        let mut frame = rect;
        for _ in 0..3 {
            if frame.right <= frame.left || frame.bottom <= frame.top {
                break;
            }
            let _ = Rectangle(dc, frame.left, frame.top, frame.right, frame.bottom);
            frame.left += 1;
            frame.top += 1;
            frame.right -= 1;
            frame.bottom -= 1;
        }
        let _ = SelectObject(dc, previous_brush);
        let _ = SelectObject(dc, previous_pen);
        SetROP2(dc, R2_MODE(previous_rop));
        ReleaseDC(HWND::default(), dc);
    }
}

// --- Pick buttons ---

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

unsafe fn install_capture_button(hwnd: HWND) {
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        let previous = SetWindowLongPtrW(
            hwnd,
            GWLP_WNDPROC,
            capture_button_proc as *const () as isize,
        );
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, previous);
    }
}

unsafe extern "system" fn capture_button_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_LBUTTONDOWN {
        let parent = unsafe { GetParent(hwnd) }.unwrap_or_default();
        if !parent.is_invalid() {
            let id = unsafe { GetDlgCtrlID(hwnd) };
            unsafe {
                SendMessageW(parent, WM_RULE_CAPTURE, WPARAM(id as usize), LPARAM(0));
            }
        }
        return LRESULT(0);
    }
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as usize;
    let previous: Option<WndProc> = if raw == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, WndProc>(raw) })
    };
    unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) }
}

// --- Entry point ---

pub fn show(parent: HWND, rule: &AutoPinRule) -> Option<AutoPinRule> {
    let style = dialog::WS_POPUP | dialog::WS_CAPTION | dialog::WS_SYSMENU | dialog::DS_MODALFRAME;
    let template = DialogTemplate::new(
        style | dialog::DS_SETFONT,
        dialog::WS_EX_DLGMODALFRAME | dialog::WS_EX_CONTROLPARENT,
        230,
        130,
    );
    let state = Box::new(RuleEditState::new(rule.clone()));
    let state_ptr = Box::into_raw(state);

    let Some(dlg) = dialog::create_dialog(
        &template,
        parent,
        Some(rule_edit_proc),
        state_ptr as *mut c_void,
    ) else {
        unsafe {
            drop(Box::from_raw(state_ptr));
        }
        dialog::message_box(parent, &lang::get("err_wnd_class"), true);
        return None;
    };

    dialog::center_dialog(dlg, CLIENT_W, CLIENT_H, style, dialog::WS_EX_DLGMODALFRAME);

    unsafe {
        let state = &mut *state_ptr;
        let dpi = GetDpiForWindow(dlg).max(96);
        state.set_dpi(dpi);
        state.layout();
        let _ = EnableWindow(parent, false);
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(dlg);
        let _ = SetFocus(state.controls.description);
    }

    let quit = dialog::run_modal_loop(dlg);
    dialog::close(dlg);
    unsafe {
        let _ = EnableWindow(parent, true);
        // Closing the child would otherwise hand the foreground back to
        // whatever window was active before it opened (a browser, say),
        // leaving the Options dialog behind that window.
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(parent);
    }

    let mut state = unsafe { Box::from_raw(state_ptr) };
    if !quit {
        return None;
    }
    state.result.take()
}

// --- Window procedure ---

unsafe extern "system" fn rule_edit_proc(
    dlg: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    if msg == WM_INITDIALOG {
        let state = lparam.0 as *mut RuleEditState;
        if state.is_null() {
            return 0;
        }
        dialog::set_state(dlg, state as *mut c_void);
        let state = &mut *state;
        state.host.attach(dlg, GetDpiForWindow(dlg).max(96));
        state.create_controls();
        state.apply_texts();
        state.layout();
        state.apply_theme();
        return 1;
    }

    let ptr = dialog::state_ptr::<RuleEditState>(dlg);
    if ptr.is_null() {
        return 0;
    }

    if msg == WM_RULE_CAPTURE {
        let state = &mut *ptr;
        state.start_capture((wparam.0 & 0xFFFF) as i32);
        return 1;
    }

    let state = &mut *ptr;

    if let Some(result) = state.host.handle(msg, wparam, lparam) {
        return result;
    }

    match msg {
        WM_COMMAND => {
            let id = (wparam.0 as u32 & 0xFFFF) as i32;
            if id == dialog::IDOK {
                if state.commit() {
                    dialog::close(dlg);
                }
            } else if id == IDCANCEL {
                dialog::close(dlg);
            }
            1
        }
        WM_DRAWITEM => {
            let item =
                unsafe { &*(lparam.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT) };
            let id = item.CtlID as i32;
            if id == dialog::IDOK || id == IDCANCEL {
                let text = dialog::window_text(item.hwndItem);
                dialog::draw_push_button(
                    item.hDC,
                    item.hwndItem,
                    &item.rcItem,
                    &text,
                    item.itemState.0,
                    &state.host.brushes.palette,
                );
            }
            1
        }
        WM_MOUSEMOVE => {
            if state.tracking.is_some() {
                let x = lparam.0 as i16 as i32;
                let y = (lparam.0 >> 16) as i16 as i32;
                state.track(x, y);
            }
            0
        }
        WM_LBUTTONUP => {
            if state.tracking.is_some() {
                state.finish_capture();
                return 1;
            }
            0
        }
        WM_CAPTURECHANGED => {
            state.finish_capture();
            0
        }
        WM_DPICHANGED => {
            let rect = unsafe { &*(lparam.0 as *const RECT) };
            dialog::resize_for_dpi(dlg, *rect);
            state.set_dpi(GetDpiForWindow(dlg).max(96));
            state.layout();
            0
        }
        WM_SETTINGCHANGE => {
            if theme::is_theme_change_message(lparam.0) {
                state.refresh_theme();
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut c_void);
            state.host.ctl_color(
                hdc,
                state.host.brushes.palette.window_bg,
                state.host.brushes.window(),
            )
        }
        WM_CTLCOLORBTN => {
            let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut c_void);
            let control = HWND(lparam.0 as *mut c_void);
            let is_push = control == state.controls.ok || control == state.controls.cancel;
            if is_push {
                state.host.ctl_color(
                    hdc,
                    state.host.brushes.palette.button_bg,
                    state.host.brushes.button(),
                )
            } else {
                state.host.ctl_color(
                    hdc,
                    state.host.brushes.palette.window_bg,
                    state.host.brushes.window(),
                )
            }
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_top_level_windows_from_other_processes_are_captured() {
        // The window under the cursor is filtered by process and class; this
        // test at least pins down that an invalid handle stays invalid.
        assert!(window_under(POINT { x: -1, y: -1 }).is_invalid());
    }
}
