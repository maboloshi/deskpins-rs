//! Main-thread application: message window, tray icon, engine polling and
//! modal dialog dispatch.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, LoadIconW, MSG,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetTimer, SetWindowLongPtrW,
    TranslateMessage, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_POPUP,
};
use windows::core::PCWSTR;

use crate::about;
use crate::config::Config;
use crate::dialog;
use crate::engine::{Command, Engine, Event, PinInfo};
use crate::error::{Error, Result};
use crate::lang;
use crate::options;
use crate::theme;
use crate::tray::{self, TrayAction, TrayIcon};
use crate::win32_raw::MAKEINTRESOURCEW;

const TIMER_POLL: usize = 1;
const POLL_INTERVAL_MS: u32 = 80;
const CLASS_NAME: &str = "DeskPinsMainWnd";
const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;
/// Two shell notifications for one physical gesture arrive back to back;
/// anything closer than this is the same gesture.
const GESTURE_DEBOUNCE: Duration = Duration::from_millis(250);

/// How many modal loops (tray menu, Options, About, message boxes) are
/// currently running.  Their own message loops deliver `WM_TIMER` on this
/// thread, and draining the engine from inside one of them would hand out a
/// second `&mut App` while the first is still on the stack.
static MODAL_DEPTH: AtomicUsize = AtomicUsize::new(0);

/// `RegisterWindowMessageW("TaskbarCreated")` result, read by the window
/// procedure without going through `App`.
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

struct ModalScope;

impl ModalScope {
    fn enter() -> Self {
        MODAL_DEPTH.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for ModalScope {
    fn drop(&mut self) {
        MODAL_DEPTH.fetch_sub(1, Ordering::Relaxed);
    }
}

struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct App {
    hwnd: HWND,
    engine: Engine,
    cfg: Config,
    pins: Vec<PinInfo>,
    tray: TrayIcon,
    modal: bool,
    last_left_click: Option<Instant>,
    last_menu_open: Option<Instant>,
    /// A double-click was seen but the left button is still down; pin mode
    /// starts once it is released.
    pending_pin: bool,
}

pub fn run() -> Result<()> {
    dialog::init_common_controls();

    let cfg = Config::load()?;
    lang::set_language(&cfg.language);

    // Single instance: keep the mutex alive for the whole process.
    let name = dialog::wide("EFDeskPinsRunning");
    let Ok(mutex) = (unsafe { CreateMutexW(None, false, PCWSTR::from_raw(name.as_ptr())) }) else {
        // Without the mutex two instances would share the engine state, so
        // refuse to start instead of silently dropping the guarantee.
        return Err(Error::App(lang::get("err_single_instance")));
    };
    let _instance_guard = InstanceGuard(mutex);
    // Only meaningful for the handle that was just returned: Windows sets
    // `ERROR_ALREADY_EXISTS` when this call opened an existing mutex.  The
    // windows crate's wrapper reads the error but never resets it.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        dialog::message_box(HWND::default(), &lang::get("err_already_running"), false);
        return Ok(());
    }

    let instance = HINSTANCE(
        unsafe { GetModuleHandleW(PCWSTR::null()) }
            .unwrap_or_default()
            .0,
    );

    let mut engine = Engine::spawn(&cfg).map_err(Error::App)?;

    // The `TaskbarCreated` broadcast can only reach a normal top-level
    // window, so register it before the window exists.
    let taskbar_created = unsafe {
        RegisterWindowMessageW(PCWSTR::from_raw(dialog::wide("TaskbarCreated").as_ptr()))
    };
    TASKBAR_CREATED_MSG.store(taskbar_created, Ordering::Relaxed);

    register_main_class(instance);
    let class = dialog::wide(CLASS_NAME);
    // A hidden top-level window, not HWND_MESSAGE: message-only windows do
    // not receive the broadcasts this window needs (TaskbarCreated,
    // WM_SETTINGCHANGE, WM_ENDSESSION).
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            PCWSTR::from_raw(class.as_ptr()),
            PCWSTR::from_raw(dialog::wide("DeskPins").as_ptr()),
            WS_POPUP,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            instance,
            None,
        )
    };
    let hwnd = match hwnd {
        Ok(hwnd) if !hwnd.is_invalid() => hwnd,
        _ => {
            engine.shutdown();
            return Err(Error::App(lang::get("err_wnd_class")));
        }
    };

    // The tray menu is drawn by the shell, which only honours the dark theme
    // after the process opts in through uxtheme.
    theme::apply_menu_theme(hwnd);

    let icon = unsafe { LoadIconW(instance, MAKEINTRESOURCEW(1)) }.unwrap_or_default();
    let mut tray = TrayIcon::new(hwnd, icon);
    if !tray.add() {
        dialog::message_box(hwnd, &lang::get("err_tray_icon"), true);
    }

    let app = Box::new(App {
        hwnd,
        engine,
        cfg,
        pins: Vec::new(),
        tray,
        modal: false,
        last_left_click: None,
        last_menu_open: None,
        pending_pin: false,
    });
    let app_ptr = Box::into_raw(app);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app_ptr as isize);
    }
    // `poll_engine` is the only consumer of engine events, so without this
    // timer the pin list, the tray tooltip and every warning would stop
    // updating with nothing to indicate why.
    if unsafe { SetTimer(hwnd, TIMER_POLL, POLL_INTERVAL_MS, None) } == 0 {
        // Drop the pointer first: WM_DESTROY below would otherwise reach a
        // freed `App`.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(hwnd);
        }
        let mut app = unsafe { Box::from_raw(app_ptr) };
        app.shutdown();
        return Err(Error::App(lang::get("err_timer")));
    }

    if std::env::var_os("DESKPINS_DEV_OPTIONS").is_some() {
        unsafe {
            (*app_ptr).show_options();
        }
    }
    if std::env::var_os("DESKPINS_DEV_ABOUT").is_some() {
        unsafe {
            (*app_ptr).show_about();
        }
    }

    let mut msg = MSG::default();
    loop {
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if ret.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    let mut app = unsafe { Box::from_raw(app_ptr) };
    app.shutdown();
    Ok(())
}

