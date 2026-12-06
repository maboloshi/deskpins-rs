//! Native Options dialog: a real Win32 dialog with a tab control and three
//! pages (Pins / Hotkeys / Language).

use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, DT_CALCRECT, DT_CENTER, DT_LEFT, DT_SINGLELINE, DT_VCENTER,
    DeleteObject, DrawFocusRect, DrawTextW, EndPaint, FillRect, GetDC, GetTextMetricsW,
    GetWindowDC, HBRUSH, HDC, HFONT, HGDIOBJ, InvalidateRect, LineTo, MoveToEx, PAINTSTRUCT,
    PS_SOLID, ReleaseDC, SelectObject, SetBkColor, SetBkMode, SetTextColor, TEXTMETRICW,
    TRANSPARENT,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, COMBOBOXINFO, DRAWITEMSTRUCT, EM_SETMARGINS, GetComboBoxInfo,
    HKCOMB_NONE, HKM_GETHOTKEY, HKM_SETHOTKEY, HKM_SETRULES, HOTKEY_CLASS, HOTKEYF_ALT,
    HOTKEYF_CONTROL, HOTKEYF_SHIFT, NMHDR, ODS_FOCUS, ODS_SELECTED, TCIF_TEXT, TCITEMW,
    TCM_GETCURSEL, TCM_GETITEMRECT, TCM_INSERTITEMW, TCM_SETCURSEL, TCM_SETITEMSIZE, TCM_SETITEMW,
    TCN_SELCHANGE, UDM_SETBUDDY, UDM_SETPOS32, UDM_SETRANGE32,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, CB_ADDSTRING, CB_GETCURSEL, CB_GETLBTEXT, CB_RESETCONTENT,
    CB_SETCURSEL, CB_SETITEMHEIGHT, CallWindowProcW, EC_LEFTMARGIN, EC_RIGHTMARGIN, GWL_EXSTYLE,
    GWLP_USERDATA, GWLP_WNDPROC, GetClientRect, GetDlgItemInt, GetParent, GetWindowLongPtrW,
    GetWindowRect, HTCLIENT, HWND_BOTTOM, HWND_TOP, NCCALCSIZE_PARAMS, SW_SHOW, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetDlgItemInt,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN,
    WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_DRAWITEM,
    WM_ERASEBKGND, WM_GETFONT, WM_INITDIALOG, WM_KILLFOCUS, WM_NCCALCSIZE, WM_NCHITTEST,
    WM_NCPAINT, WM_NOTIFY, WM_PAINT, WM_SETFOCUS, WM_SETFONT, WM_SETTINGCHANGE, WS_EX_CLIENTEDGE,
};
use windows::core::PCWSTR;

use crate::config::{Config, HotkeyDef};
use crate::dialog::{self, ChildSpec, DialogTemplate, IDCANCEL};
use crate::lang;
use crate::theme::{self, Brushes, Palette};

const CLIENT_W: i32 = 420;
const CLIENT_H: i32 = 330;

const IDC_TAB: i32 = 100;
const IDC_PAGE_PANEL: i32 = 101;
const IDC_GROUP_PIN: i32 = 110;
const IDC_COLOR_LABEL: i32 = 111;
const IDC_COLOR_SWATCH: i32 = 112;
const IDC_CHANGE_COLOR: i32 = 113;
const IDC_TRACK_LABEL: i32 = 114;
const IDC_TRACK_EDIT: i32 = 115;
const IDC_TRACK_SPIN: i32 = 116;
const IDC_TRACK_MS: i32 = 117;
const IDC_GROUP_TRAY: i32 = 118;
const IDC_DOUBLE_CLICK: i32 = 119;
const IDC_GROUP_SYSTEM: i32 = 120;
const IDC_STARTUP: i32 = 121;
const IDC_SIZE_LABEL: i32 = 122;
const IDC_SIZE_COMBO: i32 = 123;

const IDC_HOTKEYS_ENABLE: i32 = 130;
const IDC_GROUP_HOTKEYS: i32 = 131;
const IDC_HK_ENTER_LABEL: i32 = 132;
const IDC_HK_ENTER: i32 = 133;
const IDC_HK_TOGGLE_LABEL: i32 = 134;
const IDC_HK_TOGGLE: i32 = 135;
const IDC_HK_HINT: i32 = 136;

const IDC_AUTOPIN_ENABLE: i32 = 150;
const IDC_GROUP_AUTOPIN: i32 = 151;
const IDC_AUTOPIN_DELAY_LABEL: i32 = 152;
const IDC_AUTOPIN_DELAY_EDIT: i32 = 153;
const IDC_AUTOPIN_DELAY_SPIN: i32 = 154;
const IDC_AUTOPIN_RULES: i32 = 155;
const IDC_AUTOPIN_HINT: i32 = 156;

const IDC_LANG_LABEL: i32 = 140;
const IDC_LANG_COMBO: i32 = 141;
const IDC_LANG_NOTE: i32 = 142;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const WM_CTLCOLORDLG: u32 = 0x0136;
const WM_CTLCOLORSCROLLBAR: u32 = 0x0137;
const DM_SETDEFID: u32 = 0x0402;

#[derive(Default)]
struct Controls {
    tab: HWND,
    panel: HWND,
    ok: HWND,
    cancel: HWND,

    group_pin: HWND,
    color_label: HWND,
    swatch: HWND,
    change_color: HWND,
    track_label: HWND,
    track_edit: HWND,
    track_spin: HWND,
    track_ms: HWND,
    size_label: HWND,
    size_combo: HWND,
    group_tray: HWND,
    double_click: HWND,
    group_system: HWND,
    startup: HWND,

    hotkeys_enable: HWND,
    group_hotkeys: HWND,
    hk_enter_label: HWND,
    hk_enter: HWND,
    hk_toggle_label: HWND,
    hk_toggle: HWND,
    hk_hint: HWND,

    autopin_enable: HWND,
    group_autopin: HWND,
    autopin_delay_label: HWND,
    autopin_delay_edit: HWND,
    autopin_delay_spin: HWND,
    autopin_rules: HWND,
    autopin_hint: HWND,

    lang_label: HWND,
    lang_combo: HWND,
    lang_note: HWND,

    pins_page: Vec<HWND>,
    autopin_page: Vec<HWND>,
    hotkeys_page: Vec<HWND>,
    language_page: Vec<HWND>,
}

struct OptionsState {
    dlg: HWND,
    cfg: Config,
    result: Option<Config>,
    dpi: u32,
    font: HFONT,
    combo_font: HFONT,
    icon_font: HFONT,
    brushes: Brushes,
    swatch_brush: HBRUSH,
    controls: Controls,
    page: i32,
}

impl OptionsState {
    fn new(cfg: Config) -> Self {
        Self {
            dlg: HWND::default(),
            cfg,
            result: None,
            dpi: 96,
            font: HFONT::default(),
            combo_font: HFONT::default(),
            icon_font: HFONT::default(),
            brushes: Brushes::new(Palette::current()),
            swatch_brush: HBRUSH::default(),
            controls: Controls::default(),
            page: 0,
        }
    }

