//! Notification-area icon and its context menu.
//!
//! The icon is owned by the main-thread message window.  Version 4
//! notifications are used, so the shell reports the triggering mouse
//! message in the callback's low word and sends `WM_CONTEXTMENU` for the
//! right-click menu.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    PostMessageW, SetForegroundWindow, SetMenuDefaultItem, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};
use windows::core::PCWSTR;

use crate::engine::PinInfo;
use crate::lang;

/// Callback message for the tray icon.
pub const WM_TRAYICON: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 10;
pub const TRAY_UID: u32 = 1;

pub const CMD_NEW_PIN: u32 = 100;
pub const CMD_REMOVE_ALL: u32 = 101;
pub const CMD_OPTIONS: u32 = 102;
pub const CMD_ABOUT: u32 = 103;
pub const CMD_CLOSE: u32 = 104;
pub const CMD_PIN_BASE: u32 = 1000;

pub enum TrayAction {
    NewPin,
    RemoveAll,
    RemovePin(u64),
    Options,
    About,
    Close,
}

pub struct TrayIcon {
    data: NOTIFYICONDATAW,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, icon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Self {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: icon,
            ..Default::default()
        };
        copy_wide(&mut data.szTip, &lang::get("tray_tip").replace("{}", "0"));
        Self { data, added: false }
    }

    pub fn add(&mut self) -> bool {
        self.data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        self.data.Anonymous = NOTIFYICONDATAW_0 {
            uVersion: NOTIFYICON_VERSION_4,
        };
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &self.data).as_bool() };
        if !added {
            return false;
        }
        self.added = true;

        let mut version = self.data;
        version.Anonymous = NOTIFYICONDATAW_0 {
            uVersion: NOTIFYICON_VERSION_4,
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &version);
        }
        // Version 4 shows the standard tooltip only with NIF_SHOWTIP.
        self.data.uFlags = NIF_SHOWTIP | NIF_TIP;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data);
        }
        true
    }

    /// Re-add after Explorer restarted (`TaskbarCreated`).
    pub fn re_add(&mut self) -> bool {
        self.added = false;
        self.add()
    }

    pub fn set_tip(&mut self, tip: &str) {
        copy_wide(&mut self.data.szTip, tip);
        if !self.added {
            return;
        }
        self.data.uFlags = NIF_SHOWTIP | NIF_TIP;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.data);
        }
    }

    pub fn remove(&mut self) {
        if !self.added {
            return;
        }
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
        self.added = false;
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Build and track the tray popup menu at the cursor.
pub fn show_menu(hwnd: HWND, pins: &[PinInfo], x: i32, y: i32) -> Option<TrayAction> {
    let menu = unsafe { CreatePopupMenu() }.ok()?;
    let submenu: HMENU = unsafe { CreatePopupMenu() }.unwrap_or_default();

    if pins.is_empty() {
        let none = wide(&lang::get("tray_no_pins"));
        unsafe {
            let _ = AppendMenuW(
                submenu,
                MF_STRING | MF_GRAYED,
                0,
                PCWSTR::from_raw(none.as_ptr()),
            );
        }
    } else {
        for (index, pin) in pins.iter().enumerate() {
            if index >= 100 {
                break;
            }
            let title = wide(&pin.title);
            unsafe {
                let _ = AppendMenuW(
                    submenu,
                    MF_STRING,
                    CMD_PIN_BASE as usize + index,
                    PCWSTR::from_raw(title.as_ptr()),
                );
            }
        }
    }

    let pinned_label = wide(&lang::get("tray_pinned_windows"));
    let new_pin = wide(&lang::get("tray_new_pin"));
    let remove_all = wide(&lang::get("tray_remove_pins"));
    let options = wide(&lang::get("tray_options"));
    let about = wide(&lang::get("tray_about"));
    let close = wide(&lang::get("tray_close"));

    unsafe {
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_NEW_PIN as usize,
            PCWSTR::from_raw(new_pin.as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING
                | if pins.is_empty() {
                    MF_GRAYED
                } else {
                    MF_STRING
                },
            CMD_REMOVE_ALL as usize,
            PCWSTR::from_raw(remove_all.as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            MF_POPUP,
            submenu.0 as usize,
            PCWSTR::from_raw(pinned_label.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_OPTIONS as usize,
            PCWSTR::from_raw(options.as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_ABOUT as usize,
            PCWSTR::from_raw(about.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_CLOSE as usize,
            PCWSTR::from_raw(close.as_ptr()),
        );
        let _ = SetMenuDefaultItem(menu, CMD_NEW_PIN, 0);
    }

    unsafe {
        // Required so the menu dismisses when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            x,
            y,
            0,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        action_from_id(cmd.0 as u32, pins)
    }
}

fn action_from_id(id: u32, pins: &[PinInfo]) -> Option<TrayAction> {
    match id {
        CMD_NEW_PIN => Some(TrayAction::NewPin),
        CMD_REMOVE_ALL => Some(TrayAction::RemoveAll),
        CMD_OPTIONS => Some(TrayAction::Options),
        CMD_ABOUT => Some(TrayAction::About),
        CMD_CLOSE => Some(TrayAction::Close),
        id if id >= CMD_PIN_BASE => {
            let index = (id - CMD_PIN_BASE) as usize;
            pins.get(index).map(|pin| TrayAction::RemovePin(pin.id))
        }
        _ => None,
    }
}

fn copy_wide(destination: &mut [u16], text: &str) {
    destination.fill(0);
    let encoded: Vec<u16> = text.encode_utf16().take(destination.len() - 1).collect();
    destination[..encoded.len()].copy_from_slice(&encoded);
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
