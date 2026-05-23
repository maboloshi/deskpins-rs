//! DeskPins — Pin any window on top.
//!
//! Entry point.

#![windows_subsystem = "windows"]

use std::os::windows::ffi::OsStrExt;

mod error;
mod config;
mod lang;
mod theme;
mod tray;
mod pin;
mod overlay;
mod hotkey;
mod autopin;
mod settings_ui;
mod app;
mod win32_raw;

fn main() {
    // Get the module instance handle via GetModuleHandleW(NULL)
    let instance = unsafe {
        windows::Win32::System::LibraryLoader::GetModuleHandleW(
            windows::core::PCWSTR::null(),
        )
        .unwrap_or_default()
    };

    if let Err(e) = app::run(windows::Win32::Foundation::HINSTANCE(instance.0)) {
        // Show a simple error message box and exit
        let msg: Vec<u16> = std::ffi::OsString::from(format!("Failed to start: {}", e))
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                None,
                windows::core::PCWSTR::from_raw(msg.as_ptr()),
                windows::core::w!("DeskPins Error"),
                windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR
                    | windows::Win32::UI::WindowsAndMessaging::MB_OK,
            );
        }
        std::process::exit(1);
    }
}
