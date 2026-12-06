//! Painters and window subclasses for the controls the dialog draws itself:
//! the tab header, group boxes, numeric fields, spinners, hotkey fields and
//! the combo boxes.

use super::OptionsState;
use crate::dialog;
use crate::lang;
use crate::theme::Metrics;
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, DT_CALCRECT, DT_CENTER, DT_LEFT, DT_SINGLELINE, DT_VCENTER,
    DeleteObject, DrawFocusRect, DrawTextW, EndPaint, FillRect, GetDC, GetTextMetricsW,
    GetWindowDC, HDC, HFONT, HGDIOBJ, InvalidateRect, LineTo, MoveToEx, PAINTSTRUCT, PS_SOLID,
    ReleaseDC, SelectObject, TEXTMETRICW,
};
use windows::Win32::UI::Controls::{
    COMBOBOXINFO, DRAWITEMSTRUCT, EM_SETMARGINS, GetComboBoxInfo, HKM_GETHOTKEY, HOTKEYF_ALT,
    HOTKEYF_CONTROL, HOTKEYF_SHIFT, ODS_FOCUS, ODS_SELECTED, TCM_GETCURSEL, TCM_GETITEMRECT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CB_GETCURSEL, CB_GETLBTEXT, CB_SETITEMHEIGHT, CallWindowProcW, EC_LEFTMARGIN, EC_RIGHTMARGIN,
    GWL_EXSTYLE, GWLP_USERDATA, GWLP_WNDPROC, GetClientRect, GetParent, GetWindowLongPtrW,
    GetWindowRect, HTCLIENT, HWND_TOP, NCCALCSIZE_PARAMS, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos,
    WM_ERASEBKGND, WM_GETFONT, WM_KILLFOCUS, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCPAINT, WM_PAINT,
    WM_SETFOCUS, WM_SETFONT, WS_EX_CLIENTEDGE,
};

impl OptionsState {
    pub(super) fn draw_tab_item(&self, item: &DRAWITEMSTRUCT) {
        let index = item.itemID as i32;
        if !(0..4).contains(&index) {
            dialog::fill_solid(item.hDC, &item.rcItem, self.host.brushes.palette.window_bg);
            return;
        }
        let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
        let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
        self.paint_tab_item(
            item.hwndItem,
            item.hDC,
            &item.rcItem,
            index,
            selected,
            focused,
        );
    }

    /// Draw one tab header.  The control itself is painted by `paint_tab`, which
    /// replaces the classic item frames (white in dark mode) entirely.
    fn paint_tab_item(
        &self,
        tab: HWND,
        hdc: HDC,
        item: &RECT,
        index: i32,
        selected: bool,
        focused: bool,
    ) {
        let palette = self.host.brushes.palette;
        let dpi = self.host.dpi;
        let background = if selected {
            palette.window_bg
        } else {
            palette.button_bg
        };
        dialog::fill_solid(hdc, item, background);
        outline_rect(hdc, item, 1, palette.border);
        if selected {
            // Win11-style accent underline on the active tab.
            let width = (item.right - item.left) * 3 / 5;
            let cx = (item.left + item.right) / 2;
            let bar = RECT {
                left: cx - width / 2,
                top: item.bottom - dialog::scale(Metrics::TAB_UNDERLINE, dpi).max(2),
                right: cx + width / 2,
                bottom: item.bottom,
            };
            dialog::fill_solid(hdc, &bar, palette.accent);
        }
        let labels = [
            lang::get("opt_pins"),
            lang::get("opt_autopin"),
            lang::get("opt_hotkeys"),
            lang::get("opt_lang"),
        ];
        let mut rect = *item;
        rect.left += dialog::scale(4, dpi);
        rect.right -= dialog::scale(4, dpi);
        let color = if selected {
            palette.text
        } else {
            palette.secondary_text
        };
        dialog::draw_text_in(
            tab,
            hdc,
            &mut rect,
            &labels[index as usize],
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            color,
        );
        if focused {
            let mut focus = *item;
            let inset = dialog::scale(Metrics::FOCUS_INSET, dpi);
            focus.left += inset;
            focus.top += inset;
            focus.right -= inset;
            focus.bottom -= inset;
            let _ = unsafe { DrawFocusRect(hdc, &focus) };
        }
    }
}

