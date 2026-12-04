//! Global hotkey registration and management.
//!
//! Uses `RegisterHotKey` / `UnregisterHotKey`. Hotkey presses arrive as
//! `WM_HOTKEY` messages on the registered window.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
};

use crate::config::HotkeyDef;

/// Hotkey identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyId {
    EnterPinMode = 0,
    TogglePin = 1,
}

/// Register all configured hotkeys on a window.
/// Returns true if all enabled hotkeys were registered successfully.
pub fn register_all(
    hwnd: HWND,
    hotkeys_enabled: bool,
    enter_pin: &HotkeyDef,
    toggle_pin: &HotkeyDef,
) -> bool {
    if !hotkeys_enabled {
        return true;
    }

    let mut ok = true;

    if enter_pin.vk != 0 && enter_pin.modifiers != 0 {
        ok &= unsafe {
            RegisterHotKey(
                hwnd,
                HotkeyId::EnterPinMode as i32,
                modifiers_to_win32(enter_pin.modifiers),
                enter_pin.vk,
            )
            .is_ok()
        };
    }

    if toggle_pin.vk != 0 && toggle_pin.modifiers != 0 {
        ok &= unsafe {
            RegisterHotKey(
                hwnd,
                HotkeyId::TogglePin as i32,
                modifiers_to_win32(toggle_pin.modifiers),
                toggle_pin.vk,
            )
            .is_ok()
        };
    }

    ok
}

/// Unregister all hotkeys from a window.
pub fn unregister_all(
    hwnd: HWND,
    hotkeys_enabled: bool,
    enter_pin: &HotkeyDef,
    toggle_pin: &HotkeyDef,
) {
    if !hotkeys_enabled {
        return;
    }

    // Mirror `register_all`: a hotkey that was never registered because it
    // has no modifier must not be unregistered either.
    if enter_pin.vk != 0 && enter_pin.modifiers != 0 {
        unsafe {
            let _ = UnregisterHotKey(hwnd, HotkeyId::EnterPinMode as i32);
        }
    }

    if toggle_pin.vk != 0 && toggle_pin.modifiers != 0 {
        unsafe {
            let _ = UnregisterHotKey(hwnd, HotkeyId::TogglePin as i32);
        }
    }
}

/// Parse hotkey modifiers from config format to Win32 flags.
fn modifiers_to_win32(mods: u32) -> HOT_KEY_MODIFIERS {
    let mut flags = HOT_KEY_MODIFIERS(0);
    // Config uses: 0x0001=ALT, 0x0002=CTRL, 0x0004=SHIFT, 0x0008=WIN
    if mods & 0x0001 != 0 {
        flags.0 |= MOD_ALT.0;
    }
    if mods & 0x0002 != 0 {
        flags.0 |= MOD_CONTROL.0;
    }
    if mods & 0x0004 != 0 {
        flags.0 |= MOD_SHIFT.0;
    }
    if mods & 0x0008 != 0 {
        flags.0 |= MOD_WIN.0;
    }
    flags
}
