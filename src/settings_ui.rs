//! Settings dialog — placeholder. Shows a message box until the full UI is rebuilt.

use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
use windows::Win32::Foundation::HWND;
use windows::core::PCWSTR;
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;

use crate::lang;

pub fn show_options(_parent: Option<HWND>) {
    let title = lang::get("options_title");
    let msg = lang::get("options_title"); // placeholder text
    let t = wide(&title);
    let m = wide(&msg);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR::from_raw(m.as_ptr()),
            PCWSTR::from_raw(t.as_ptr()),
            MB_ICONINFORMATION | MB_OK,
        );
    }
}

fn wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
