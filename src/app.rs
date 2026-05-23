//! Application core — main window, message loop, module coordination.

use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SetTimer,
    SendMessageW, FindWindowW, FindWindowExW,
    GetForegroundWindow, MessageBoxW, WNDCLASSEXW,
    CW_USEDEFAULT, HWND_MESSAGE, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
    WM_COMMAND, WM_CREATE, WM_DESTROY, WM_ENDSESSION, WM_HOTKEY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_SETTINGCHANGE,
    WM_TIMER, WS_POPUP, WS_EX_TOOLWINDOW,
};
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::PCWSTR;

use crate::config::Config;
use crate::error::Result;
use crate::lang;
use crate::theme;
use crate::tray::{TrayIcon, TrayCommand, show_tray_menu, try_remove_pin_by_menu_id, WM_TRAYICON, WM_TRAYMENU};
use crate::pin::{self, WM_PIN_STATUS, WM_PIN_ASSIGN_WND};
use crate::overlay::{self, WM_PIN_REQ};
use crate::hotkey;
use crate::autopin;
use crate::win32_raw::{LoadIconW, MAKEINTRESOURCEW, TranslateMessage, RegisterWindowMessageW,
    CreateMutexW, GetLastError, CloseHandle};

// --- Application state (GUI-thread only, stored as raw values for Send+Sync) ---

use std::sync::atomic::{AtomicI32, Ordering};

static PIN_COUNT: AtomicI32 = AtomicI32::new(0);
static mut APP_MAIN_WND: isize = 0;
static mut APP_TRAY: Option<TrayIcon> = None;
static mut APP_CONFIG: Option<Config> = None;
static mut APP_TRAY_DBL_CLICKED: bool = false;

// --- Custom window messages ---

const WM_APP_TRAY: u32 = WM_TRAYICON;
const WM_APP_TRAYMENU: u32 = WM_TRAYMENU;

// --- Entry point ---

pub fn run(instance: HINSTANCE) -> Result<()> {
    let config = Config::load()?;
    lang::set_language(&config.language);

    // --- Single-instance check (named mutex "EFDeskPinsRunning") ---
    const ERROR_ALREADY_EXISTS: u32 = 183;
    let mutex_name = to_wide("EFDeskPinsRunning");
    unsafe {
        let _h = CreateMutexW(
            std::ptr::null(),
            false,
            windows::core::PCWSTR::from_raw(mutex_name.as_ptr()),
        );
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title = to_wide(&lang::get("app_name"));
            MessageBoxW(
                None,
                windows::core::w!("DeskPins is already running."),
                PCWSTR::from_raw(title.as_ptr()),
                MB_ICONINFORMATION | MB_OK,
            );
            return Ok(());
        }
    }

    register_main_class(instance);
    pin::register_class(instance);
    overlay::register_class(instance);

    let class_name = to_wide("DeskPinsMainWnd");
    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            PCWSTR::from_raw(class_name.as_ptr()),
            windows::core::w!("DeskPins"),
            WS_POPUP,
            CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT,
            HWND_MESSAGE,
            None,
            instance,
            None,
        )
    } {
        Ok(h) if !h.is_invalid() => h,
        _ => return Err(crate::error::Error::App(lang::get("err_wnd_class"))),
    };

    let icon = unsafe { LoadIconW(instance, MAKEINTRESOURCEW(1)) };
    let tray = TrayIcon::create(hwnd, icon);
    // tray double-click setting stored for later use

    unsafe {
        APP_MAIN_WND = hwnd.0 as isize;
        APP_CONFIG = Some(config.clone());
        APP_TRAY = Some(tray);
    }

    hotkey::register_all(
        hwnd,
        config.hotkeys_enabled,
        &config.hotkey_enter_pin,
        &config.hotkey_toggle_pin,
    );

    autopin::init(hwnd, &config);
    if config.autopin_enabled {
        unsafe { SetTimer(hwnd, 1, config.autopin_delay, None) };
    }

    update_tray_tip();
    apply_theme_to_all(hwnd);

    // Message loop
    let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    loop {
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Cleanup
    autopin::term();

    let config = unsafe { APP_CONFIG.take() };
    if let Some(config) = config {
        hotkey::unregister_all(
            hwnd,
            config.hotkeys_enabled,
            &config.hotkey_enter_pin,
            &config.hotkey_toggle_pin,
        );
        unsafe {
            if let Some(ref tray) = APP_TRAY {
                tray.delete();
            }
        }
        config.save().ok();
    }

    Ok(())
}