// --- Tab header painting ---

pub(super) unsafe fn install_tab_paint(hwnd: HWND) {
    let previous = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, tab_paint_proc as *const () as isize);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, previous);
}

unsafe extern "system" fn tab_paint_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let previous = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize };
    let previous: Option<WndProc> = if previous == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, WndProc>(previous) })
    };

    match msg {
        // The classic control paints its item frames with the light system
        // colours; those frames are drawn outside `WM_DRAWITEM`, so the only
        // way to get rid of them is to paint the header ourselves.
        WM_ERASEBKGND => {
            if let Some(state) = options_state(hwnd) {
                let hdc = HDC(wparam.0 as *mut c_void);
                let mut rect = RECT::default();
                if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                    unsafe { FillRect(hdc, &rect, state.host.brushes.window()) };
                }
            }
            LRESULT(1)
        }
        WM_PAINT => {
            unsafe { paint_tab(hwnd) };
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let result = unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) };
            let _ = unsafe { InvalidateRect(hwnd, None, false) };
            result
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) },
    }
}

unsafe fn paint_tab(hwnd: HWND) {
    let Some(state) = options_state(hwnd) else {
        return;
    };
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    paint_tab_to(hwnd, hdc, state);
    let _ = unsafe { EndPaint(hwnd, &paint) };
}

fn paint_tab_to(hwnd: HWND, hdc: HDC, state: &OptionsState) {
    let mut client = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) }.is_err() {
        return;
    }
    dialog::fill_solid(hdc, &client, state.host.brushes.palette.window_bg);

    let current = unsafe { SendMessageW(hwnd, TCM_GETCURSEL, WPARAM(0), LPARAM(0)) }.0 as i32;
    let focused = unsafe { GetFocus() } == hwnd;
    for index in 0..4usize {
        let mut item = RECT::default();
        let ok = unsafe {
            SendMessageW(
                hwnd,
                TCM_GETITEMRECT,
                WPARAM(index),
                LPARAM(&mut item as *mut _ as isize),
            )
            .0
        };
        if ok == 0 {
            continue;
        }
        state.paint_tab_item(
            hwnd,
            hdc,
            &item,
            index as i32,
            current == index as i32,
            focused && current == index as i32,
        );
    }
}

// --- Group box painting ---

pub(super) unsafe fn install_groupbox_paint(hwnd: HWND) {
    let previous = SetWindowLongPtrW(
        hwnd,
        GWLP_WNDPROC,
        groupbox_paint_proc as *const () as isize,
    );
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, previous);
}

unsafe extern "system" fn groupbox_paint_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let previous = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize };
    let previous: Option<WndProc> = if previous == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, WndProc>(previous) })
    };

    match msg {
        // The classic frame is drawn with the light system colours; the
        // dialog proc paints the whole frame instead.
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            unsafe { paint_groupbox(hwnd) };
            LRESULT(0)
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) },
    }
}

unsafe fn paint_groupbox(hwnd: HWND) {
    let Some(state) = options_state(hwnd) else {
        return;
    };
    let palette = state.host.brushes.palette;
    let dpi = state.host.dpi;
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    let _font = dialog::ControlFont::select(hwnd, hdc);
    let mut rect = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    if rect.right <= rect.left || rect.bottom <= rect.top {
        let _ = unsafe { EndPaint(hwnd, &paint) };
        return;
    }

    dialog::fill_solid(hdc, &rect, palette.window_bg);

    let top = dialog::scale(8, dpi).min(rect.bottom - rect.top - 1).max(0);
    let border = palette.border;
    let edge = dialog::scale(Metrics::CONTROL_EDGE, dpi).max(1);
    // The frame starts below the top edge, where the caption sits.
    let frame = RECT {
        left: rect.left,
        top,
        right: rect.right,
        bottom: rect.bottom,
    };
    outline_rect(hdc, &frame, edge, border);

    let title = dialog::window_text(hwnd);
    if !title.is_empty() {
        let mut text = dialog::wide(&title);
        let len = text.len().saturating_sub(1);
        let mut measure = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let _ = unsafe {
            DrawTextW(
                hdc,
                &mut text[..len],
                &mut measure,
                DT_CALCRECT | DT_LEFT | DT_SINGLELINE,
            )
        };
        let text_w = (measure.right - measure.left).max(0);
        let text_h = (measure.bottom - measure.top).max(1);
        let pad = dialog::scale(5, dpi);
        let mut label = RECT {
            left: rect.left + dialog::scale(10, dpi),
            top: top - text_h / 2,
            right: rect.left + dialog::scale(10, dpi) + text_w + pad * 2,
            bottom: top + text_h / 2 + text_h % 2,
        };
        dialog::fill_solid(hdc, &label, palette.window_bg);
        label.left += pad;
        label.right -= pad;
        dialog::draw_text_in(
            hwnd,
            hdc,
            &mut label,
            &title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            palette.secondary_text,
        );
    }

    let _ = unsafe { EndPaint(hwnd, &paint) };
}

