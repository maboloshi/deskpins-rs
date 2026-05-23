//! System tray (notification area) icon.

use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NOTIFYICONDATAW, NOTIFY_ICON_DATA_FLAGS,
    NIF_ICON, NIF_MESSAGE, NIF_TIP,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, DestroyWindow, GetCursorPos, InsertMenuW,
    SetForegroundWindow, SetMenuDefaultItem, TrackPopupMenu,
    MENU_ITEM_FLAGS, MF_BYPOSITION, MF_POPUP, MF_STRING, TPM_RIGHTBUTTON,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::core::PCWSTR;
use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;

use crate::lang;
use crate::pin;
use crate::win32_raw::MF_SEPARATOR;

/// Custom message posted by the tray icon (lparam = mouse msg, wparam = icon id).
pub const WM_TRAYICON: u32 = windows::Win32::UI::WindowsAndMessaging::WM_USER + 100;
/// Custom message to show the tray context menu.
pub const WM_TRAYMENU: u32 = windows::Win32::UI::WindowsAndMessaging::WM_USER + 101;

/// Tray menu command IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    NewPin,
    RemovePins,
    Options,
    About,
    Close,
}

impl TrayCommand {
    pub fn from_menu_id(id: u16) -> Option<Self> {
        match id {
            1 => Some(Self::NewPin),
            2 => Some(Self::RemovePins),
            3 => Some(Self::Options),
            4 => Some(Self::About),
            5 => Some(Self::Close),
            _ => None,
        }
    }
}

// --- Individual-pin-removal submenu support ---

/// Snapshot of pin windows, built before the tray menu is shown.
/// Index in this vec corresponds to submenu IDs 1000, 1001, …
static mut SUBMENU_PINS: Vec<HWND> = Vec::new();

/// Populate the internal pin list for the next submenu.  Call from
/// `show_tray_menu` before inserting the submenu items.
fn refresh_pin_list() {
    unsafe { SUBMENU_PINS = pin::enumerate_pins(); }
}

/// Try to handle a menu command as an individual-pin-removal request.
/// Returns `true` if the command was handled (the pin was destroyed).
pub fn try_remove_pin_by_menu_id(cmd_id: u16) -> bool {
    if cmd_id < 1000 {
        return false;
    }
    let idx = (cmd_id - 1000) as usize;
    unsafe {
        if idx < SUBMENU_PINS.len() {
            // DestroyWindow removes the pin window; its WM_DESTROY
            // handler will unpin the target window automatically.
            let _ = DestroyWindow(SUBMENU_PINS[idx]);
            return true;
        }
    }
    false
}

// --- Tray icon ---

pub struct TrayIcon {
    hwnd: HWND,
    icon_handle: windows::Win32::UI::WindowsAndMessaging::HICON,
}

impl TrayIcon {
    pub fn create(hwnd: HWND, icon_handle: windows::Win32::UI::WindowsAndMessaging::HICON) -> Self {
        let this = Self { hwnd, icon_handle };
        this.add();
        this
    }

    pub fn delete(&self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(self.hwnd, 1, NOTIFY_ICON_DATA_FLAGS(0)));
        }
    }

    pub fn set_tip(&self, tip: &str) {
        let mut nid = icon_data(self.hwnd, 1, NIF_TIP);
        set_tip_text(&mut nid, tip);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    pub fn set_icon(&self, icon: windows::Win32::UI::WindowsAndMessaging::HICON) {
        let mut nid = icon_data(self.hwnd, 1, NIF_ICON);
        nid.hIcon = icon;
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    fn add(&self) {
        let tip = lang::get("tray_tip").replace("{}", "0");
        let mut nid = icon_data(self.hwnd, 1, NIF_MESSAGE | NIF_ICON | NIF_TIP);
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = self.icon_handle;
        set_tip_text(&mut nid, &tip);

        unsafe {
            Shell_NotifyIconW(NIM_ADD, &nid);
            let mut vnid = icon_data(self.hwnd, 1, NOTIFY_ICON_DATA_FLAGS(0));
            vnid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &vnid);
        }
    }
}

