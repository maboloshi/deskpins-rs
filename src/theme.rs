//! Windows 11 dark / light theme detection and helpers.
//!
//! Dark mode is more than the title bar: the dialogs paint their own
//! background and hand out brushes through `WM_CTLCOLOR*`, and child
//! controls are switched to the `DarkMode_Explorer` theme.  The tray popup
//! menu has no window of its own — the shell draws it — so it needs a
//! process-wide opt-in instead, see [`apply_menu_theme`].

use std::ffi::CStr;
use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HMODULE, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::core::{PCSTR, PCWSTR};

/// Convert 8-bit RGB components to a Win32 `COLORREF`.
pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Check whether Windows is currently in dark mode.
pub fn is_dark_mode() -> bool {
    read_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .map(|v| v == 0)
    .unwrap_or(false)
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub window_bg: u32,
    pub control_bg: u32,
    pub button_bg: u32,
    pub button_hover: u32,
    pub button_pressed: u32,
    pub border: u32,
    pub accent: u32,
    pub accent_pressed: u32,
    pub accent_text: u32,
    pub text: u32,
    pub secondary_text: u32,
    pub disabled_text: u32,
}

impl Palette {
    pub fn current() -> Self {
        Self::for_mode(is_dark_mode())
    }

    pub fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                window_bg: rgb(32, 32, 32),
                control_bg: rgb(43, 43, 43),
                button_bg: rgb(45, 45, 45),
                button_hover: rgb(51, 51, 51),
                button_pressed: rgb(42, 42, 42),
                border: rgb(58, 58, 58),
                accent: rgb(96, 205, 255),
                accent_pressed: rgb(76, 178, 226),
                accent_text: rgb(0, 0, 0),
                text: rgb(240, 240, 240),
                secondary_text: rgb(160, 160, 160),
                disabled_text: rgb(130, 130, 130),
            }
        } else {
            Self {
                dark,
                window_bg: rgb(243, 243, 243),
                control_bg: rgb(255, 255, 255),
                button_bg: rgb(251, 251, 251),
                button_hover: rgb(246, 246, 246),
                button_pressed: rgb(238, 238, 238),
                border: rgb(214, 214, 214),
                accent: rgb(0, 95, 184),
                accent_pressed: rgb(0, 78, 152),
                accent_text: rgb(255, 255, 255),
                text: rgb(26, 26, 26),
                secondary_text: rgb(96, 96, 96),
                disabled_text: rgb(145, 145, 145),
            }
        }
    }
}

/// Repeated 96-DPI measurements of the dialog chrome.
///
/// Each value is a base-pixel length; the painters scale it for the dialog DPI
/// with `dialog::scale`.  Only genuinely repeated distances live here, so a
/// one-off measurement stays next to the code that uses it.
pub struct Metrics;

impl Metrics {
    /// Corner diameter of the rounded push buttons and combo fields.
    pub const CORNER: i32 = 8;
    /// Inset of the keyboard focus rectangle from the control's edge.
    pub const FOCUS_INSET: i32 = 3;
    /// Padding between a push button's text and its border.
    pub const BUTTON_TEXT_PAD: i32 = 6;
    /// Padding of the text inside the numeric fields.
    pub const EDIT_MARGIN_LEFT: i32 = 7;
    pub const EDIT_MARGIN_RIGHT: i32 = 4;
    /// Height of one row in a combo box's drop-down list.
    pub const COMBO_ROW_HEIGHT: i32 = 20;
    /// Width of the chevron strip on the right of a combo box.
    pub const COMBO_ARROW_WIDTH: i32 = 20;
    /// Height of the accent underline under the selected tab.
    pub const TAB_UNDERLINE: i32 = 3;
    /// Thickness of the outline around the group boxes and the spinners.
    pub const CONTROL_EDGE: i32 = 1;
}

/// Brushes owned by one dialog; recreate on theme changes.
pub struct Brushes {
    pub palette: Palette,
    window: HBRUSH,
    control: HBRUSH,
    button: HBRUSH,
}

impl Brushes {
    pub fn new(palette: Palette) -> Self {
        Self {
            palette,
            window: unsafe { CreateSolidBrush(COLORREF(palette.window_bg)) },
            control: unsafe { CreateSolidBrush(COLORREF(palette.control_bg)) },
            button: unsafe { CreateSolidBrush(COLORREF(palette.button_bg)) },
        }
    }

    pub fn window(&self) -> HBRUSH {
        self.window
    }

    pub fn control(&self) -> HBRUSH {
        self.control
    }

    pub fn button(&self) -> HBRUSH {
        self.button
    }

    pub fn recreate(&mut self, palette: Palette) {
        self.destroy();
        *self = Self::new(palette);
    }

    pub fn destroy(&mut self) {
        for brush in [self.window, self.control, self.button] {
            if !brush.is_invalid() {
                unsafe {
                    let _ = DeleteObject(brush);
                }
            }
        }
        self.window = HBRUSH::default();
        self.control = HBRUSH::default();
        self.button = HBRUSH::default();
    }
}

impl Drop for Brushes {
    fn drop(&mut self) {
        self.destroy();
    }
}