    fn set_dpi(&mut self, dpi: u32) {
        if dpi == self.dpi && !self.font.is_invalid() {
            return;
        }
        self.dpi = dpi.max(96);
        let old = (self.font, self.combo_font, self.icon_font);
        self.font = dialog::create_ui_font(self.dpi, false);
        self.combo_font = dialog::create_combo_font(self.dpi);
        self.icon_font = dialog::create_icon_font(self.dpi);
        for control in self.all_controls() {
            dialog::set_font(control, self.font);
        }
        for combo in [self.controls.lang_combo, self.controls.size_combo] {
            dialog::set_font(combo, self.combo_font);
        }
        for edit in [self.controls.track_edit, self.controls.autopin_delay_edit] {
            unsafe { apply_edit_margins(edit, self.dpi) };
        }
        dialog::destroy_font(old.0);
        dialog::destroy_font(old.1);
        dialog::destroy_font(old.2);
    }

    fn all_controls(&self) -> Vec<HWND> {
        let mut all = vec![self.controls.tab, self.controls.ok, self.controls.cancel];
        all.push(self.controls.panel);
        all.extend(self.controls.pins_page.iter().copied());
        all.extend(self.controls.autopin_page.iter().copied());
        all.extend(self.controls.hotkeys_page.iter().copied());
        all.extend(self.controls.language_page.iter().copied());
        all
    }

    fn create_controls(&mut self) {
        let dlg = self.dlg;
        let font = self.font;
        let dpi = self.dpi;
        let mut c = Controls::default();

        let mk = |class: PCWSTR,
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

        let group = windows::core::w!("BUTTON");
        let label = windows::core::w!("STATIC");
        let button = windows::core::w!("BUTTON");
        let edit = windows::core::w!("EDIT");

        c.tab = mk(
            windows::core::w!("SysTabControl32"),
            "",
            dialog::WS_TABSTOP
                | dialog::TCS_HOTTRACK
                | dialog::TCS_OWNERDRAWFIXED
                | dialog::TCS_FIXEDWIDTH,
            IDC_TAB,
            10,
            10,
            400,
            270,
        );
        unsafe {
            SendMessageW(
                c.tab,
                TCM_SETITEMSIZE,
                WPARAM(0),
                LPARAM(((dialog::scale(24, dpi) << 16) | dialog::scale(133, dpi)) as isize),
            );
        }
        c.panel = mk(
            label,
            " ",
            dialog::SS_LEFT | dialog::WS_CLIPSIBLINGS,
            IDC_PAGE_PANEL,
            11,
            38,
            398,
            241,
        );

        // --- Pins page ---
        c.group_pin = mk(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_PIN,
            18,
            44,
            384,
            108,
        );
        c.color_label = mk(label, "", dialog::SS_LEFT, IDC_COLOR_LABEL, 28, 62, 104, 22);
        c.swatch = mk(
            label,
            "",
            dialog::SS_SUNKEN,
            IDC_COLOR_SWATCH,
            136,
            60,
            46,
            22,
        );
        c.change_color = mk(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDC_CHANGE_COLOR,
            192,
            59,
            102,
            24,
        );
        c.track_label = mk(label, "", dialog::SS_LEFT, IDC_TRACK_LABEL, 28, 92, 100, 22);
        c.track_edit = mk(
            edit,
            "",
            dialog::WS_TABSTOP | dialog::ES_NUMBER | dialog::ES_AUTOHSCROLL,
            IDC_TRACK_EDIT,
            136,
            90,
            58,
            24,
        );
        c.track_spin = mk(
            windows::core::w!("msctls_updown32"),
            "",
            dialog::UDS_SETBUDDYINT | dialog::UDS_ARROWKEYS,
            IDC_TRACK_SPIN,
            194,
            90,
            20,
            24,
        );
        c.track_ms = mk(label, "", dialog::SS_LEFT, IDC_TRACK_MS, 220, 92, 60, 22);
        c.size_label = mk(label, "", dialog::SS_LEFT, IDC_SIZE_LABEL, 28, 120, 100, 22);
        c.size_combo = mk(
            windows::core::w!("COMBOBOX"),
            "",
            dialog::WS_TABSTOP | dialog::WS_VSCROLL | dialog::CBS_DROPDOWNLIST,
            IDC_SIZE_COMBO,
            136,
            118,
            120,
            200,
        );
        c.group_tray = mk(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_TRAY,
            18,
            160,
            384,
            56,
        );
        c.double_click = mk(
            button,
            "",
            dialog::BS_AUTOCHECKBOX | dialog::WS_TABSTOP,
            IDC_DOUBLE_CLICK,
            28,
            180,
            364,
            22,
        );
        c.group_system = mk(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_SYSTEM,
            18,
            224,
            384,
            48,
        );
        c.startup = mk(
            button,
            "",
            dialog::BS_AUTOCHECKBOX | dialog::WS_TABSTOP,
            IDC_STARTUP,
            28,
            240,
            340,
            22,
        );

        c.pins_page = vec![
            c.group_pin,
            c.color_label,
            c.swatch,
            c.change_color,
            c.track_label,
            c.track_edit,
            c.track_spin,
            c.track_ms,
            c.size_label,
            c.size_combo,
            c.group_tray,
            c.double_click,
            c.group_system,
            c.startup,
        ];

        // --- Hotkeys page ---
        c.hotkeys_enable = mk(
            button,
            "",
            dialog::BS_AUTOCHECKBOX | dialog::WS_TABSTOP,
            IDC_HOTKEYS_ENABLE,
            28,
            46,
            300,
            22,
        );
        c.group_hotkeys = mk(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_HOTKEYS,
            18,
            76,
            384,
            104,
        );
        c.hk_enter_label = mk(
            label,
            "",
            dialog::SS_LEFT,
            IDC_HK_ENTER_LABEL,
            28,
            98,
            132,
            22,
        );
        c.hk_enter = mk(
            HOTKEY_CLASS,
            "",
            dialog::WS_TABSTOP,
            IDC_HK_ENTER,
            168,
            96,
            220,
            26,
        );
        c.hk_toggle_label = mk(
            label,
            "",
            dialog::SS_LEFT,
            IDC_HK_TOGGLE_LABEL,
            28,
            134,
            132,
            22,
        );
        c.hk_toggle = mk(
            HOTKEY_CLASS,
            "",
            dialog::WS_TABSTOP,
            IDC_HK_TOGGLE,
            168,
            132,
            220,
            26,
        );
        c.hk_hint = mk(label, "", dialog::SS_LEFT, IDC_HK_HINT, 28, 186, 364, 44);

        c.hotkeys_page = vec![
            c.hotkeys_enable,
            c.group_hotkeys,
            c.hk_enter_label,
            c.hk_enter,
            c.hk_toggle_label,
            c.hk_toggle,
            c.hk_hint,
        ];

        // --- Auto-Pin page ---
        c.autopin_enable = mk(
            button,
            "",
            dialog::BS_AUTOCHECKBOX | dialog::WS_TABSTOP,
            IDC_AUTOPIN_ENABLE,
            28,
            46,
            360,
            22,
        );
        c.group_autopin = mk(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_AUTOPIN,
            18,
            76,
            384,
            104,
        );
        c.autopin_delay_label = mk(
            label,
            "",
            dialog::SS_LEFT,
            IDC_AUTOPIN_DELAY_LABEL,
            28,
            98,
            132,
            22,
        );
        c.autopin_delay_edit = mk(
            edit,
            "",
            dialog::WS_TABSTOP | dialog::ES_NUMBER | dialog::ES_AUTOHSCROLL,
            IDC_AUTOPIN_DELAY_EDIT,
            168,
            96,
            80,
            24,
        );
        c.autopin_delay_spin = mk(
            windows::core::w!("msctls_updown32"),
            "",
            dialog::UDS_SETBUDDYINT | dialog::UDS_ARROWKEYS,
            IDC_AUTOPIN_DELAY_SPIN,
            248,
            96,
            20,
            24,
        );
        c.autopin_rules = mk(
            label,
            "",
            dialog::SS_LEFT,
            IDC_AUTOPIN_RULES,
            28,
            132,
            364,
            22,
        );
        c.autopin_hint = mk(
            label,
            "",
            dialog::SS_LEFT,
            IDC_AUTOPIN_HINT,
            28,
            186,
            364,
            44,
        );
        c.autopin_page = vec![
            c.autopin_enable,
            c.group_autopin,
            c.autopin_delay_label,
            c.autopin_delay_edit,
            c.autopin_delay_spin,
            c.autopin_rules,
            c.autopin_hint,
        ];

        // --- Language page ---
        c.lang_label = mk(label, "", dialog::SS_LEFT, IDC_LANG_LABEL, 28, 60, 136, 22);
        c.lang_combo = mk(
            windows::core::w!("COMBOBOX"),
            "",
            dialog::WS_TABSTOP | dialog::WS_VSCROLL | dialog::CBS_DROPDOWNLIST,
            IDC_LANG_COMBO,
            168,
            58,
            220,
            200,
        );
        c.lang_note = mk(label, "", dialog::SS_LEFT, IDC_LANG_NOTE, 28, 104, 364, 44);
        c.language_page = vec![c.lang_label, c.lang_combo, c.lang_note];

        // --- Buttons ---
        c.ok = mk(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            dialog::IDOK,
            228,
            292,
            84,
            28,
        );
        c.cancel = mk(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDCANCEL,
            320,
            292,
            84,
            28,
        );

        unsafe {
            SendMessageW(dlg, DM_SETDEFID, WPARAM(dialog::IDOK as usize), LPARAM(0));
            SendMessageW(
                c.track_spin,
                UDM_SETBUDDY,
                WPARAM(c.track_edit.0 as usize),
                LPARAM(0),
            );
            SendMessageW(c.track_spin, UDM_SETRANGE32, WPARAM(5), LPARAM(1000));
            SendMessageW(
                c.autopin_delay_spin,
                UDM_SETBUDDY,
                WPARAM(c.autopin_delay_edit.0 as usize),
                LPARAM(0),
            );
            SendMessageW(
                c.autopin_delay_spin,
                UDM_SETRANGE32,
                WPARAM(10),
                LPARAM(30000),
            );
        }

        self.controls = c;
        unsafe {
            // A hotkey needs at least one modifier.  With HKCOMB_NONE listed
            // as invalid the control substitutes the default modifier
            // (Ctrl) for a bare key, so the field shows "Ctrl + A" instead of
            // accepting a combination `commit` has to reject afterwards.  The
            // mask is the HKCOMB_* family, not HOTKEYF_*.
            for control in [self.controls.hk_enter, self.controls.hk_toggle] {
                SendMessageW(
                    control,
                    HKM_SETRULES,
                    WPARAM(HKCOMB_NONE as usize),
                    LPARAM(HOTKEYF_CONTROL as isize),
                );
            }
            install_hotkey_paint(self.controls.hk_enter);
            install_hotkey_paint(self.controls.hk_toggle);
            install_combo_paint(self.controls.lang_combo);
            install_combo_paint(self.controls.size_combo);
            install_tab_paint(self.controls.tab);
            for group in [
                self.controls.group_pin,
                self.controls.group_tray,
                self.controls.group_system,
                self.controls.group_hotkeys,
                self.controls.group_autopin,
            ] {
                install_groupbox_paint(group);
            }
            install_edit_paint(self.controls.track_edit);
            install_edit_paint(self.controls.autopin_delay_edit);
            install_updown_paint(self.controls.track_spin);
            install_updown_paint(self.controls.autopin_delay_spin);
            // Combo boxes and their dropdown lists get a CJK-capable face;
            // the dialog's Segoe UI leaves the drop list to a legacy bitmap
            // font (see `dialog::create_combo_font`).
            for combo in [self.controls.lang_combo, self.controls.size_combo] {
                dialog::set_font(combo, self.combo_font);
            }
            for button in [
                self.controls.ok,
                self.controls.cancel,
                self.controls.change_color,
            ] {
                dialog::install_button_hover(button);
            }
        }
        self.set_tab_items();
        self.load_values();
        self.show_page(0);
        self.apply_texts();
        self.apply_theme();
        self.ensure_z_order();
    }

