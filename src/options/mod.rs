//! Native Options dialog: a real Win32 dialog with a tab control and three
//! pages (Pins / Hotkeys / Language).

mod paint;
mod rules;

use self::paint::{
    apply_edit_margins, install_combo_paint, install_edit_paint, install_groupbox_paint,
    install_hotkey_paint, install_tab_paint, install_updown_paint,
};
use crate::config::{Config, HotkeyDef};
use crate::dialog::{self, DialogHost, DialogTemplate, IDCANCEL};
use crate::lang;
use crate::theme::{self, Palette};
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBRUSH, HDC, HFONT, InvalidateRect};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, DRAWITEMSTRUCT, HKCOMB_NONE, HKM_GETHOTKEY, HKM_SETHOTKEY,
    HKM_SETRULES, HOTKEY_CLASS, HOTKEYF_ALT, HOTKEYF_CONTROL, HOTKEYF_SHIFT, LVS_NOCOLUMNHEADER,
    LVS_REPORT, LVS_SHOWSELALWAYS, NMHDR, TCIF_TEXT, TCITEMW, TCM_GETCURSEL, TCM_GETITEMRECT,
    TCM_INSERTITEMW, TCM_SETCURSEL, TCM_SETITEMSIZE, TCM_SETITEMW, TCN_SELCHANGE, UDM_SETBUDDY,
    UDM_SETPOS32, UDM_SETRANGE32,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL,
    GetDlgCtrlID, GetDlgItemInt, GetWindowRect, HWND_BOTTOM, HWND_TOP, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetDlgItemInt, SetWindowPos, ShowWindow,
    WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DPICHANGED, WM_DRAWITEM, WM_INITDIALOG,
    WM_NOTIFY, WM_SETTINGCHANGE,
};
use windows::core::PCWSTR;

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
const IDC_AUTOPIN_DELAY_LABEL: i32 = 152;
const IDC_AUTOPIN_DELAY_EDIT: i32 = 153;
const IDC_AUTOPIN_DELAY_SPIN: i32 = 154;
const IDC_AUTOPIN_HINT: i32 = 156;
const IDC_RULE_LIST: i32 = 157;
const IDC_RULE_ADD: i32 = 158;
const IDC_RULE_EDIT: i32 = 159;
const IDC_RULE_REMOVE: i32 = 160;
const IDC_RULE_UP: i32 = 161;
const IDC_RULE_DOWN: i32 = 162;

const IDC_LANG_LABEL: i32 = 140;
const IDC_LANG_COMBO: i32 = 141;
const IDC_LANG_NOTE: i32 = 142;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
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
    autopin_delay_label: HWND,
    autopin_delay_edit: HWND,
    autopin_delay_spin: HWND,
    rules_list: HWND,
    rule_add: HWND,
    rule_edit: HWND,
    rule_remove: HWND,
    rule_up: HWND,
    rule_down: HWND,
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
    host: DialogHost,
    cfg: Config,
    result: Option<Config>,
    combo_font: HFONT,
    icon_font: HFONT,
    swatch_brush: HBRUSH,
    controls: Controls,
    page: i32,
}

impl OptionsState {
    fn new(cfg: Config) -> Self {
        Self {
            host: DialogHost::placeholder(),
            cfg,
            result: None,
            combo_font: HFONT::default(),
            icon_font: HFONT::default(),
            swatch_brush: HBRUSH::default(),
            controls: Controls::default(),
            page: 0,
        }
    }