// --- Edit field border ---

pub(super) unsafe fn install_edit_paint(hwnd: HWND) {
    let previous = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, edit_border_proc as *const () as isize);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, previous);
    // The client area was computed before the subclass existed; ask for the
    // non-client calculation again so the text band is centred from the start.
    let _ = SetWindowPos(
        hwnd,
        HWND_TOP,
        0,
        0,
        0,
        0,
        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
    if let Some(state) = options_state(hwnd) {
        apply_edit_margins(hwnd, state.host.dpi);
    }
}

/// Inset the text in a numeric field from the frame; the combo box painter
/// uses the same kind of padding, so both line up.
pub(super) unsafe fn apply_edit_margins(hwnd: HWND, dpi: u32) {
    let left = dialog::scale(Metrics::EDIT_MARGIN_LEFT, dpi);
    let right = dialog::scale(Metrics::EDIT_MARGIN_RIGHT, dpi);
    let value = ((right as isize) << 16) | (left as isize & 0xFFFF);
    unsafe {
        SendMessageW(
            hwnd,
            EM_SETMARGINS,
            WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize),
            LPARAM(value),
        );
    }
}

unsafe extern "system" fn edit_border_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let previous = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize };
    let previous: Option<WndProc> = if previous == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, WndProc>(previous) })
    };

    match msg {
        WM_PAINT => {
            let result = unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) };
            paint_edit_frame(hwnd);
            result
        }
        WM_NCPAINT => {
            let result = unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) };
            paint_edit_frame(hwnd);
            result
        }
        // A single-line edit always draws its text at the top of the client
        // area.  Shrink the client to one line so the native text, caret and
        // selection are centred in the taller frame the layout gives the
        // field, instead of hugging its top edge.
        WM_NCCALCSIZE => {
            let result = unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) };
            if wparam.0 != 0
                && lparam.0 != 0
                && let Some(band) = edit_text_height(hwnd)
            {
                let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                let rect = &mut params.rgrc[0];
                let height = rect.bottom - rect.top;
                let inset = (height - band) / 2;
                if inset > 0 {
                    rect.top += inset;
                    rect.bottom -= height - band - inset;
                }
            }
            result
        }
        // The client only covers the text line; the whole frame still has to
        // behave as client area so a click in the strips places the caret.
        WM_NCHITTEST => LRESULT(HTCLIENT as isize),
        WM_SETFOCUS | WM_KILLFOCUS => {
            let result = unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) };
            let _ = unsafe { InvalidateRect(hwnd, None, false) };
            result
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) },
    }
}

/// Draw an `edge`-pixel outline just inside `rect`.
fn outline_rect(hdc: HDC, rect: &RECT, edge: i32, color: u32) {
    for line in [
        RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.top + edge,
        },
        RECT {
            left: rect.left,
            top: rect.bottom - edge,
            right: rect.right,
            bottom: rect.bottom,
        },
        RECT {
            left: rect.left,
            top: rect.top + edge,
            right: rect.left + edge,
            bottom: rect.bottom - edge,
        },
        RECT {
            left: rect.right - edge,
            top: rect.top + edge,
            right: rect.right,
            bottom: rect.bottom - edge,
        },
    ] {
        dialog::fill_solid(hdc, &line, color);
    }
}

