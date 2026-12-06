//! Native About dialog.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{NM_CLICK, NM_RETURN, NMHDR};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, STM_SETICON, SW_SHOW,
    SW_SHOWNORMAL, SendMessageW, ShowWindow, WM_COMMAND, WM_CTLCOLORBTN, WM_DPICHANGED,
    WM_DRAWITEM, WM_INITDIALOG, WM_NOTIFY, WM_SETTINGCHANGE,
};
use windows::core::{PCWSTR, w as wstr};

use crate::dialog::{self, DialogHost, IDCANCEL};
use crate::lang;
use crate::theme;
use crate::win32_raw::MAKEINTRESOURCEW;

const CLIENT_W: i32 = 380;
const CLIENT_H: i32 = 270;

const IDC_ABOUT_ICON: i32 = 200;
const IDC_APP_NAME: i32 = 201;
const IDC_VERSION: i32 = 202;
const IDC_TAGLINE: i32 = 203;
const IDC_ABOUT_TEXT: i32 = 204;
const IDC_PINS_USED: i32 = 205;
const IDC_LINK: i32 = 206;
const DM_SETDEFID: u32 = 0x0402;

#[derive(Default)]
struct Controls {
    icon: HWND,
    app_name: HWND,
    version: HWND,
    tagline: HWND,
    about_text: HWND,
    pins_used: HWND,
    link: HWND,
    ok: HWND,
    hidden_cancel: HWND,
}

struct AboutState {
    host: DialogHost,
    icon: HICON,
    controls: Controls,
    pin_count: usize,
    link: String,
}

impl AboutState {
    fn new(pin_count: usize) -> Self {
        Self {
            host: DialogHost::placeholder(),
            icon: HICON::default(),
            controls: Controls::default(),
            pin_count,
            link: lang::get("about_links"),
        }
    }

    fn set_dpi(&mut self, dpi: u32) {
        let controls = self.all_controls();
        if !self.host.set_dpi(dpi, &controls) {
            return;
        }
        dialog::set_font(self.controls.app_name, self.host.bold_font);
        self.reload_icon();
    }

    fn all_controls(&self) -> Vec<HWND> {
        vec![
            self.controls.icon,
            self.controls.app_name,
            self.controls.version,
            self.controls.tagline,
            self.controls.about_text,
            self.controls.pins_used,
            self.controls.link,
            self.controls.ok,
            self.controls.hidden_cancel,
        ]
    }