    fn set_dpi(&mut self, dpi: u32) {
        let controls = self.all_controls();
        if !self.host.set_dpi(dpi, &controls) {
            return;
        }
        let old = (self.combo_font, self.icon_font);
        self.combo_font = dialog::create_combo_font(self.host.dpi);
        self.icon_font = dialog::create_icon_font(self.host.dpi);
        for combo in [
            self.controls.lang_combo,
            self.controls.size_combo,
            self.controls.rules_list,
        ] {
            dialog::set_font(combo, self.combo_font);
        }
        for edit in [self.controls.track_edit, self.controls.autopin_delay_edit] {
            unsafe { apply_edit_margins(edit, self.host.dpi) };
        }
        dialog::destroy_font(old.0);
        dialog::destroy_font(old.1);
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
        let dlg = self.host.dlg;
        let font = self.host.font;
        let dpi = self.host.dpi;
        let mut c = Controls::default();

        let children = dialog::Children::new(dlg, font, dpi);

        let group = windows::core::w!("BUTTON");
        let label = windows::core::w!("STATIC");
        let button = windows::core::w!("BUTTON");
        let edit = windows::core::w!("EDIT");

        c.tab = children.create(
            windows::core::w!("SysTabControl32"),
            "",
            dialog::WS_TABSTOP
                | dialog::TCS_HOTTRACK
                | dialog::TCS_OWNERDRAWFIXED
                | dialog::TCS_FIXEDWIDTH,
            IDC_TAB,
            (10, 10, 400, 270),
        );
        c.panel = children.create(
            label,
            " ",
            dialog::SS_LEFT | dialog::WS_CLIPSIBLINGS,
            IDC_PAGE_PANEL,
            (11, 38, 398, 241),
        );

        // --- Pins page ---
        c.group_pin = children.create(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_PIN,
            (18, 44, 384, 108),
        );
        c.color_label = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_COLOR_LABEL,
            (28, 62, 104, 22),
        );
        c.swatch = children.create(
            label,
            "",
            dialog::SS_SUNKEN,
            IDC_COLOR_SWATCH,
            (136, 60, 46, 22),
        );
        c.change_color = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDC_CHANGE_COLOR,
            (192, 59, 102, 24),
        );
        c.track_label = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_TRACK_LABEL,
            (28, 92, 100, 22),
        );
        c.track_edit = children.create(
            edit,
            "",
            dialog::WS_TABSTOP | dialog::ES_NUMBER | dialog::ES_AUTOHSCROLL,
            IDC_TRACK_EDIT,
            (136, 90, 58, 24),
        );
        c.track_spin = children.create(
            windows::core::w!("msctls_updown32"),
            "",
            dialog::UDS_SETBUDDYINT | dialog::UDS_ARROWKEYS,
            IDC_TRACK_SPIN,
            (194, 90, 20, 24),
        );
        c.track_ms = children.create(label, "", dialog::SS_LEFT, IDC_TRACK_MS, (220, 92, 60, 22));
        c.size_label = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_SIZE_LABEL,
            (28, 120, 100, 22),
        );
        c.size_combo = children.create(
            windows::core::w!("COMBOBOX"),
            "",
            dialog::WS_TABSTOP | dialog::WS_VSCROLL | dialog::CBS_DROPDOWNLIST,
            IDC_SIZE_COMBO,
            (136, 118, 120, 200),
        );
        c.group_tray = children.create(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_TRAY,
            (18, 160, 384, 56),
        );
        c.double_click = children.create(
            button,
            "",
            dialog::BS_AUTOCHECKBOX | dialog::WS_TABSTOP,
            IDC_DOUBLE_CLICK,
            (28, 180, 364, 22),
        );
        c.group_system = children.create(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_SYSTEM,
            (18, 224, 384, 48),
        );
        c.startup = children.create(
            button,
            "",
            dialog::BS_AUTOCHECKBOX | dialog::WS_TABSTOP,
            IDC_STARTUP,
            (28, 240, 340, 22),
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
        c.hotkeys_enable = children.create(
            button,
            "",
            dialog::BS_AUTOCHECKBOX | dialog::WS_TABSTOP,
            IDC_HOTKEYS_ENABLE,
            (28, 46, 300, 22),
        );
        c.group_hotkeys = children.create(
            group,
            "",
            dialog::BS_GROUPBOX,
            IDC_GROUP_HOTKEYS,
            (18, 76, 384, 104),
        );
        c.hk_enter_label = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_HK_ENTER_LABEL,
            (28, 98, 132, 22),
        );
        c.hk_enter = children.create(
            HOTKEY_CLASS,
            "",
            dialog::WS_TABSTOP,
            IDC_HK_ENTER,
            (168, 96, 220, 26),
        );
        c.hk_toggle_label = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_HK_TOGGLE_LABEL,
            (28, 134, 132, 22),
        );
        c.hk_toggle = children.create(
            HOTKEY_CLASS,
            "",
            dialog::WS_TABSTOP,
            IDC_HK_TOGGLE,
            (168, 132, 220, 26),
        );
        c.hk_hint = children.create(label, "", dialog::SS_LEFT, IDC_HK_HINT, (28, 186, 364, 44));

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
        c.autopin_enable = children.create(
            button,
            "",
            dialog::BS_AUTOCHECKBOX | dialog::WS_TABSTOP,
            IDC_AUTOPIN_ENABLE,
            (28, 46, 360, 22),
        );
        c.autopin_delay_label = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_AUTOPIN_DELAY_LABEL,
            (28, 74, 104, 22),
        );
        c.autopin_delay_edit = children.create(
            edit,
            "",
            dialog::WS_TABSTOP | dialog::ES_NUMBER | dialog::ES_AUTOHSCROLL,
            IDC_AUTOPIN_DELAY_EDIT,
            (136, 72, 70, 24),
        );
        c.autopin_delay_spin = children.create(
            windows::core::w!("msctls_updown32"),
            "",
            dialog::UDS_SETBUDDYINT | dialog::UDS_ARROWKEYS,
            IDC_AUTOPIN_DELAY_SPIN,
            (206, 72, 20, 24),
        );
        c.rules_list = children.create(
            windows::core::w!("SysListView32"),
            "",
            dialog::WS_TABSTOP | LVS_REPORT | LVS_NOCOLUMNHEADER | LVS_SHOWSELALWAYS,
            IDC_RULE_LIST,
            (28, 104, 258, 118),
        );
        c.rule_add = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDC_RULE_ADD,
            (294, 104, 76, 20),
        );
        c.rule_edit = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDC_RULE_EDIT,
            (294, 126, 76, 20),
        );
        c.rule_remove = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDC_RULE_REMOVE,
            (294, 148, 76, 20),
        );
        c.rule_up = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDC_RULE_UP,
            (294, 170, 76, 20),
        );
        c.rule_down = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDC_RULE_DOWN,
            (294, 192, 76, 20),
        );
        c.autopin_hint = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_AUTOPIN_HINT,
            (28, 228, 364, 52),
        );
        c.autopin_page = vec![
            c.autopin_enable,
            c.autopin_delay_label,
            c.autopin_delay_edit,
            c.autopin_delay_spin,
            c.rules_list,
            c.rule_add,
            c.rule_edit,
            c.rule_remove,
            c.rule_up,
            c.rule_down,
            c.autopin_hint,
        ];

        // --- Language page ---
        c.lang_label = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_LANG_LABEL,
            (28, 60, 136, 22),
        );
        c.lang_combo = children.create(
            windows::core::w!("COMBOBOX"),
            "",
            dialog::WS_TABSTOP | dialog::WS_VSCROLL | dialog::CBS_DROPDOWNLIST,
            IDC_LANG_COMBO,
            (168, 58, 220, 200),
        );
        c.lang_note = children.create(
            label,
            "",
            dialog::SS_LEFT,
            IDC_LANG_NOTE,
            (28, 104, 364, 44),
        );
        c.language_page = vec![c.lang_label, c.lang_combo, c.lang_note];

        // --- Buttons ---
        c.ok = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            dialog::IDOK,
            (228, 292, 84, 28),
        );
        c.cancel = children.create(
            button,
            "",
            dialog::BS_OWNERDRAW | dialog::WS_TABSTOP,
            IDCANCEL,
            (320, 292, 84, 28),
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
            for combo in [
                self.controls.lang_combo,
                self.controls.size_combo,
                self.controls.rules_list,
            ] {
                dialog::set_font(combo, self.combo_font);
            }
            for button in [
                self.controls.ok,
                self.controls.cancel,
                self.controls.change_color,
                self.controls.rule_add,
                self.controls.rule_edit,
                self.controls.rule_remove,
                self.controls.rule_up,
                self.controls.rule_down,
            ] {
                dialog::install_button_hover(button);
            }
        }
        self.setup_rules_list();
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

    fn load_values(&mut self) {
        let dlg = self.host.dlg;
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

        self.refresh_rules();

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
        dialog::set_text(self.host.dlg, &lang::get("options_title"));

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
        dialog::set_text(
            self.controls.autopin_delay_label,
            &lang::get("opt_autopin_delay"),
        );
        dialog::set_text(self.controls.autopin_hint, &lang::get("opt_autopin_hint"));
        dialog::set_text(
            self.controls.rule_add,
            &dialog::with_mnemonic(&lang::get("opt_add_rule"), 'N'),
        );
        dialog::set_text(
            self.controls.rule_edit,
            &dialog::with_mnemonic(&lang::get("opt_edit_rule"), 'E'),
        );
        dialog::set_text(
            self.controls.rule_remove,
            &dialog::with_mnemonic(&lang::get("opt_remove_rule"), 'R'),
        );
        dialog::set_text(
            self.controls.rule_up,
            &dialog::with_mnemonic(&lang::get("opt_move_up"), 'U'),
        );
        dialog::set_text(
            self.controls.rule_down,
            &dialog::with_mnemonic(&lang::get("opt_move_down"), 'D'),
        );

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
        let controls = self.all_controls();
        self.host.apply_theme(&controls);
        // The themed combo box always paints a light field; fall back to
        // the classic control so WM_CTLCOLOR brushes can darken it.
        for combo in [self.controls.lang_combo, self.controls.size_combo] {
            theme::apply_control_theme(combo, false);
            unsafe {
                let _ = InvalidateRect(combo, None, true);
            }
        }
        self.apply_list_colors();
    }

    fn refresh_theme(&mut self) {
        self.host.brushes.recreate(Palette::current());
        self.recreate_swatch();
        self.apply_theme();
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
        let d = self.host.dpi;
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
        p(self.controls.autopin_delay_label, 28, 74, 104, 22);
        p(self.controls.autopin_delay_edit, 136, 72, 70, 24);
        p(self.controls.autopin_delay_spin, 206, 72, 20, 24);
        p(self.controls.rules_list, 28, 104, 258, 118);
        p(self.controls.rule_add, 294, 104, 76, 20);
        p(self.controls.rule_edit, 294, 126, 76, 20);
        p(self.controls.rule_remove, 294, 148, 76, 20);
        p(self.controls.rule_up, 294, 170, 76, 20);
        p(self.controls.rule_down, 294, 192, 76, 20);
        p(self.controls.autopin_hint, 28, 228, 364, 52);

        p(self.controls.lang_label, 28, 60, 136, 22);
        p(self.controls.lang_combo, 168, 58, 220, 200);
        p(self.controls.lang_note, 28, 104, 364, 44);

        p(self.controls.ok, 228, 292, 84, 28);
        p(self.controls.cancel, 320, 292, 84, 28);
        self.fit_rule_list();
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
        let width = rect.right + dialog::scale(8, self.host.dpi);
        unsafe {
            let _ = SetWindowPos(
                tab,
                HWND_TOP,
                dialog::scale(10, self.host.dpi),
                dialog::scale(10, self.host.dpi),
                width,
                dialog::scale(238, self.host.dpi),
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
                dialog::close(self.host.dlg);
                true
            }
            IDC_CHANGE_COLOR => {
                if let Some(bgr) = pick_color(self.host.dlg, self.cfg.pin_color) {
                    self.cfg.pin_color = bgr;
                    self.recreate_swatch();
                    unsafe {
                        let _ = InvalidateRect(self.controls.swatch, None, true);
                    }
                }
                true
            }
            IDC_RULE_ADD => {
                self.add_rule();
                true
            }
            IDC_RULE_EDIT => {
                if let Some(index) = self.selected_rule_indices().first().copied() {
                    self.edit_rule(index);
                }
                true
            }
            IDC_RULE_REMOVE => {
                self.remove_rules();
                true
            }
            IDC_RULE_UP => {
                self.move_rules(true);
                true
            }
            IDC_RULE_DOWN => {
                self.move_rules(false);
                true
            }
            _ => false,
        }
    }

    fn commit(&mut self) {
        let rate = unsafe { GetDlgItemInt(self.host.dlg, IDC_TRACK_EDIT, None, false) };
        if !(5..=1000).contains(&rate) {
            dialog::message_box(self.host.dlg, &lang::get("err_track_rate"), true);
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
            dialog::message_box(self.host.dlg, &lang::get("err_hotkey_format"), true);
            return;
        }
        if enter.vk != 0 && enter == toggle {
            // The second RegisterHotKey for the same combination always fails,
            // so one of the two actions would silently stop working.
            dialog::message_box(self.host.dlg, &lang::get("err_hotkey_duplicate"), true);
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
        cfg.autopin_delay =
            unsafe { GetDlgItemInt(self.host.dlg, IDC_AUTOPIN_DELAY_EDIT, None, false) }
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
            dialog::message_box(self.host.dlg, &lang::get("err_startup"), true);
            return;
        }
        if cfg.save().is_err() {
            if startup_changed {
                let _ = set_startup(!startup);
            }
            dialog::message_box(self.host.dlg, &lang::get("err_save_config"), true);
            return;
        }

        self.result = Some(cfg);
        dialog::close(self.host.dlg);
    }
}