/// Client and window rectangles of a control, both in client coordinates.
fn client_and_window(hwnd: HWND) -> Option<(RECT, RECT)> {
    let mut client = RECT::default();
    let mut window = RECT::default();
    unsafe {
        if GetClientRect(hwnd, &mut client).is_err() || GetWindowRect(hwnd, &mut window).is_err() {
            return None;
        }
    }
    let size = (window.right - window.left, window.bottom - window.top);
    Some((
        client,
        RECT {
            left: 0,
            top: 0,
            right: size.0,
            bottom: size.1,
        },
    ))
}

/// Paint the frame of a text field whose client only covers one text line:
/// the strips above and below the client belong to the window frame, and the
/// 1 px outline follows the frame rather than the client.
unsafe fn paint_edit_frame(hwnd: HWND) {
    let Some(state) = options_state(hwnd) else {
        return;
    };
    let Some((client, window)) = client_and_window(hwnd) else {
        return;
    };
    let hdc = unsafe { GetWindowDC(hwnd) };
    if hdc.is_invalid() {
        return;
    }
    let color = if unsafe { GetFocus() } == hwnd {
        state.host.brushes.palette.accent
    } else {
        state.host.brushes.palette.border
    };
    let inset = ((window.bottom - client.bottom) / 2).max(0);
    for strip in [
        RECT {
            left: 0,
            top: 0,
            right: window.right,
            bottom: inset,
        },
        RECT {
            left: 0,
            top: inset + client.bottom,
            right: window.right,
            bottom: window.bottom,
        },
    ] {
        dialog::fill_solid(hdc, &strip, state.host.brushes.palette.control_bg);
    }
    outline_rect(hdc, &window, 1, color);
    let _ = unsafe { ReleaseDC(hwnd, hdc) };
}

/// Height of one line in the control's current font.
unsafe fn edit_text_height(hwnd: HWND) -> Option<i32> {
    let font =
        unsafe { HFONT(SendMessageW(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0)).0 as *mut c_void) };
    if font.is_invalid() {
        return None;
    }
    unsafe {
        let hdc = GetDC(hwnd);
        if hdc.is_invalid() {
            return None;
        }
        let previous = SelectObject(hdc, HGDIOBJ(font.0));
        let mut metrics = TEXTMETRICW::default();
        let ok = GetTextMetricsW(hdc, &mut metrics).as_bool();
        let _ = SelectObject(hdc, previous);
        let _ = ReleaseDC(hwnd, hdc);
        ok.then_some(metrics.tmHeight)
    }
}

// --- Spin control painting ---

pub(super) unsafe fn install_updown_paint(hwnd: HWND) {
    let previous = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, updown_paint_proc as *const () as isize);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, previous);
}

unsafe extern "system" fn updown_paint_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let previous = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize };
    let previous: Option<WndProc> = if previous == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, WndProc>(previous) })
    };

    match msg {
        WM_ERASEBKGND => {
            if let Some(state) = options_state(hwnd) {
                let hdc = HDC(wparam.0 as *mut c_void);
                let mut rect = RECT::default();
                if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                    unsafe { FillRect(hdc, &rect, state.host.brushes.control()) };
                }
            }
            LRESULT(1)
        }
        WM_PAINT => {
            unsafe { paint_updown(hwnd) };
            LRESULT(0)
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, wparam, lparam) },
    }
}

unsafe fn paint_updown(hwnd: HWND) {
    let Some(state) = options_state(hwnd) else {
        return;
    };
    let palette = state.host.brushes.palette;
    let dpi = state.host.dpi;
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    let mut rect = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    if rect.right <= rect.left || rect.bottom <= rect.top {
        let _ = unsafe { EndPaint(hwnd, &paint) };
        return;
    }

    dialog::fill_solid(hdc, &rect, palette.control_bg);
    let edge = dialog::scale(Metrics::CONTROL_EDGE, dpi).max(1);
    let border = palette.border;
    outline_rect(hdc, &rect, edge, border);

    let mid = (rect.top + rect.bottom) / 2;
    let upper = RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: mid,
    };
    let lower = RECT {
        left: rect.left,
        top: mid,
        right: rect.right,
        bottom: rect.bottom,
    };
    draw_arrow(hdc, state, &upper, true, palette.secondary_text);
    draw_arrow(hdc, state, &lower, false, palette.secondary_text);

    let _ = unsafe { EndPaint(hwnd, &paint) };
}