    fn set_tab_items(&self) {
        for index in 0..4 {
            self.set_tab_item(index, true);
        }
        unsafe {
            SendMessageW(self.controls.tab, TCM_SETCURSEL, WPARAM(0), LPARAM(0));
        }
    }

    fn ensure_z_order(&self) {
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // The tab body is painted by the panel, which must sit above the
            // tab control but below every page control.
            let _ = SetWindowPos(self.controls.tab, HWND_BOTTOM, 0, 0, 0, 0, flags);
            let _ = SetWindowPos(self.controls.panel, HWND_TOP, 0, 0, 0, 0, flags);
            for control in self
                .controls
                .pins_page
                .iter()
                .chain(self.controls.autopin_page.iter())
                .chain(self.controls.hotkeys_page.iter())
                .chain(self.controls.language_page.iter())
            {
                let _ = SetWindowPos(*control, HWND_TOP, 0, 0, 0, 0, flags);
            }
            let _ = SetWindowPos(self.controls.ok, HWND_TOP, 0, 0, 0, 0, flags);
            let _ = SetWindowPos(self.controls.cancel, HWND_TOP, 0, 0, 0, 0, flags);
        }
    }

    fn set_tab_item(&self, index: usize, insert: bool) {
        let labels = [
            lang::get("opt_pins"),
            lang::get("opt_autopin"),
            lang::get("opt_hotkeys"),
            lang::get("opt_lang"),
        ];
        let mut text: Vec<u16> = labels[index].encode_utf16().collect();
        let item = TCITEMW {
            mask: TCIF_TEXT,
            pszText: windows::core::PWSTR(text.as_mut_ptr()),
            cchTextMax: text.len() as i32,
            ..Default::default()
        };
        unsafe {
            SendMessageW(
                self.controls.tab,
                if insert {
                    TCM_INSERTITEMW
                } else {
                    TCM_SETITEMW
                },
                WPARAM(index),
                LPARAM(&item as *const _ as isize),
            );
        }
    }

    fn load_values(&self) {
        let dlg = self.dlg;
        unsafe {
            let _ = SetDlgItemInt(dlg, IDC_TRACK_EDIT, self.cfg.track_rate, false);
            SendMessageW(
                self.controls.track_spin,
                UDM_SETPOS32,
                WPARAM(0),
                LPARAM(self.cfg.track_rate as isize),
            );
            check(self.controls.double_click, self.cfg.double_click_tray);
            check(self.controls.startup, is_startup());
            check(self.controls.hotkeys_enable, self.cfg.hotkeys_enabled);
            check(self.controls.autopin_enable, self.cfg.autopin_enabled);
            let _ = SetDlgItemInt(dlg, IDC_AUTOPIN_DELAY_EDIT, self.cfg.autopin_delay, false);
            SendMessageW(
                self.controls.autopin_delay_spin,
                UDM_SETPOS32,
                WPARAM(0),
                LPARAM(self.cfg.autopin_delay as isize),
            );
        }
        set_hotkey(self.controls.hk_enter, &self.cfg.hotkey_enter_pin);
        set_hotkey(self.controls.hk_toggle, &self.cfg.hotkey_toggle_pin);

        let enabled_rules = self.cfg.autopin_rules.iter().filter(|r| r.enabled).count();
        dialog::set_text(
            self.controls.autopin_rules,
            &lang::get_fmt("opt_autopin_rules_count", &enabled_rules.to_string()),
        );

        let combo = self.controls.lang_combo;
        unsafe {
            SendMessageW(combo, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
            for index in 0..3 {
                let text = dialog::wide(&language_label(index));
                SendMessageW(
                    combo,
                    CB_ADDSTRING,
                    WPARAM(0),
                    LPARAM(text.as_ptr() as isize),
                );
            }
            SendMessageW(
                combo,
                CB_SETCURSEL,
                WPARAM(language_index(&self.cfg.language) as usize),
                LPARAM(0),
            );
        }
    }

    fn apply_texts(&self) {
        dialog::set_text(self.dlg, &lang::get("options_title"));

        dialog::set_text(self.controls.color_label, &lang::get("opt_pin_color"));
        // The colour button stays accelerator-free; its label and the Tab
        // order reach it without clashing with the Cancel accelerator.
        dialog::set_text(self.controls.change_color, &lang::get("opt_change"));
        dialog::set_text(self.controls.track_label, &lang::get("opt_track_rate"));
        dialog::set_text(self.controls.track_ms, &lang::get("opt_ms"));
        dialog::set_text(self.controls.size_label, &lang::get("opt_pin_size"));
        let combo = self.controls.size_combo;
        unsafe {
            SendMessageW(combo, CB_RESETCONTENT, WPARAM(0), LPARAM(0));
            for key in [
                "opt_pin_size_small",
                "opt_pin_size_medium",
                "opt_pin_size_large",
            ] {
                let text = dialog::wide(&lang::get(key));
                SendMessageW(
                    combo,
                    CB_ADDSTRING,
                    WPARAM(0),
                    LPARAM(text.as_ptr() as isize),
                );
            }
            SendMessageW(
                combo,
                CB_SETCURSEL,
                WPARAM(pin_size_index(self.cfg.pin_size)),
                LPARAM(0),
            );
        }
        dialog::set_text(self.controls.group_tray, &lang::get("section_tray"));
        dialog::set_text(
            self.controls.double_click,
            &dialog::with_mnemonic(&lang::get("opt_double_click"), 'D'),
        );
        dialog::set_text(self.controls.group_system, &lang::get("section_system"));
        dialog::set_text(
            self.controls.startup,
            &dialog::with_mnemonic(&lang::get("opt_run_on_startup"), 'R'),
        );

        dialog::set_text(
            self.controls.hotkeys_enable,
            &dialog::with_mnemonic(&lang::get("opt_hotkeys_enable"), 'E'),
        );
        dialog::set_text(self.controls.group_hotkeys, &lang::get("section_hotkeys"));
        dialog::set_text(
            self.controls.hk_enter_label,
            &lang::get("opt_hotkey_new_pin"),
        );
        dialog::set_text(
            self.controls.hk_toggle_label,
            &lang::get("opt_hotkey_toggle"),
        );
        dialog::set_text(self.controls.hk_hint, &lang::get("opt_hotkey_hint"));

        dialog::set_text(
            self.controls.autopin_enable,
            &dialog::with_mnemonic(&lang::get("opt_autopin_enable"), 'A'),
        );
        dialog::set_text(self.controls.group_autopin, &lang::get("opt_autopin_rules"));
        dialog::set_text(
            self.controls.autopin_delay_label,
            &lang::get("opt_autopin_delay"),
        );
        dialog::set_text(self.controls.autopin_hint, &lang::get("opt_autopin_hint"));

        dialog::set_text(self.controls.lang_label, &lang::get("opt_ui_language"));
        dialog::set_text(self.controls.lang_note, &lang::get("opt_lang_note"));

        dialog::set_text(
            self.controls.ok,
            &dialog::with_mnemonic(&lang::get("btn_ok"), 'O'),
        );
        dialog::set_text(
            self.controls.cancel,
            &dialog::with_mnemonic(&lang::get("btn_cancel"), 'C'),
        );
    }

    fn apply_theme(&self) {
        let palette = self.brushes.palette;
        theme::apply_window_theme(self.dlg, palette.dark);
        for control in self.all_controls() {
            // The themed combo box always paints a light field; fall back to
            // the classic control so WM_CTLCOLOR brushes can darken it.
            if control == self.controls.lang_combo || control == self.controls.size_combo {
                theme::apply_control_theme(control, false);
            } else {
                theme::apply_control_theme(control, palette.dark);
            }
            unsafe {
                let _ = InvalidateRect(control, None, true);
            }
        }
        dialog_invalidate(self.dlg);
    }

    fn refresh_theme(&mut self) {
        self.brushes.recreate(Palette::current());
        self.recreate_swatch();
        self.apply_theme();
        dialog_invalidate(self.dlg);
    }

    fn recreate_swatch(&mut self) {
        if !self.swatch_brush.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.swatch_brush);
            }
        }
        self.swatch_brush = unsafe {
            windows::Win32::Graphics::Gdi::CreateSolidBrush(COLORREF(self.cfg.pin_color))
        };
    }

    fn show_page(&mut self, page: i32) {
        self.page = page.clamp(0, 3);
        for (index, controls) in [
            &self.controls.pins_page,
            &self.controls.autopin_page,
            &self.controls.hotkeys_page,
            &self.controls.language_page,
        ]
        .into_iter()
        .enumerate()
        {
            for control in controls {
                dialog::show(*control, index as i32 == self.page);
            }
        }
        let first = match self.page {
            0 => self.controls.change_color,
            1 => self.controls.autopin_enable,
            2 => self.controls.hotkeys_enable,
            _ => self.controls.lang_combo,
        };
        unsafe {
            let _ = SetFocus(first);
        }
    }

    fn layout(&self) {
        let d = self.dpi;
        let s = |v: i32| dialog::scale(v, d);
        let p = |control: HWND, x: i32, y: i32, w: i32, h: i32| {
            dialog::place(control, s(x), s(y), s(w), s(h));
        };

        p(self.controls.tab, 10, 10, 400, 270);
        let item_width = s(100);
        let item_height = s(24);
        unsafe {
            SendMessageW(
                self.controls.tab,
                TCM_SETITEMSIZE,
                WPARAM(0),
                LPARAM((item_height << 16 | item_width) as isize),
            );
        }
        self.fit_tab_width();
        // The panel paints the tab body.  `fit_tab_width` may widen the tab
        // past the 400-DLU design width, and the tab paints the uncovered
        // remainder with the classic light body colour, so cover the whole
        // tab client instead of a fixed 398-DLU rectangle.
        let mut tab_rect = RECT::default();
        let _ = unsafe { GetWindowRect(self.controls.tab, &mut tab_rect) };
        dialog::place(
            self.controls.panel,
            s(10),
            s(38),
            (tab_rect.right - tab_rect.left).max(s(400)),
            s(242),
        );

        p(self.controls.group_pin, 18, 44, 384, 108);
        p(self.controls.color_label, 28, 62, 104, 22);
        p(self.controls.swatch, 136, 60, 46, 22);
        p(self.controls.change_color, 192, 59, 102, 24);
        p(self.controls.track_label, 28, 92, 100, 22);
        p(self.controls.track_edit, 136, 90, 58, 24);
        p(self.controls.track_spin, 194, 90, 20, 24);
        p(self.controls.track_ms, 220, 92, 60, 22);
        p(self.controls.size_label, 28, 120, 100, 22);
        p(self.controls.size_combo, 136, 118, 120, 200);
        p(self.controls.group_tray, 18, 160, 384, 56);
        p(self.controls.double_click, 28, 180, 364, 22);
        p(self.controls.group_system, 18, 224, 384, 48);
        p(self.controls.startup, 28, 240, 340, 22);

        p(self.controls.hotkeys_enable, 28, 46, 300, 22);
        p(self.controls.group_hotkeys, 18, 76, 384, 104);
        p(self.controls.hk_enter_label, 28, 98, 132, 22);
        p(self.controls.hk_enter, 168, 96, 220, 26);
        p(self.controls.hk_toggle_label, 28, 134, 132, 22);
        p(self.controls.hk_toggle, 168, 132, 220, 26);
        p(self.controls.hk_hint, 28, 186, 364, 44);

        p(self.controls.autopin_enable, 28, 46, 360, 22);
        p(self.controls.group_autopin, 18, 76, 384, 104);
        p(self.controls.autopin_delay_label, 28, 98, 132, 22);
        p(self.controls.autopin_delay_edit, 168, 96, 80, 24);
        p(self.controls.autopin_delay_spin, 248, 96, 20, 24);
        p(self.controls.autopin_rules, 28, 132, 364, 22);
        p(self.controls.autopin_hint, 28, 186, 364, 58);

        p(self.controls.lang_label, 28, 60, 136, 22);
        p(self.controls.lang_combo, 168, 58, 220, 200);
        p(self.controls.lang_note, 28, 104, 364, 44);

        p(self.controls.ok, 228, 292, 84, 28);
        p(self.controls.cancel, 320, 292, 84, 28);
    }

    /// Shrink the tab control to the width of its tabs so no light
    /// header strip remains to the right of them.
    fn fit_tab_width(&self) {
        let tab = self.controls.tab;
        let mut rect = RECT::default();
        let ok = unsafe {
            SendMessageW(
                tab,
                TCM_GETITEMRECT,
                WPARAM(3),
                LPARAM(&mut rect as *mut _ as isize),
            )
            .0 != 0
        };
        if !ok || rect.right <= 0 {
            return;
        }
        let width = rect.right + dialog::scale(8, self.dpi);
        unsafe {
            let _ = SetWindowPos(
                tab,
                HWND_TOP,
                dialog::scale(10, self.dpi),
                dialog::scale(10, self.dpi),
                width,
                dialog::scale(238, self.dpi),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn handle_command(&mut self, id: i32) -> bool {
        match id {
            dialog::IDOK => {
                self.commit();
                true
            }
            IDCANCEL => {
                dialog::close(self.dlg);
                true
            }
            IDC_CHANGE_COLOR => {
                if let Some(bgr) = pick_color(self.dlg, self.cfg.pin_color) {
                    self.cfg.pin_color = bgr;
                    self.recreate_swatch();
                    dialog_invalidate(self.controls.swatch);
                }
                true
            }
            _ => false,
        }
    }

    fn draw_tab_item(&self, item: &DRAWITEMSTRUCT) {
        let index = item.itemID as i32;
        if !(0..4).contains(&index) {
            dialog::fill_solid(item.hDC, &item.rcItem, self.brushes.palette.window_bg);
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
        let palette = self.brushes.palette;
        let dpi = self.dpi;
        let _font = dialog::ControlFont::select(tab, hdc);
        let background = if selected {
            palette.window_bg
        } else {
            palette.button_bg
        };
        dialog::fill_solid(hdc, item, background);
        outline_rect(hdc, item, palette.border);
        if selected {
            // Win11-style accent underline on the active tab.
            let width = (item.right - item.left) * 3 / 5;
            let cx = (item.left + item.right) / 2;
            let bar = RECT {
                left: cx - width / 2,
                top: item.bottom - dialog::scale(3, dpi).max(2),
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
        let mut text = dialog::wide(&labels[index as usize]);
        let text_len = text.len().saturating_sub(1);
        let mut rect = *item;
        rect.left += dialog::scale(4, dpi);
        rect.right -= dialog::scale(4, dpi);
        unsafe {
            SetTextColor(
                hdc,
                COLORREF(if selected {
                    palette.text
                } else {
                    palette.secondary_text
                }),
            );
            SetBkMode(hdc, TRANSPARENT);
            let _ = DrawTextW(
                hdc,
                &mut text[..text_len],
                &mut rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            if focused {
                let mut focus = *item;
                let inset = dialog::scale(3, dpi);
                focus.left += inset;
                focus.top += inset;
                focus.right -= inset;
                focus.bottom -= inset;
                let _ = DrawFocusRect(hdc, &focus);
            }
        }
    }

    fn commit(&mut self) {
        let rate = unsafe { GetDlgItemInt(self.dlg, IDC_TRACK_EDIT, None, false) };
        if !(5..=1000).contains(&rate) {
            dialog::message_box(self.dlg, &lang::get("err_track_rate"), true);
            unsafe {
                let _ = SetFocus(self.controls.track_edit);
            }
            return;
        }

        let enter = read_hotkey(self.controls.hk_enter);
        let toggle = read_hotkey(self.controls.hk_toggle);
        if [&enter, &toggle]
            .iter()
            .any(|hotkey| hotkey.vk != 0 && hotkey.modifiers == 0)
        {
            dialog::message_box(self.dlg, &lang::get("err_hotkey_format"), true);
            return;
        }
        if enter.vk != 0 && enter == toggle {
            // The second RegisterHotKey for the same combination always fails,
            // so one of the two actions would silently stop working.
            dialog::message_box(self.dlg, &lang::get("err_hotkey_duplicate"), true);
            unsafe {
                let _ = SetFocus(self.controls.hk_toggle);
            }
            return;
        }

        let mut cfg = self.cfg.clone();
        cfg.track_rate = rate;
        let selected_size = unsafe {
            SendMessageW(self.controls.size_combo, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 as i32
        };
        cfg.pin_size = pin_size_dip(selected_size);
        cfg.double_click_tray = checked(self.controls.double_click);
        let startup = checked(self.controls.startup);
        cfg.run_on_startup = startup;
        cfg.hotkeys_enabled = checked(self.controls.hotkeys_enable);
        cfg.autopin_enabled = checked(self.controls.autopin_enable);
        // The delay only matters while Auto-Pin is on, and the spin control
        // already limits the field; clamp the typed value to the same range.
        cfg.autopin_delay = unsafe { GetDlgItemInt(self.dlg, IDC_AUTOPIN_DELAY_EDIT, None, false) }
            .clamp(10, 30000);
        cfg.hotkey_enter_pin = enter;
        cfg.hotkey_toggle_pin = toggle;
        let selected = unsafe {
            SendMessageW(self.controls.lang_combo, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0 as i32
        };
        cfg.language = language_code(if selected < 0 { 0 } else { selected });

        // The Run key is the source of truth: only touch it when the checkbox
        // actually changed, and stop when it cannot be written instead of
        // saving a flag that is not in the registry.
        let startup_changed = startup != is_startup();
        if startup_changed && !set_startup(startup) {
            dialog::message_box(self.dlg, &lang::get("err_startup"), true);
            return;
        }
        if cfg.save().is_err() {
            if startup_changed {
                let _ = set_startup(!startup);
            }
            dialog::message_box(self.dlg, &lang::get("err_save_config"), true);
            return;
        }

        self.result = Some(cfg);
        dialog::close(self.dlg);
    }
}

impl Drop for OptionsState {
    fn drop(&mut self) {
        if !self.swatch_brush.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.swatch_brush);
            }
        }
        dialog::destroy_font(self.font);
        dialog::destroy_font(self.combo_font);
        dialog::destroy_font(self.icon_font);
    }
}

// --- Entry point ---

pub fn show(parent: HWND, cfg: &Config) -> Option<Config> {
    let style = dialog::WS_POPUP | dialog::WS_CAPTION | dialog::WS_SYSMENU | dialog::DS_MODALFRAME;
    let template = DialogTemplate::new(
        style | dialog::DS_SETFONT,
        dialog::WS_EX_DLGMODALFRAME | dialog::WS_EX_CONTROLPARENT,
        260,
        190,
    );
    let state = Box::new(OptionsState::new(cfg.clone()));
    let state_ptr = Box::into_raw(state);

    let Some(dlg) = dialog::create_dialog(
        &template,
        parent,
        Some(options_proc),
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
        state.dlg = dlg;
        let dpi = GetDpiForWindow(dlg).max(96);
        state.set_dpi(dpi);
        state.layout();
        let _ = ShowWindow(dlg, SW_SHOW);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(dlg);
        let _ = SetFocus(state.controls.change_color);
    }

    let quit = dialog::run_modal_loop(dlg);
    dialog::close(dlg);

    let mut state = unsafe { Box::from_raw(state_ptr) };
    let result = state.result.take();
    if !quit {
        // The application is shutting down; do not apply new options.
        return None;
    }
    result
}

fn dialog_invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(hwnd, None, true);
    }
}

// --- Window procedure ---

unsafe extern "system" fn options_proc(
    dlg: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    if msg == WM_INITDIALOG {
        let state = lparam.0 as *mut OptionsState;
        if state.is_null() {
            return 0;
        }
        dialog::set_state(dlg, state as *mut c_void);
        let state = &mut *state;
        state.dlg = dlg;
        state.dpi = GetDpiForWindow(dlg).max(96);
        state.font = dialog::create_ui_font(state.dpi, false);
        state.combo_font = dialog::create_combo_font(state.dpi);
        state.icon_font = dialog::create_icon_font(state.dpi);
        state.recreate_swatch();
        state.create_controls();
        state.layout();
        return 1;
    }

    let ptr = dialog::state_ptr::<OptionsState>(dlg);
    if ptr.is_null() {
        return 0;
    }
    let state = &mut *ptr;

    match msg {
        WM_COMMAND => {
            let id = (wparam.0 as u32 & 0xFFFF) as i32;
            if state.handle_command(id) { 1 } else { 0 }
        }
        WM_NOTIFY => {
            let hdr = &*(lparam.0 as *const NMHDR);
            if hdr.code == TCN_SELCHANGE {
                let index =
                    SendMessageW(state.controls.tab, TCM_GETCURSEL, WPARAM(0), LPARAM(0)).0 as i32;
                state.show_page(index);
            }
            0
        }
        WM_DRAWITEM => {
            let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
            match item.CtlID as i32 {
                IDC_TAB => state.draw_tab_item(item),
                id if id == dialog::IDOK || id == IDCANCEL || id == IDC_CHANGE_COLOR => {
                    let text = dialog::window_text(item.hwndItem);
                    dialog::draw_push_button(
                        item.hDC,
                        item.hwndItem,
                        &item.rcItem,
                        &text,
                        item.itemState.0,
                        &state.brushes.palette,
                    );
                }
                _ => {}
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
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let control = HWND(lparam.0 as *mut c_void);
            let palette = state.brushes.palette;
            SetTextColor(hdc, COLORREF(palette.text));
            SetBkColor(hdc, COLORREF(palette.window_bg));
            if control == state.controls.swatch {
                SetBkColor(hdc, COLORREF(state.cfg.pin_color));
                return state.swatch_brush.0 as isize;
            }
            state.brushes.window().0 as isize
        }
        WM_CTLCOLORDLG => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let palette = state.brushes.palette;
            SetTextColor(hdc, COLORREF(palette.text));
            SetBkColor(hdc, COLORREF(palette.window_bg));
            state.brushes.window().0 as isize
        }
        WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let control = HWND(lparam.0 as *mut c_void);
            let palette = state.brushes.palette;
            SetTextColor(hdc, COLORREF(palette.text));
            let is_push = control == state.controls.ok
                || control == state.controls.cancel
                || control == state.controls.change_color;
            if is_push {
                SetBkColor(hdc, COLORREF(palette.button_bg));
                state.brushes.button().0 as isize
            } else {
                SetBkColor(hdc, COLORREF(palette.window_bg));
                state.brushes.window().0 as isize
            }
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSCROLLBAR => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let palette = state.brushes.palette;
            SetTextColor(hdc, COLORREF(palette.text));
            SetBkColor(hdc, COLORREF(palette.control_bg));
            state.brushes.control().0 as isize
        }
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let mut rect = RECT::default();
            if GetClientRect(dlg, &mut rect).is_ok() {
                FillRect(hdc, &rect, state.brushes.window());
            }
            1
        }
        WM_CLOSE => {
            dialog::close(dlg);
            0
        }
        WM_DESTROY => 0,
        _ => 0,
    }
}

// --- Helpers ---

fn language_label(index: i32) -> String {
    match index {
        0 => lang::get("opt_language_system"),
        2 => "简体中文".to_string(),
        _ => "English".to_string(),
    }
}

/// Pin edge lengths the dialog offers, in DIPs.  The pin is drawn at this size
/// scaled by the target window's DPI; the values sit below a typical title bar
/// so the marker reads as decoration rather than as a second close button.
const PIN_SIZES: [u32; 3] = [16, 24, 32];

/// Combo index for a configured size, rounding to the nearest offered value so
/// a hand-edited `config.json` still shows a sensible selection.
fn pin_size_index(dip: u32) -> usize {
    let mut best = 0;
    let mut best_delta = u32::MAX;
    for (index, size) in PIN_SIZES.iter().enumerate() {
        let delta = size.abs_diff(dip);
        if delta < best_delta {
            best = index;
            best_delta = delta;
        }
    }
    best
}

fn pin_size_dip(index: i32) -> u32 {
    PIN_SIZES
        .get(index as usize)
        .copied()
        .unwrap_or(PIN_SIZES[1])
}

fn language_index(code: &str) -> i32 {
    if code.is_empty() {
        0
    } else if code.starts_with("zh") {
        2
    } else {
        1
    }
}

fn language_code(index: i32) -> String {
    match index {
        0 => String::new(),
        2 => "zh-CN".to_string(),
        _ => "en".to_string(),
    }
}

fn checked(control: HWND) -> bool {
    unsafe { SendMessageW(control, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 as u32 == BST_CHECKED.0 }
}

fn check(control: HWND, value: bool) {
    unsafe {
        SendMessageW(
            control,
            BM_SETCHECK,
            WPARAM(if value {
                BST_CHECKED.0 as usize
            } else {
                BST_UNCHECKED.0 as usize
            }),
            LPARAM(0),
        );
    }
}

fn set_hotkey(control: HWND, hotkey: &HotkeyDef) {
    let packed = hotkey_to_control(hotkey);
    unsafe {
        SendMessageW(control, HKM_SETHOTKEY, WPARAM(packed as usize), LPARAM(0));
    }
}

fn hotkey_to_control(hotkey: &HotkeyDef) -> u32 {
    let mut flags = 0u32;
    if hotkey.modifiers & 0x0004 != 0 {
        flags |= HOTKEYF_SHIFT;
    }
    if hotkey.modifiers & 0x0002 != 0 {
        flags |= HOTKEYF_CONTROL;
    }
    if hotkey.modifiers & 0x0001 != 0 {
        flags |= HOTKEYF_ALT;
    }
    ((flags & 0xFF) << 8) | (hotkey.vk & 0xFF)
}

fn read_hotkey(control: HWND) -> HotkeyDef {
    let raw = unsafe { SendMessageW(control, HKM_GETHOTKEY, WPARAM(0), LPARAM(0)) }.0 as u32;
    hotkey_from_control(raw)
}

fn hotkey_from_control(raw: u32) -> HotkeyDef {
    let vk = raw & 0xFF;
    let flags = (raw >> 8) & 0xFF;
    if vk == 0 {
        return HotkeyDef::none();
    }
    let mut modifiers = 0u32;
    if flags & HOTKEYF_CONTROL != 0 {
        modifiers |= 0x0002;
    }
    if flags & HOTKEYF_ALT != 0 {
        modifiers |= 0x0001;
    }
    if flags & HOTKEYF_SHIFT != 0 {
        modifiers |= 0x0004;
    }
    HotkeyDef { vk, modifiers }
}

/// Ask for a new pin colour.
///
/// The config already stores the colour in `0x00BBGGRR` — the same layout as
/// `COLORREF` — so the value goes to and from `ChooseColorW` unchanged.  A
/// channel swap here used to make the dialog open on the wrong colour and turn
/// a picked red into a blue pin.
fn pick_color(owner: HWND, current: u32) -> Option<u32> {
    let mut custom = [COLORREF(0); 16];
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(current),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut cc).as_bool() } {
        Some(cc.rgbResult.0)
    } else {
        None
    }
}

