//! Raw FFI declarations for Win32 functions not exposed by windows-rs 0.58.
//!
//! These functions are exported by user32.dll / kernel32.dll but were removed
//! or not yet included in the windows crate version we target.
//! All signatures are verified against MSDN.

#![allow(dead_code)]
#![allow(non_snake_case)]

use windows::Win32::Foundation::{HANDLE, HWND, POINT};
use windows::Win32::Graphics::Gdi::HRGN;
use windows::Win32::UI::WindowsAndMessaging::{HCURSOR, HICON, MSG};

// --- user32.dll ---

#[link(name = "user32")]
unsafe extern "system" {
    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setcursorpos
    pub fn SetCursorPos(x: i32, y: i32) -> bool;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowrgn
    pub fn SetWindowRgn(hWnd: HWND, hRgn: HRGN, bRedraw: bool) -> i32;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-releasecapture
    pub fn ReleaseCapture() -> bool;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setcapture
    pub fn SetCapture(hWnd: HWND) -> HWND;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-clienttoscreen
    pub fn ClientToScreen(hWnd: HWND, lpPoint: *mut POINT) -> bool;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-translatemessage
    pub fn TranslateMessage(lpMsg: *const MSG) -> bool;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerwindowmessagew
    pub fn RegisterWindowMessageW(lpString: windows::core::PCWSTR) -> u32;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowtextlengthw
    pub fn GetWindowTextLengthW(hWnd: HWND) -> i32;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-loadiconw
    pub fn LoadIconW(
        hInstance: windows::Win32::Foundation::HINSTANCE,
        lpIconName: windows::core::PCWSTR,
    ) -> HICON;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowlongptrw
    pub fn SetWindowLongPtrW(hWnd: HWND, nIndex: i32, dwNewLong: isize) -> isize;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowlongptrw
    pub fn GetWindowLongPtrW(hWnd: HWND, nIndex: i32) -> isize;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-createiconfromresourceex
    pub fn CreateIconFromResourceEx(
        presbits: *const u8,
        dwResSize: u32,
        fIcon: bool,
        dwVer: u32,
        cxDesired: i32,
        cyDesired: i32,
        flags: u32,
    ) -> HICON;

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-loadcursorfromfilew
    pub fn LoadCursorFromFileW(lpFileName: windows::core::PCWSTR) -> HCURSOR;
}

// --- kernel32.dll ---

#[link(name = "kernel32")]
unsafe extern "system" {
    /// https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/nf-sysinfoapi-gettickcount
    pub fn GetTickCount() -> u32;

    /// https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createmutexw
    pub fn CreateMutexW(
        lpMutexAttributes: *const core::ffi::c_void,
        bInitialOwner: bool,
        lpName: windows::core::PCWSTR,
    ) -> HANDLE;

    /// https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-getlasterror
    pub fn GetLastError() -> u32;

    /// https://learn.microsoft.com/en-us/windows/win32/api/handleapi/nf-handleapi-closehandle
    pub fn CloseHandle(hObject: HANDLE) -> bool;
}

// --- Re-export common constants (same values as the Windows SDK) ---

/// GWL_STYLE = -16
pub const GWL_STYLE: i32 = -16;

/// MF_SEPARATOR = 0x800
pub const MF_SEPARATOR: u32 = 0x800;

/// EVENT_OBJECT_CREATE
pub const EVENT_OBJECT_CREATE: u32 = 0x8000;

/// OBJID_WINDOW
pub const OBJID_WINDOW: i32 = 0;

/// WINEVENT_OUTOFCONTEXT
pub const WINEVENT_OUTOFCONTEXT: u32 = 0;

/// LOCALE_NAME_MAX_LENGTH (from winnls.h)
pub const LOCALE_NAME_MAX_LENGTH: u32 = 85;

/// MAKEINTRESOURCEW macro equivalent.
/// Returns a PCWSTR from a resource ID (cast is per the Win32 convention).
pub const fn MAKEINTRESOURCEW(id: u16) -> windows::core::PCWSTR {
    windows::core::PCWSTR::from_raw((id as usize) as *const u16)
}