fn register_main_class(instance: HINSTANCE) {
    let class = dialog::wide(CLASS_NAME);
    let icon = unsafe { LoadIconW(instance, MAKEINTRESOURCEW(1)) }.unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(main_proc),
        hInstance: instance,
        hIcon: icon,
        lpszClassName: PCWSTR::from_raw(class.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassExW(&wc);
    }
}

impl App {
    fn shutdown(&mut self) {
        self.engine.shutdown();
        self.tray.remove();
        let _ = self.cfg.save();
    }

    fn update_tip(&mut self) {
        let tip = lang::get_fmt("tray_tip", &self.pins.len().to_string());
        self.tray.set_tip(&tip);
    }

    fn poll_engine(&mut self) {
        let events: Vec<Event> = self.engine.drain();
        for event in events {
            match event {
                Event::Pins(pins) => {
                    self.pins = pins;
                    self.update_tip();
                }
                Event::Error(key) => {
                    let _modal = ModalScope::enter();
                    dialog::message_box(self.hwnd, &lang::get(key), true);
                }
                Event::Warning(key) => {
                    let _modal = ModalScope::enter();
                    dialog::message_box(self.hwnd, &lang::get(key), false);
                }
                Event::Config(cfg) => self.cfg = cfg,
            }
        }
    }

    fn send(&self, command: Command) {
        self.engine.handle().send(command);
    }

    fn new_pin(&self) {
        self.send(Command::EnterPinMode);
    }

    fn show_options(&mut self) {
        if self.modal {
            return;
        }
        self.modal = true;
        let chosen = {
            let _modal = ModalScope::enter();
            options::show(self.hwnd, &self.cfg)
        };
        if let Some(cfg) = chosen {
            self.cfg = cfg;
            lang::set_language(&self.cfg.language);
            self.update_tip();
            self.send(Command::Apply(Box::new(self.cfg.clone())));
        }
        self.modal = false;
        // Events raised while the dialog was open are dispatched now.
        self.poll_engine();
    }

    fn show_about(&mut self) {
        if self.modal {
            return;
        }
        self.modal = true;
        {
            let _modal = ModalScope::enter();
            about::show(self.hwnd, self.pins.len());
        }
        self.modal = false;
    }