    fn create_controls(&mut self) {
        let dlg = self.host.dlg;
        let font = self.host.font;
        let dpi = self.host.dpi;
        let mut c = Controls::default();

        let children = dialog::Children::new(dlg, font, dpi);

        let label = windows::core::w!("STATIC");
        let button = windows::core::w!("BUTTON");

        c.icon = children.create(label, "", dialog::SS_ICON, IDC_ABOUT_ICON, (20, 18, 48, 48));
        c.app_name = children.create(label, "", dialog::SS_LEFT, IDC_APP_NAME, (80, 18, 280, 26));
        c.version = children.create(label, "", dialog::SS_LEFT, IDC_VERSION, (80, 46, 280, 20));
        c.tagline = children.create(label, "", dialog::SS_LEFT, IDC_TAGLINE, (80, 68, 280, 20));
        c.about_text = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_ABOUT_TEXT,
            (20, 96, 340, 72),
        );
        c.pins_used = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_PINS_USED,
            (20, 176, 200, 20),
        );
        c.link = children.create(
            windows::core::w!("SysLink"),
            "",
            dialog::WS_TABSTOP,
            IDC_LINK,
            (20, 200, 340, 24),
        );
        c.ok = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            dialog::IDOK,
            (288, 226, 80, 28),
        );
        c.hidden_cancel = children.create(button, "", 0, IDCANCEL, (0, 0, 0, 0));
        dialog::show(c.hidden_cancel, false);
        unsafe {
            SendMessageW(dlg, DM_SETDEFID, WPARAM(dialog::IDOK as usize), LPARAM(0));
        }

        self.controls = c;
        dialog::set_font(self.controls.app_name, self.host.bold_font);
    }

    fn apply_texts(&self) {
        dialog::set_text(self.host.dlg, &lang::get("about_title"));
        dialog::set_text(self.controls.app_name, &lang::get("app_name"));
        dialog::set_text(
            self.controls.version,
            &lang::get_fmt("about_version", env!("CARGO_PKG_VERSION")),
        );
        dialog::set_text(self.controls.tagline, &lang::get("about_tagline"));
        dialog::set_text(self.controls.about_text, &lang::get("about_text"));
        dialog::set_text(
            self.controls.pins_used,
            &format!("{}: {}", lang::get("about_pins_used"), self.pin_count),
        );
        dialog::set_text(
            self.controls.link,
            &format!("<a href=\"{0}\">{0}</a>", self.link),
        );
        dialog::set_text(
            self.controls.ok,
            &dialog::with_mnemonic(&lang::get("btn_ok"), 'O'),
        );
    }

    fn apply_theme(&self) {
        let controls = self.all_controls();
        self.host.apply_theme(&controls);
    }

    fn refresh_theme(&mut self) {
        let controls = self.all_controls();
        self.host.refresh_theme(&controls);
    }

    fn reload_icon(&mut self) {
        let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.unwrap_or_default();
        let size = dialog::scale(48, self.host.dpi);
        let loaded = unsafe {
            LoadImageW(
                instance,
                MAKEINTRESOURCEW(1),
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
        };
        // Only replace a working icon: on failure the static control would be
        // left holding a handle that has already been destroyed.
        if let Ok(handle) = loaded {
            let icon = HICON(handle.0);
            let previous = std::mem::replace(&mut self.icon, icon);
            if !previous.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(previous);
                }
            }
            unsafe {
                let _ = SendMessageW(
                    self.controls.icon,
                    STM_SETICON,
                    WPARAM(self.icon.0 as usize),
                    LPARAM(0),
                );
            }
        }
    }

    fn layout(&self) {
        let d = self.host.dpi;
        let s = |v: i32| dialog::scale(v, d);
        let p = |control: HWND, x: i32, y: i32, w: i32, h: i32| {
            dialog::place(control, s(x), s(y), s(w), s(h));
        };
        p(self.controls.icon, 20, 18, 48, 48);
        p(self.controls.app_name, 80, 18, 280, 26);
        p(self.controls.version, 80, 46, 280, 20);
        p(self.controls.tagline, 80, 68, 280, 20);
        p(self.controls.about_text, 20, 96, 340, 72);
        p(self.controls.pins_used, 20, 176, 200, 20);
        p(self.controls.link, 20, 200, 340, 24);
        p(self.controls.ok, 288, 226, 80, 28);
    }

    fn open_link(&self) {
        let url = dialog::wide(&self.link);
        let result = unsafe {
            ShellExecuteW(
                self.host.dlg,
                wstr!("open"),
                PCWSTR::from_raw(url.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW reports failure with a value of 32 or less.
        if result.0 as isize <= 32 {
            dialog::message_box(self.host.dlg, &lang::get("err_open_link"), true);
        }
    }
}

impl Drop for AboutState {
    fn drop(&mut self) {
        if !self.icon.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

pub fn show(parent: HWND, pin_count: usize) {
    let spec = dialog::ModalSpec::new((230, 170), (CLIENT_W, CLIENT_H));
    let Some((_, _state)) = dialog::run_modal_dialog(
        parent,
        &spec,
        Some(about_proc),
        Box::new(AboutState::new(pin_count)),
        |state: &mut AboutState, dlg| unsafe {
            let dpi = GetDpiForWindow(dlg).max(96);
            state.set_dpi(dpi);
            state.layout();
            let _ = ShowWindow(dlg, SW_SHOW);
            let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(dlg);
            let _ = SetFocus(state.controls.ok);
        },
    ) else {
        return;
    };
}

unsafe extern "system" fn about_proc(dlg: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        let state = lparam.0 as *mut AboutState;
        if state.is_null() {
            return 0;
        }
        dialog::set_state(dlg, state as *mut c_void);
        let state = &mut *state;
        state.host.attach(dlg, GetDpiForWindow(dlg).max(96));
        state.create_controls();
        state.apply_texts();
        state.reload_icon();
        state.layout();
        state.apply_theme();
        return 1;
    }

    let ptr = dialog::state_ptr::<AboutState>(dlg);
    if ptr.is_null() {
        return 0;
    }
    let state = &mut *ptr;

    if let Some(result) = state.host.handle(msg, wparam, lparam) {
        return result;
    }

    match msg {
        WM_COMMAND => {
            let id = (wparam.0 as u32 & 0xFFFF) as i32;
            if id == dialog::IDOK || id == IDCANCEL {
                dialog::close(dlg);
            }
            1
        }
        WM_NOTIFY => {
            let hdr = &*(lparam.0 as *const NMHDR);
            if hdr.idFrom == IDC_LINK as usize && (hdr.code == NM_CLICK || hdr.code == NM_RETURN) {
                state.open_link();
            }
            0
        }
        WM_DRAWITEM => {
            let item = &*(lparam.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT);
            if item.CtlID as i32 == dialog::IDOK {
                dialog::draw_push_button_item(item, &state.host.brushes.palette);
            }
            1
        }
        WM_DPICHANGED => {
            let rect = &*(lparam.0 as *const RECT);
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
        WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut c_void);
            state.host.ctl_color_button(hdc, true)
        }
        _ => 0,
    }
}
