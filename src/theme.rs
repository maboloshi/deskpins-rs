//! Windows 11 dark / light theme detection and helpers.
//!
//! Dark mode is more than the title bar: the dialogs paint their own
//! background and hand out brushes through `WM_CTLCOLOR*`, and child
//! controls are switched to the `DarkMode_Explorer` theme.

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::core::PCWSTR;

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
    pub text: u32,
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
                control_bg: rgb(45, 45, 45),
                button_bg: rgb(56, 56, 56),
                text: rgb(240, 240, 240),
            }
        } else {
            Self {
                dark,
                window_bg: rgb(243, 243, 243),
                control_bg: rgb(255, 255, 255),
                button_bg: rgb(243, 243, 243),
                text: rgb(26, 26, 26),
            }
        }
    }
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

/// Backwards-compatible helper used by pin windows: set the title bar and
/// control theme together.
pub fn apply_theme(hwnd: HWND, dark: bool) {
    apply_window_theme(hwnd, dark);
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

/// The `lParam` string that accompanies `WM_SETTINGCHANGE` when the user
/// toggles light/dark mode.
pub fn is_theme_change_message(lparam: isize) -> bool {
    if lparam == 0 {
        return false;
    }
    let s = unsafe { PCWSTR::from_raw(lparam as *const u16).to_string() }.unwrap_or_default();
    s == "ImmersiveColorSet"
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
