//! DeskPins — Pin any window on top.
//!
//! The UI runs on the main thread as plain Win32 (tray icon, options and
//! about dialogs); the pin engine owns a separate message loop thread.

#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]

mod about;
mod app;
mod autopin;
mod config;
mod dialog;
mod engine;
mod error;
mod hotkey;
mod lang;
mod options;
mod overlay;
mod pin;
mod rule_edit;
mod theme;
mod tray;
mod util;
mod win32_raw;

fn main() {
    if let Err(err) = app::run() {
        let text = format!("Failed to start: {err}");
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                None,
                windows::core::PCWSTR::from_raw(wide(&text).as_ptr()),
                windows::core::PCWSTR::from_raw(wide("DeskPins").as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR
                    | windows::Win32::UI::WindowsAndMessaging::MB_OK
                    | windows::Win32::UI::WindowsAndMessaging::MB_TOPMOST,
            );
        }
        std::process::exit(1);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