// --- Window procedure ---

fn register_main_class(instance: HINSTANCE) {
    let name = to_wide("DeskPinsMainWnd");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(main_window_proc),
        hInstance: instance,
        lpszClassName: PCWSTR::from_raw(name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };
}

unsafe extern "system" fn main_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    static mut TASKBAR_CREATED: u32 = 0;

    match msg {
        WM_CREATE => {
            TASKBAR_CREATED = RegisterWindowMessageW(
                PCWSTR::from_raw(to_wide("TaskbarCreated").as_ptr()),
            );
            LRESULT(0)
        }

        WM_DESTROY => {
            pin::remove_all_pins();
            PostQuitMessage(0);
            LRESULT(0)
        }

        WM_ENDSESSION => {
            if wparam.0 != 0 {
                unsafe {
                    if let Some(ref config) = APP_CONFIG {
                        let _ = config.save();
                    }
                }
            }
            LRESULT(0)
        }

        WM_SETTINGCHANGE => {
            if theme::is_theme_change_message(lparam.0 as isize) {
                apply_theme_to_all(hwnd);
            }
            LRESULT(0)
        }

        msg if msg == WM_APP_TRAY => {
            let mouse_msg = (lparam.0 as u32) & 0xFFFF;
            handle_tray_message(hwnd, mouse_msg);
            LRESULT(0)
        }

        msg if msg == WM_APP_TRAYMENU => {
            show_tray_menu(hwnd);
            LRESULT(0)
        }

        WM_COMMAND => {
            let cmd_id = (wparam.0 as u32 & 0xFFFF) as u16;
            if try_remove_pin_by_menu_id(cmd_id) {
                // handled by individual-pin-removal helper
            } else if let Some(cmd) = TrayCommand::from_menu_id(cmd_id) {
                handle_tray_command(hwnd, cmd);
            }
            LRESULT(0)
        }

        WM_HOTKEY => {
            handle_hotkey(hwnd, wparam.0 as i32);
            LRESULT(0)
        }

        msg if msg == WM_PIN_REQ => {
            let x = wparam.0 as i32;
            let y = lparam.0 as i32;
            handle_pin_request(hwnd, x, y);
            LRESULT(0)
        }

        msg if msg == WM_PIN_STATUS => {
            let created = lparam.0 != 0;
            if created {
                PIN_COUNT.fetch_add(1, Ordering::Relaxed);
            } else {
                PIN_COUNT.fetch_sub(1, Ordering::Relaxed);
            }
            update_tray_tip();
            LRESULT(0)
        }

        WM_TIMER => {
            if wparam.0 == 1 {
                unsafe {
                    if let Some(ref config) = APP_CONFIG {
                        autopin::check_pending(config);
                    }
                }
            }
            LRESULT(0)
        }

        _ => {
            if msg == TASKBAR_CREATED {
                unsafe {
                    if let Some(ref tray) = APP_TRAY {
                        let icon = LoadIconW(
                            HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0),
                            MAKEINTRESOURCEW(1),
                        );
                        tray.set_icon(icon);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

// --- Message handlers ---

fn handle_tray_message(hwnd: HWND, mouse_msg: u32) {
    let use_dbl = unsafe {
        APP_CONFIG.as_ref().map(|c| c.double_click_tray).unwrap_or(false)
    };

    match mouse_msg {
        WM_LBUTTONUP => {
            let was_dbl = unsafe {
                let v = APP_TRAY_DBL_CLICKED;
                APP_TRAY_DBL_CLICKED = false;
                v
            };
            if !use_dbl || was_dbl {
                cmd_new_pin(hwnd);
            }
        }
        WM_LBUTTONDBLCLK => {
            unsafe { APP_TRAY_DBL_CLICKED = true; }
            if use_dbl {
                cmd_new_pin(hwnd);
            }
        }
        WM_RBUTTONDOWN => {
            unsafe {
                PostMessageW(hwnd, WM_APP_TRAYMENU, WPARAM(0), LPARAM(0));
            }
        }
        _ => {}
    }
}

fn handle_tray_command(hwnd: HWND, cmd: TrayCommand) {
    match cmd {
        TrayCommand::NewPin => cmd_new_pin(hwnd),
        TrayCommand::RemovePins => cmd_remove_pins(),
        TrayCommand::Options => {
            crate::settings_ui::show_options(Some(hwnd));
        }
        TrayCommand::About => {
            let title = to_wide(&lang::get("about_title"));
            let text = to_wide(&lang::get("about_text"));
            unsafe {
                MessageBoxW(
                    None,
                    PCWSTR::from_raw(text.as_ptr()),
                    PCWSTR::from_raw(title.as_ptr()),
                    MB_ICONINFORMATION | MB_OK,
                );
            }
        }
        TrayCommand::Close => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
    }
}

fn handle_hotkey(hwnd: HWND, id: i32) {
    if overlay::is_active() {
        return;
    }

    if id == hotkey::HotkeyId::EnterPinMode as i32 {
        cmd_new_pin(hwnd);
    } else if id == hotkey::HotkeyId::TogglePin as i32 {
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_invalid() {
            toggle_pin(hwnd, fg);
        }
    }
}

fn handle_pin_request(hwnd: HWND, x: i32, y: i32) {
    let pt = windows::Win32::Foundation::POINT { x, y };
    let hit = unsafe {
        windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(pt)
    };
    if hit.is_invalid() {
        return;
    }

    let target = get_top_parent(hit);

    if is_desktop(target) {
        show_error(hwnd, "err_cannot_pin_desktop");
        return;
    }
    if is_taskbar(target) {
        show_error(hwnd, "err_cannot_pin_taskbar");
        return;
    }

    if has_pin(target) {
        show_error(hwnd, "err_already_topmost");
        return;
    }

    pin_window(hwnd, target);
}

// --- Commands ---

fn cmd_new_pin(hwnd: HWND) {
    // NOTE: overlay::is_active() hangs (FindWindowW issue on Win11).
    // Skipping the check — enter_pin_mode will handle any existing overlay.
    let instance = unsafe {
        HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0)
    };
    if overlay::enter_pin_mode(instance, hwnd).is_none() {
        show_error(hwnd, "err_pin_create");
    }
    // Update tray tip to guide user
    update_tray_tip_pin_mode();
}

fn cmd_remove_pins() {
    pin::remove_all_pins();
}

// --- Pin management ---

fn pin_window(main_wnd: HWND, target: HWND) {
    let instance = unsafe {
        HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0)
    };

    let color = unsafe {
        APP_CONFIG.as_ref().map(|s| s.pin_color).unwrap_or(0x0000FF)
    };

    if let Some(pin_hwnd) = pin::create_pin(instance, main_wnd, color) {
        let poll_rate = unsafe {
            APP_CONFIG.as_ref().map(|s| s.track_rate).unwrap_or(20)
        };

        unsafe {
            PostMessageW(
                pin_hwnd,
                WM_PIN_ASSIGN_WND,
                WPARAM(target.0 as usize),
                LPARAM(poll_rate as isize),
            );
        }
        // ✅ DIAGNOSTIC: confirm pin assigned
        update_tray_tip();
    } else {
        show_error(main_wnd, "err_pin_create");
    }
}

fn toggle_pin(main_wnd: HWND, target: HWND) {
    if has_pin(target) {
        remove_pin_for(target);
    } else {
        pin_window(main_wnd, target);
    }
}

fn has_pin(target: HWND) -> bool {
    let class = pin::class_name();
    unsafe {
        let found = FindWindowW(
            PCWSTR::from_raw(class.as_ptr()),
            PCWSTR::null(),
        );
        let mut found = match found {
            Ok(h) if !h.is_invalid() => h,
            _ => return false,
        };
        loop {
            let pinned = SendMessageW(
                found,
                pin::WM_PIN_GET_PINNED,
                WPARAM::default(),
                LPARAM::default(),
            );
            if HWND(pinned.0 as *mut _) == target {
                return true;
            }
            let next = FindWindowExW(
                None,
                found,
                PCWSTR::from_raw(class.as_ptr()),
                PCWSTR::null(),
            );
            found = match next {
                Ok(h) if !h.is_invalid() => h,
                _ => break,
            };
        }
    }
    false
}

fn remove_pin_for(target: HWND) {
    let class = pin::class_name();
    unsafe {
        let found = FindWindowW(
            PCWSTR::from_raw(class.as_ptr()),
            PCWSTR::null(),
        );
        let mut found = match found {
            Ok(h) if !h.is_invalid() => h,
            _ => return,
        };
        loop {
            let pinned = SendMessageW(
                found,
                pin::WM_PIN_GET_PINNED,
                WPARAM::default(),
                LPARAM::default(),
            );
            if HWND(pinned.0 as *mut _) == target {
                let _ = DestroyWindow(found);
                break;
            }
            let next = FindWindowExW(
                None,
                found,
                PCWSTR::from_raw(class.as_ptr()),
                PCWSTR::null(),
            );
            found = match next {
                Ok(h) if !h.is_invalid() => h,
                _ => break,
            };
        }
    }
}

// --- Helpers ---

fn get_top_parent(hwnd: HWND) -> HWND {
    let mut wnd = hwnd;
    loop {
        let parent = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetAncestor(
                wnd,
                windows::Win32::UI::WindowsAndMessaging::GA_ROOT,
            )
        };
        if parent.is_invalid() || parent == wnd {
            break;
        }
        wnd = parent;
    }
    wnd
}

fn is_desktop(hwnd: HWND) -> bool {
    let class = get_class_name(hwnd);
    class == "Progman" || class == "WorkerW"
}

fn is_taskbar(hwnd: HWND) -> bool {
    let class = get_class_name(hwnd);
    class == "Shell_TrayWnd"
}

fn get_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    unsafe {
        let len = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

fn update_tray_tip() {
    let count = PIN_COUNT.load(Ordering::Relaxed);
    let tip = lang::get_fmt("tray_tip", &count.to_string());
    unsafe {
        if let Some(ref tray) = APP_TRAY {
            tray.set_tip(&tip);
        }
    }
}

fn update_tray_tip_pin_mode() {
    unsafe {
        if let Some(ref tray) = APP_TRAY {
            tray.set_tip("Click on a window to pin it — right-click to cancel");
        }
    }
}

fn apply_theme_to_all(hwnd: HWND) {
    let dark = theme::is_dark_mode();
    theme::apply_theme(hwnd, dark);

    let class = pin::class_name();
    unsafe {
        let found = FindWindowW(
            PCWSTR::from_raw(class.as_ptr()),
            PCWSTR::null(),
        );
        let mut found = match found {
            Ok(h) if !h.is_invalid() => h,
            _ => return,
        };
        loop {
            theme::apply_theme(found, dark);
            let next = FindWindowExW(
                None,
                found,
                PCWSTR::from_raw(class.as_ptr()),
                PCWSTR::null(),
            );
            found = match next {
                Ok(h) if !h.is_invalid() => h,
                _ => break,
            };
        }
    }
}

fn show_error(parent: HWND, key: &str) {
    let msg = lang::get(key);
    let wide = to_wide(&msg);
    let title_wide = to_wide(&lang::get("app_name"));
    unsafe {
        MessageBoxW(
            parent,
            PCWSTR::from_raw(wide.as_ptr()),
            PCWSTR::from_raw(title_wide.as_ptr()),
            MB_ICONERROR | MB_OK | windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(0x00040000u32), // MB_TOPMOST
        );
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    std::ffi::OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