// --- Menu building ---

pub fn show_tray_menu(hwnd: HWND) {
    unsafe {
        let menu = match CreatePopupMenu() {
            Ok(m) if !m.is_invalid() => m,
            _ => return,
        };

        // Snapshot current pins for the submenu.
        refresh_pin_list();
        let pins = &SUBMENU_PINS;
        let has_pins = !pins.is_empty();

        let mut pos = 0u32;

        // "New Pin" (ID 1)
        let new_pin_text = to_wide(&lang::get("tray_new_pin"));
        InsertMenuW(menu, pos, MF_BYPOSITION | MF_STRING, 1, PCWSTR::from_raw(new_pin_text.as_ptr()));
        pos += 1;

        // "Remove Pins" — submenu when pins exist, plain item otherwise
        let remove_label = lang::get("tray_remove_pins");
        if has_pins {
            let sub = match CreatePopupMenu() {
                Ok(s) if !s.is_invalid() => s,
                _ => return,
            };
            // Individual pinned windows
            for (idx, pin) in pins.iter().enumerate() {
                let title = pin::get_target_title(*pin);
                let short: String = if title.len() > 60 {
                    format!("{}…", &title[..59])
                } else {
                    title
                };
                let wide = to_wide(&short);
                InsertMenuW(
                    sub, idx as u32, MF_BYPOSITION | MF_STRING,
                    (1000usize).wrapping_add(idx),
                    PCWSTR::from_raw(wide.as_ptr()),
                );
            }
            // Separator + "Remove All" inside the submenu
            InsertMenuW(sub, pins.len() as u32, MF_BYPOSITION | MENU_ITEM_FLAGS(MF_SEPARATOR),
                0, PCWSTR::null());
            let remove_all_text = to_wide(&remove_label);
            InsertMenuW(
                sub, (pins.len() + 1) as u32, MF_BYPOSITION | MF_STRING, 2,
                PCWSTR::from_raw(remove_all_text.as_ptr()),
            );

            let wide_label = to_wide(&remove_label);
            InsertMenuW(
                menu, pos, MF_BYPOSITION | MF_POPUP,
                sub.0 as usize,
                PCWSTR::from_raw(wide_label.as_ptr()),
            );
        } else {
            // No pins → plain "Remove All Pins" (greyed-out feel, but functional)
            let wide = to_wide(&remove_label);
            InsertMenuW(menu, pos, MF_BYPOSITION | MF_STRING | MENU_ITEM_FLAGS(0x00000003u32 /* MF_GRAYED | MF_DISABLED */),
                2, PCWSTR::from_raw(wide.as_ptr()));
        }
        pos += 1;

        // --- Separator ---
        InsertMenuW(menu, pos, MF_BYPOSITION | MENU_ITEM_FLAGS(MF_SEPARATOR), 0, PCWSTR::null());
        pos += 1;

        // --- Options / About / Close ---
        let items2: [(u16, &str); 3] = [
            (3, &lang::get("tray_options")),
            (4, &lang::get("tray_about")),
            (5, &lang::get("tray_close")),
        ];
        for (id, text) in &items2 {
            let wide = to_wide(text);
            InsertMenuW(menu, pos, MF_BYPOSITION | MF_STRING, *id as usize, PCWSTR::from_raw(wide.as_ptr()));
            pos += 1;
        }

        let _ = SetMenuDefaultItem(menu, 1, 0);
        SetForegroundWindow(hwnd);

        let mut pt = windows::Win32::Foundation::POINT::default();
        GetCursorPos(&mut pt);

        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
        let _ = DestroyMenu(menu);

        windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::WM_USER,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

// --- helpers ---

fn icon_data(hwnd: HWND, id: u32, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: id,
        uFlags: flags,
        ..Default::default()
    }
}

fn set_tip_text(nid: &mut NOTIFYICONDATAW, tip: &str) {
    let wide: Vec<u16> = OsString::from(tip)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let max = wide.len().min(127);
    nid.szTip[..max].copy_from_slice(&wide[..max]);
    nid.szTip[max] = 0;
}

fn to_wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