/// Whether DeskPins is registered to start with Windows.
///
/// The Run key is the only authority here: the stored configuration can be
/// out of date when the entry was removed or added by other means.
fn is_startup() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let key = dialog::wide(RUN_KEY);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(key.as_ptr()),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let name = dialog::wide("DeskPins");
        let mut size = 0u32;
        let present = RegQueryValueExW(
            hkey,
            PCWSTR::from_raw(name.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        present
    }
}

/// Add or remove the Run entry.  Returns `false` when the registry could not
/// be written, so the caller can tell the user instead of silently claiming
/// the setting took effect.
fn set_startup(enable: bool) -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let key = dialog::wide(RUN_KEY);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(key.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let ok;
        let name = dialog::wide("DeskPins");
        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let quoted = format!("\"{}\"", exe.display());
                let mut utf16: Vec<u16> = quoted.encode_utf16().collect();
                // REG_SZ includes the terminating null.
                utf16.push(0);
                let bytes = std::slice::from_raw_parts(
                    utf16.as_ptr() as *const u8,
                    utf16.len() * std::mem::size_of::<u16>(),
                );
                ok = RegSetValueExW(
                    hkey,
                    PCWSTR::from_raw(name.as_ptr()),
                    0,
                    REG_SZ,
                    Some(bytes),
                )
                .is_ok();
            } else {
                ok = false;
            }
        } else {
            // Deleting a missing value returns ERROR_FILE_NOT_FOUND, which is
            // already the desired state.
            let result = RegDeleteValueW(hkey, PCWSTR::from_raw(name.as_ptr()));
            ok = result.is_ok() || result == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
        }
        let _ = RegCloseKey(hkey);
        ok
    }
}