/// Draw one chevron centred in `rect`: the icon face when it is available
/// (antialiased, like the rest of the dialog), the 1 px polyline otherwise.
fn draw_arrow(hdc: HDC, state: &OptionsState, rect: &RECT, up: bool, color: u32) {
    if state.icon_font.is_invalid() {
        draw_chevron(
            hdc,
            (rect.left + rect.right) / 2,
            (rect.top + rect.bottom) / 2,
            dialog::scale(3, state.host.dpi).max(2),
            dialog::scale(2, state.host.dpi).max(1),
            up,
            color,
        );
        return;
    }
    let glyph = if up { "\u{E70E}" } else { "\u{E70D}" }; // ChevronUp / ChevronDown
    let mut area = *rect;
    dialog::draw_text_with_font(
        state.icon_font,
        hdc,
        &mut area,
        glyph,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        color,
    );
}

/// Draw a thin up/down chevron.
fn draw_chevron(hdc: HDC, cx: i32, cy: i32, arm: i32, drop: i32, up: bool, color: u32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, COLORREF(color));
        if pen.is_invalid() {
            return;
        }
        let previous = SelectObject(hdc, HGDIOBJ(pen.0));
        let (start_y, tip_y) = if up {
            (cy + drop, cy - drop)
        } else {
            (cy - drop, cy + drop)
        };
        let _ = MoveToEx(hdc, cx - arm, start_y, None);
        let _ = LineTo(hdc, cx, tip_y);
        let _ = LineTo(hdc, cx + arm, start_y);
        let _ = SelectObject(hdc, previous);
        let _ = DeleteObject(pen);
    }
}

// --- Hotkey control painting ---

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub(super) unsafe fn install_hotkey_paint(hwnd: HWND) {
    let previous = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, hotkey_paint_proc as *const () as isize);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, previous);
    // The hotkey class gives itself a WS_EX_CLIENTEDGE frame; it is painted in
    // the light system colour, so drop it and draw the palette border instead.
    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style & !(WS_EX_CLIENTEDGE.0 as isize));
    let _ = SetWindowPos(
        hwnd,
        HWND_TOP,
        0,
        0,
        0,
        0,
        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

fn options_state(hwnd: HWND) -> Option<&'static OptionsState> {
    let parent = unsafe { GetParent(hwnd) }.unwrap_or_default();
    if parent.is_invalid() {
        return None;
    }
    let ptr = dialog::state_ptr::<OptionsState>(parent);
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &*ptr })
    }
}

