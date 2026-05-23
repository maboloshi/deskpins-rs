//! Windows 11 dark / light theme detection and application.
//!
//! Uses `DwmSetWindowAttribute` with `DWMWA_USE_IMMERSIVE_DARK_MODE`
//! and listens for `WM_SETTINGCHANGE` to react to theme toggles.

use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD,
};
use windows::Win32::Foundation::HWND;
use windows::core::PCWSTR;

/// Check whether Windows is currently in dark mode.
pub fn is_dark_mode() -> bool {
    read_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .map(|v| v == 0) // 0 = dark, 1 = light
    .unwrap_or(false)
}

/// Apply dark/light mode to a window.
/// Must be called after the window is created.
/// `prefer_dark` = true to use dark mode, false for light.
pub fn apply_theme(hwnd: HWND, prefer_dark: bool) {
    let value: u32 = if prefer_dark { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &value as *const _ as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// The `lParam` string that accompanies `WM_SETTINGCHANGE` when
/// the user toggles light/dark mode.
pub fn is_theme_change_message(lparam: isize) -> bool {
    if lparam == 0 {
        return false;
    }
    let ptr = lparam as *const u16;
    unsafe {
        let slice = windows::core::PCWSTR::from_raw(ptr);
        let s = slice.to_string().unwrap_or_default();
        s == "ImmersiveColorSet"
    }
}

/// Read a DWORD value from the registry.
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
            Some(&mut data as *mut _ as *mut _),
            Some(&mut data_size),
        );

        let _ = RegCloseKey(hkey);

        if ret.is_ok() {
            Some(data)
        } else {
            None
        }
    }
}