// --- Tab header painting ---

unsafe fn install_tab_paint(hwnd: HWND) {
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
                    unsafe { FillRect(hdc, &rect, state.brushes.window()) };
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
    dialog::fill_solid(hdc, &client, state.brushes.palette.window_bg);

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

unsafe fn install_groupbox_paint(hwnd: HWND) {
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
    let palette = state.brushes.palette;
    let dpi = state.dpi;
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
    let edge = dialog::scale(1, dpi).max(1);
    dialog::fill_solid(
        hdc,
        &RECT {
            left: rect.left,
            top,
            right: rect.right,
            bottom: top + edge,
        },
        border,
    );
    dialog::fill_solid(
        hdc,
        &RECT {
            left: rect.left,
            top: rect.bottom - edge,
            right: rect.right,
            bottom: rect.bottom,
        },
        border,
    );
    dialog::fill_solid(
        hdc,
        &RECT {
            left: rect.left,
            top: top + edge,
            right: rect.left + edge,
            bottom: rect.bottom - edge,
        },
        border,
    );
    dialog::fill_solid(
        hdc,
        &RECT {
            left: rect.right - edge,
            top: top + edge,
            right: rect.right,
            bottom: rect.bottom - edge,
        },
        border,
    );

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
        unsafe {
            SetTextColor(hdc, COLORREF(palette.secondary_text));
            SetBkMode(hdc, TRANSPARENT);
            let _ = DrawTextW(
                hdc,
                &mut text[..len],
                &mut label,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }

    let _ = unsafe { EndPaint(hwnd, &paint) };
}

// --- Edit field border ---

unsafe fn install_edit_paint(hwnd: HWND) {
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
        apply_edit_margins(hwnd, state.dpi);
    }
}

/// Inset the text in a numeric field from the frame; the combo box painter
/// uses the same kind of padding, so both line up.
unsafe fn apply_edit_margins(hwnd: HWND, dpi: u32) {
    let left = dialog::scale(7, dpi);
    let right = dialog::scale(4, dpi);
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

/// Draw a 1px outline just inside `rect`.
fn outline_rect(hdc: HDC, rect: &RECT, color: u32) {
    let edge = 1;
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
        state.brushes.palette.accent
    } else {
        state.brushes.palette.border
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
        dialog::fill_solid(hdc, &strip, state.brushes.palette.control_bg);
    }
    outline_rect(hdc, &window, color);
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

unsafe fn install_updown_paint(hwnd: HWND) {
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
                    unsafe { FillRect(hdc, &rect, state.brushes.control()) };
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
    let palette = state.brushes.palette;
    let dpi = state.dpi;
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    let mut rect = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    if rect.right <= rect.left || rect.bottom <= rect.top {
        let _ = unsafe { EndPaint(hwnd, &paint) };
        return;
    }

    dialog::fill_solid(hdc, &rect, palette.control_bg);
    let edge = dialog::scale(1, dpi).max(1);
    let border = palette.border;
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
        dialog::fill_solid(hdc, &line, border);
    }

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
            dialog::scale(3, state.dpi).max(2),
            dialog::scale(2, state.dpi).max(1),
            up,
            color,
        );
        return;
    }
    let mut glyph = [if up { 0xE70E_u16 } else { 0xE70D_u16 }]; // ChevronUp / ChevronDown
    let mut area = *rect;
    unsafe {
        let previous = SelectObject(hdc, HGDIOBJ(state.icon_font.0));
        SetTextColor(hdc, COLORREF(color));
        SetBkMode(hdc, TRANSPARENT);
        let _ = DrawTextW(
            hdc,
            &mut glyph,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        let _ = SelectObject(hdc, previous);
    }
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

unsafe fn install_hotkey_paint(hwnd: HWND) {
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
                    FillRect(hdc, &rect, state.brushes.control());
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
    let _font = dialog::ControlFont::select(hwnd, hdc);
    let mut rect = RECT::default();
    let _ = GetClientRect(hwnd, &mut rect);
    FillRect(hdc, &rect, state.brushes.control());

    let focused = GetFocus() == hwnd;
    let border = if focused {
        state.brushes.palette.accent
    } else {
        state.brushes.palette.border
    };
    let mut line = rect;
    line.bottom = line.top + 1;
    dialog::fill_solid(hdc, &line, border);
    line = rect;
    line.top = line.bottom - 1;
    dialog::fill_solid(hdc, &line, border);
    line = rect;
    line.right = line.left + 1;
    dialog::fill_solid(hdc, &line, border);
    line = rect;
    line.left = line.right - 1;
    dialog::fill_solid(hdc, &line, border);

    let font = HFONT(SendMessageW(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0)).0 as *mut c_void);
    let previous_font = if font.is_invalid() {
        None
    } else {
        Some(SelectObject(hdc, font))
    };

    let text = hotkey_text(hwnd);
    let mut text_wide = dialog::wide(&text);
    let text_len = text_wide.len().saturating_sub(1);
    let mut text_rect = rect;
    text_rect.left += dialog::scale(5, state.dpi);
    text_rect.right -= dialog::scale(2, state.dpi);
    SetTextColor(hdc, COLORREF(state.brushes.palette.text));
    SetBkMode(hdc, TRANSPARENT);
    let _ = DrawTextW(
        hdc,
        &mut text_wide[..text_len],
        &mut text_rect,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    if let Some(previous_font) = previous_font {
        SelectObject(hdc, previous_font);
    }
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

unsafe fn install_combo_paint(hwnd: HWND) {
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
    let dpi = options_state(combo).map(|state| state.dpi).unwrap_or(96);
    let item_height = dialog::scale(20, dpi);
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
                    FillRect(hdc, &rect, state.brushes.control());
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
    let palette = state.brushes.palette;
    let dpi = state.dpi;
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
        dialog::scale(8, dpi),
        palette.control_bg,
        border_color,
    );

    let arrow_width = dialog::scale(20, dpi);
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
    let mut text_wide = dialog::wide(&text);
    let text_len = text_wide.len().saturating_sub(1);
    let mut text_rect = rect;
    text_rect.left += dialog::scale(8, dpi);
    text_rect.right = arrow_rect.left - dialog::scale(2, dpi);
    // The painter owns the whole field, so the font the control holds has to
    // be selected here; otherwise GDI falls back to the system font.
    let control_font =
        unsafe { HFONT(SendMessageW(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0)).0 as *mut c_void) };
    let previous_font = unsafe {
        if control_font.is_invalid() {
            HGDIOBJ::default()
        } else {
            SelectObject(hdc, HGDIOBJ(control_font.0))
        }
    };
    unsafe {
        SetTextColor(hdc, COLORREF(palette.text));
        SetBkMode(hdc, TRANSPARENT);
        let _ = DrawTextW(
            hdc,
            &mut text_wide[..text_len],
            &mut text_rect,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        if !previous_font.is_invalid() {
            let _ = SelectObject(hdc, previous_font);
        }
    }
    let _ = EndPaint(hwnd, &paint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_control_round_trip() {
        let hotkeys = [
            HotkeyDef {
                vk: 0x7A,
                modifiers: 0x0002,
            },
            HotkeyDef {
                vk: 0x7B,
                modifiers: 0x0001 | 0x0002 | 0x0004,
            },
            HotkeyDef::none(),
        ];
        for hotkey in hotkeys {
            let packed = hotkey_to_control(&hotkey);
            assert_eq!(packed & 0xFF, hotkey.vk & 0xFF);
            assert_eq!(hotkey_from_control(packed), hotkey);
        }
    }

    #[test]
    fn language_selection_maps_to_config_codes() {
        assert_eq!(language_index(""), 0);
        assert_eq!(language_index("zh-CN"), 2);
        assert_eq!(language_index("en"), 1);
        assert_eq!(language_code(0), "");
        assert_eq!(language_code(1), "en");
        assert_eq!(language_code(2), "zh-CN");
    }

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