unsafe extern "system" fn hotkey_paint_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let previous = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize;
    let previous: Option<WndProc> = if previous == 0 {
        None
    } else {
        Some(std::mem::transmute::<usize, WndProc>(previous))
    };

    match msg {
        WM_ERASEBKGND => {
            if let Some(state) = options_state(hwnd) {
                let hdc = HDC(wparam.0 as *mut c_void);
                let mut rect = RECT::default();
                if GetClientRect(hwnd, &mut rect).is_ok() {
                    FillRect(hdc, &rect, state.host.brushes.control());
                }
            }
            LRESULT(1)
        }
        WM_PAINT => {
            paint_hotkey(hwnd);
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let result = CallWindowProcW(previous, hwnd, msg, wparam, lparam);
            let _ = InvalidateRect(hwnd, None, true);
            result
        }
        _ => CallWindowProcW(previous, hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint_hotkey(hwnd: HWND) {
    let Some(state) = options_state(hwnd) else {
        return;
    };
    let mut paint = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut paint);
    let mut rect = RECT::default();
    let _ = GetClientRect(hwnd, &mut rect);
    FillRect(hdc, &rect, state.host.brushes.control());

    let focused = GetFocus() == hwnd;
    let border = if focused {
        state.host.brushes.palette.accent
    } else {
        state.host.brushes.palette.border
    };
    outline_rect(hdc, &rect, 1, border);

    let text = hotkey_text(hwnd);
    let mut text_rect = rect;
    text_rect.left += dialog::scale(5, state.host.dpi);
    text_rect.right -= dialog::scale(2, state.host.dpi);
    dialog::draw_text_in(
        hwnd,
        hdc,
        &mut text_rect,
        &text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        state.host.brushes.palette.text,
    );
    let _ = EndPaint(hwnd, &paint);
}

fn hotkey_text(hwnd: HWND) -> String {
    let raw = unsafe { SendMessageW(hwnd, HKM_GETHOTKEY, WPARAM(0), LPARAM(0)) }.0 as u32;
    hotkey_label(raw)
}

/// Formats a packed `HKM_GETHOTKEY` value: modifiers in the order the control
/// uses (Ctrl, Alt, Shift), then the key name.
fn hotkey_label(raw: u32) -> String {
    let vk = raw & 0xFF;
    let flags = (raw >> 8) & 0xFF;
    if vk == 0 {
        return String::new();
    }
    let mut parts = Vec::new();
    if flags & HOTKEYF_CONTROL != 0 {
        parts.push("Ctrl".to_string());
    }
    if flags & HOTKEYF_ALT != 0 {
        parts.push("Alt".to_string());
    }
    if flags & HOTKEYF_SHIFT != 0 {
        parts.push("Shift".to_string());
    }
    parts.push(key_name(vk));
    parts.join(" + ")
}

fn key_name(vk: u32) -> String {
    match vk {
        0x08 => "Backspace".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Enter".to_string(),
        0x1B => "Esc".to_string(),
        0x20 => "Space".to_string(),
        0x21 => "PgUp".to_string(),
        0x22 => "PgDn".to_string(),
        0x23 => "End".to_string(),
        0x24 => "Home".to_string(),
        0x25 => "Left".to_string(),
        0x26 => "Up".to_string(),
        0x27 => "Right".to_string(),
        0x28 => "Down".to_string(),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x6A => "Num *".to_string(),
        0x6B => "Num +".to_string(),
        0x6D => "Num -".to_string(),
        0x6E => "Num .".to_string(),
        0x6F => "Num /".to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x90 => "Num Lock".to_string(),
        0x91 => "Scroll Lock".to_string(),
        0xBA => ";".to_string(),
        0xBB => "=".to_string(),
        0xBC => ",".to_string(),
        0xBD => "-".to_string(),
        0xBE => ".".to_string(),
        0xBF => "/".to_string(),
        0xC0 => "`".to_string(),
        0xDB => "[".to_string(),
        0xDC => "\\".to_string(),
        0xDD => "]".to_string(),
        0xDE => "'".to_string(),
        v if (0x30..=0x39).contains(&v) || (0x41..=0x5A).contains(&v) => {
            char::from_u32(v).map(|c| c.to_string()).unwrap_or_default()
        }
        v => format!("VK {v:02X}"),
    }
}

// --- Combo box painting ---

pub(super) unsafe fn install_combo_paint(hwnd: HWND) {
    let previous = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, combo_paint_proc as *const () as isize);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, previous);
    apply_combo_list_font(hwnd);
}

/// Give the drop-down list the same font as the combo box and re-measure its
/// rows, which the list box measured once with the system font.
unsafe fn apply_combo_list_font(combo: HWND) {
    let font =
        unsafe { HFONT(SendMessageW(combo, WM_GETFONT, WPARAM(0), LPARAM(0)).0 as *mut c_void) };
    if font.is_invalid() {
        return;
    }
    let mut info = COMBOBOXINFO {
        cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetComboBoxInfo(combo, &mut info) }.is_err() || info.hwndList.is_invalid() {
        return;
    }
    unsafe {
        SendMessageW(
            info.hwndList,
            WM_SETFONT,
            WPARAM(font.0 as usize),
            LPARAM(1),
        );
    }
    let dpi = options_state(combo)
        .map(|state| state.host.dpi)
        .unwrap_or(96);
    let item_height = dialog::scale(Metrics::COMBO_ROW_HEIGHT, dpi);
    unsafe {
        SendMessageW(
            combo,
            CB_SETITEMHEIGHT,
            WPARAM(0),
            LPARAM(item_height as isize),
        );
    }
}