    fn handle_tray(&mut self, wparam: WPARAM, lparam: LPARAM) {
        if self.modal {
            return;
        }
        let event = (lparam.0 as u32) & 0xFFFF;
        let x = (wparam.0 as u32 & 0xFFFF) as i16 as i32;
        let y = (((wparam.0 as u32) >> 16) & 0xFFFF) as i16 as i32;

        match event {
            WM_LBUTTONUP | NIN_SELECT | NIN_KEYSELECT => self.tray_left_click(),
            WM_LBUTTONDBLCLK => self.tray_double_click(),
            WM_RBUTTONUP | WM_CONTEXTMENU => self.tray_menu(x, y),
            _ => {}
        }
    }

    /// The shell reports one left click as both `WM_LBUTTONUP` and
    /// `NIN_SELECT`; collapse them so the gesture runs once.
    fn tray_left_click(&mut self) {
        let now = Instant::now();
        if self
            .last_left_click
            .is_some_and(|last| now.duration_since(last) < GESTURE_DEBOUNCE)
        {
            return;
        }
        self.last_left_click = Some(now);
        if !self.cfg.double_click_tray {
            self.new_pin();
        }
    }

    fn tray_double_click(&mut self) {
        self.last_left_click = Some(Instant::now());
        if self.cfg.double_click_tray {
            // The shell reports the double click on the *second button
            // down*, while pin mode arms its overlay with an injected
            // click.  Starting it now would lose that click (the button is
            // already down) and leave an unarmed overlay that blocks every
            // later attempt, so wait for the release first.
            self.pending_pin = true;
        }
    }

    /// Starts the pin mode a double-click asked for once the button is up.
    fn poll_pending_pin(&mut self) {
        if !self.pending_pin {
            return;
        }
        let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000 != 0 };
        if down {
            return;
        }
        self.pending_pin = false;
        self.new_pin();
    }

    /// The shell reports one right click as both `WM_RBUTTONUP` and
    /// `WM_CONTEXTMENU`; without the debounce the menu would open twice.
    fn tray_menu(&mut self, x: i32, y: i32) {
        let now = Instant::now();
        if self
            .last_menu_open
            .is_some_and(|last| now.duration_since(last) < GESTURE_DEBOUNCE)
        {
            return;
        }
        self.last_menu_open = Some(now);

        // `TrackPopupMenu` runs its own message loop, so the pin list is
        // snapshotted here and the poll timer is kept out of `App` meanwhile.
        let pins = self.pins.clone();
        let chosen = {
            let _modal = ModalScope::enter();
            tray::show_menu(self.hwnd, &pins, x, y)
        };
        if let Some(action) = chosen {
            self.handle_action(action);
        }
        self.poll_engine();
    }

    fn handle_action(&mut self, action: TrayAction) {
        match action {
            TrayAction::NewPin => self.new_pin(),
            TrayAction::RemoveAll => self.send(Command::RemoveAllPins),
            TrayAction::RemovePin(id) => self.send(Command::RemovePin(id)),
            TrayAction::Options => self.show_options(),
            TrayAction::About => self.show_about(),
            TrayAction::Close => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
        }
    }
}

unsafe extern "system" fn main_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let app_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    let taskbar_created = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);

    match msg {
        WM_TIMER => {
            // A modal loop dispatches the poll timer on this same thread; do
            // not enter `App` again while it is borrowed by the caller.
            if wparam.0 == TIMER_POLL
                && !app_ptr.is_null()
                && MODAL_DEPTH.load(Ordering::Relaxed) == 0
            {
                (*app_ptr).poll_engine();
                (*app_ptr).poll_pending_pin();
            }
            LRESULT(0)
        }
        msg if msg == tray::WM_TRAYICON && !app_ptr.is_null() => {
            if MODAL_DEPTH.load(Ordering::Relaxed) == 0 {
                (*app_ptr).handle_tray(wparam, lparam);
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            // Open dialogs receive this broadcast themselves and repaint; the
            // tray menu has no window of its own, so the opt-in is refreshed
            // here to make a running icon follow a light/dark switch.
            if !app_ptr.is_null() && theme::is_theme_change_message(lparam.0) {
                theme::apply_menu_theme(hwnd);
            }
            LRESULT(0)
        }
        WM_ENDSESSION => {
            if wparam.0 != 0 && !app_ptr.is_null() {
                let _ = (*app_ptr).cfg.save();
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            if !app_ptr.is_null() {
                (*app_ptr).tray.remove();
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        msg if msg != 0 && msg == taskbar_created && !app_ptr.is_null() => {
            (*app_ptr).tray.re_add();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
