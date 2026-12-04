//! `MAKEINTRESOURCEW`, the only piece of Win32 that needs a hand-written
//! declaration.
//!
//! The Windows SDK defines it as a macro, so no library exports it and the
//! windows crate cannot re-export it.  Everything else that used to live here
//! is available from `windows::Win32::*` under the features this crate
//! enables; the declarations duplicated the SDK, and `bool` parameters such as
//! `CreateMutexW`'s `bInitialOwner` did not match the Win32 `BOOL` width.

#![allow(non_snake_case)]

/// MAKEINTRESOURCEW macro equivalent.
/// Returns a PCWSTR from a resource ID (cast is per the Win32 convention).
pub const fn MAKEINTRESOURCEW(id: u16) -> windows::core::PCWSTR {
    windows::core::PCWSTR::from_raw((id as usize) as *const u16)
}