impl Drop for OptionsState {
    fn drop(&mut self) {
        if !self.swatch_brush.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.swatch_brush);
            }
        }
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
        state.host.attach(dlg, GetDpiForWindow(dlg).max(96));
        state.combo_font = dialog::create_combo_font(state.host.dpi);
        state.icon_font = dialog::create_icon_font(state.host.dpi);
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

    // The colour swatch previews the picked colour, so it cannot use the
    // dialog background the host answers for every other label.
    if msg == WM_CTLCOLORSTATIC && HWND(lparam.0 as *mut c_void) == state.controls.swatch {
        return state.host.ctl_color(
            HDC(wparam.0 as *mut c_void),
            state.cfg.pin_color,
            state.swatch_brush,
        );
    }

    if let Some(result) = state.host.handle(msg, wparam, lparam) {
        return result;
    }

    match msg {
        WM_COMMAND => {
            let id = (wparam.0 as u32 & 0xFFFF) as i32;
            if state.handle_command(id) { 1 } else { 0 }
        }
        WM_NOTIFY => {
            let hdr = &*(lparam.0 as *const NMHDR);
            if hdr.idFrom == IDC_RULE_LIST as usize {
                state.handle_rules_notify(lparam);
            } else if hdr.code == TCN_SELCHANGE {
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
                id if is_push_button(id) => {
                    dialog::draw_push_button_item(item, &state.host.brushes.palette);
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
        WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let control = HWND(lparam.0 as *mut c_void);
            let id = unsafe { GetDlgCtrlID(control) };
            state.host.ctl_color_button(hdc, is_push_button(id))
        }
        _ => 0,
    }
}

// --- Helpers ---

/// Whether `id` names one of the owner-drawn push buttons.  The dialog paints
/// those itself; the check boxes and group boxes it also hosts still take the
/// dialog background from `WM_CTLCOLORBTN`.
fn is_push_button(id: i32) -> bool {
    id == dialog::IDOK
        || id == IDCANCEL
        || id == IDC_CHANGE_COLOR
        || (IDC_RULE_ADD..=IDC_RULE_DOWN).contains(&id)
}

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
}