unsafe extern "system" fn combo_paint_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let previous = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize;
    let previous: Option<WndProc> = if previous == 0 {
        None
    } else {
        Some(std::mem::transmute::<usize, WndProc>(previous))
    };

    match msg {
        WM_ERASEBKGND => {
            if let Some(state) = options_state(hwnd) {
                let hdc = HDC(wparam.0 as *mut c_void);
                let mut rect = RECT::default();
                if GetClientRect(hwnd, &mut rect).is_ok() {
                    FillRect(hdc, &rect, state.host.brushes.control());
                }
            }
            LRESULT(1)
        }
        WM_PAINT => {
            paint_combo(hwnd);
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let result = CallWindowProcW(previous, hwnd, msg, wparam, lparam);
            let _ = InvalidateRect(hwnd, None, true);
            result
        }
        WM_SETFONT => {
            let result = CallWindowProcW(previous, hwnd, msg, wparam, lparam);
            apply_combo_list_font(hwnd);
            result
        }
        _ => CallWindowProcW(previous, hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint_combo(hwnd: HWND) {
    let Some(state) = options_state(hwnd) else {
        return;
    };
    let palette = state.host.brushes.palette;
    let dpi = state.host.dpi;
    let mut paint = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut paint);
    let mut rect = RECT::default();
    let _ = GetClientRect(hwnd, &mut rect);
    let focused = GetFocus() == hwnd;
    let border_color = if focused {
        palette.accent
    } else {
        palette.border
    };
    dialog::fill_solid(hdc, &rect, palette.window_bg);
    dialog::fill_round_rect(
        hdc,
        &rect,
        dialog::scale(Metrics::CORNER, dpi),
        palette.control_bg,
        border_color,
    );

    let arrow_width = dialog::scale(Metrics::COMBO_ARROW_WIDTH, dpi);
    let mut arrow_rect = rect;
    arrow_rect.left = (rect.right - arrow_width).max(rect.left);

    draw_arrow(hdc, state, &arrow_rect, false, palette.secondary_text);

    let index = SendMessageW(hwnd, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 as i32;
    // Read the selection from the control itself: the dialog has more than one
    // combo box, so the painter cannot assume the language list.
    let mut buf = [0u16; 64];
    let text = if index < 0 {
        String::new()
    } else {
        let len = SendMessageW(
            hwnd,
            CB_GETLBTEXT,
            WPARAM(index as usize),
            LPARAM(buf.as_mut_ptr() as isize),
        )
        .0 as i32;
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    };
    let mut text_rect = rect;
    text_rect.left += dialog::scale(8, dpi);
    text_rect.right = arrow_rect.left - dialog::scale(2, dpi);
    dialog::draw_text_in(
        hwnd,
        hdc,
        &mut text_rect,
        &text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        palette.text,
    );
    let _ = EndPaint(hwnd, &paint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_key_names_are_human_readable() {
        assert_eq!(key_name(0x70), "F1");
        assert_eq!(key_name(0x7A), "F11");
        assert_eq!(key_name(0x41), "A");
        assert_eq!(key_name(0x31), "1");
        assert_eq!(key_name(0x20), "Space");
        // Navigation and editing keys used to fall through to "VK xx".
        assert_eq!(key_name(0x08), "Backspace");
        assert_eq!(key_name(0x21), "PgUp");
        assert_eq!(key_name(0x22), "PgDn");
        assert_eq!(key_name(0x23), "End");
        assert_eq!(key_name(0x24), "Home");
        assert_eq!(key_name(0x2D), "Insert");
        assert_eq!(key_name(0x2E), "Delete");
        // Numpad and OEM punctuation.
        assert_eq!(key_name(0x60), "Num 0");
        assert_eq!(key_name(0x69), "Num 9");
        assert_eq!(key_name(0x6F), "Num /");
        assert_eq!(key_name(0xBA), ";");
        assert_eq!(key_name(0xDC), "\\");
        // Unknown keys still produce something readable.
        assert_eq!(key_name(0xFE), "VK FE");
    }

    #[test]
    fn hotkey_labels_put_modifiers_before_the_key() {
        assert_eq!(hotkey_label(0), "");
        assert_eq!(hotkey_label(0x7A), "F11");
        assert_eq!(hotkey_label((HOTKEYF_CONTROL << 8) | 0x7A), "Ctrl + F11");
        assert_eq!(hotkey_label((HOTKEYF_ALT << 8) | 0x24), "Alt + Home");
        assert_eq!(
            hotkey_label(((HOTKEYF_CONTROL | HOTKEYF_ALT | HOTKEYF_SHIFT) << 8) | 0x21),
            "Ctrl + Alt + Shift + PgUp"
        );
    }
}