/// Apply the dark title bar and the matching control theme to `hwnd`.
pub fn apply_window_theme(hwnd: HWND, dark: bool) {
    let value: i32 = i32::from(dark);
    unsafe {
        let applied = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        if applied.is_err() {
            // Windows 10 1809–1909 knows the attribute as 19; the newer
            // constant is rejected there, and the title bar would stay light.
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(19),
                (&raw const value).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
    apply_control_theme(hwnd, dark);
}

/// Switch a single control between `DarkMode_Explorer` and the default theme.
pub fn apply_control_theme(hwnd: HWND, dark: bool) {
    let mut name: Vec<u16> = if dark {
        "DarkMode_Explorer".encode_utf16().collect()
    } else {
        Vec::new()
    };
    name.push(0);
    let sub = if dark {
        PCWSTR::from_raw(name.as_ptr())
    } else {
        PCWSTR::null()
    };
    unsafe {
        let _ = SetWindowTheme(hwnd, sub, PCWSTR::null());
    }
}

/// Values `SetPreferredAppMode` accepts.  The setter is undocumented and
/// older uxtheme builds export it by ordinal only, so the numbers are all
/// that is available.
const APP_MODE_DEFAULT: i32 = 0;
const APP_MODE_FORCE_DARK: i32 = 2;

/// A resolved `uxtheme` entry point, before it is transmuted to its real
/// signature.
type ThemeProc = unsafe extern "system" fn() -> isize;

/// The `uxtheme` module, loaded once and deliberately never unloaded: the
/// entry points stay valid for the whole process and the theme has to be
/// applied again on every switch.  The address is cached as `usize` because a
/// handle is not `Send`/`Sync`, and a `OnceLock<HMODULE>` would not compile.
fn uxtheme() -> Option<HMODULE> {
    static MODULE: OnceLock<usize> = OnceLock::new();
    let address = *MODULE.get_or_init(|| unsafe {
        LoadLibraryW(PCWSTR::from_raw(wide("uxtheme.dll").as_ptr()))
            .map(|module| module.0 as usize)
            .unwrap_or(0)
    });
    (address != 0).then_some(HMODULE(address as *mut core::ffi::c_void))
}

/// Resolve one of the undocumented exports by name, falling back to the
/// ordinal that older Windows 10 builds export it as.
fn theme_proc(module: HMODULE, name: &CStr, ordinal: usize) -> Option<ThemeProc> {
    unsafe {
        GetProcAddress(module, PCSTR::from_raw(name.as_ptr().cast()))
            .or_else(|| GetProcAddress(module, PCSTR::from_raw(ordinal as *const u8)))
    }
}

/// Make the tray popup menu follow the current light/dark preference.
///
/// The shell draws menus itself, so `SetWindowTheme` on a control is not
/// enough: the process has to ask uxtheme for dark menus
/// (`SetPreferredAppMode`), mark the window that owns the menu as eligible
/// (`AllowDarkModeForWindow`), and drop the theme state the shell has already
/// cached (`FlushMenuThemes`) — otherwise a running process keeps the theme
/// it started with.  All three are undocumented; when any is missing the menu
/// simply stays light, exactly as before.
///
/// Call at startup and again whenever `WM_SETTINGCHANGE` reports
/// `ImmersiveColorSet`.
pub fn apply_menu_theme(hwnd: HWND) {
    let dark = is_dark_mode();
    let Some(module) = uxtheme() else {
        return;
    };
    unsafe {
        if let Some(proc) = theme_proc(module, c"SetPreferredAppMode", 135) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(proc);
            set_mode(if dark {
                APP_MODE_FORCE_DARK
            } else {
                APP_MODE_DEFAULT
            });
        }
        if let Some(proc) = theme_proc(module, c"AllowDarkModeForWindow", 133) {
            let allow: unsafe extern "system" fn(HWND, i32) -> i32 = std::mem::transmute(proc);
            allow(hwnd, i32::from(dark));
        }
        apply_control_theme(hwnd, dark);
        if let Some(proc) = theme_proc(module, c"FlushMenuThemes", 136) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(proc);
            flush();
        }
    }
}

/// The `lParam` string that accompanies `WM_SETTINGCHANGE` when the user
/// toggles light/dark mode.
pub fn is_theme_change_message(lparam: isize) -> bool {
    if lparam == 0 {
        return false;
    }
    let s = unsafe { PCWSTR::from_raw(lparam as *const u16).to_string() }.unwrap_or_default();
    s == "ImmersiveColorSet"
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_dword(subkey: &str, value: &str) -> Option<u32> {
    let subkey_wide: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let value_wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();

    let mut hkey = windows::Win32::System::Registry::HKEY::default();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(subkey_wide.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }

        let mut data: u32 = 0;
        let mut data_size: u32 = std::mem::size_of::<u32>() as u32;
        let ret = RegGetValueW(
            hkey,
            PCWSTR::null(),
            PCWSTR::from_raw(value_wide.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&mut data_size),
        );

        let _ = RegCloseKey(hkey);

        if ret.is_ok() { Some(data) } else { None }
    }
}
