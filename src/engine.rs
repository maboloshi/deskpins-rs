//! Pin-engine thread: owns the Win32 message loop, tray-independent state,
//! pin/overlay windows, global hotkeys and the Auto-Pin hook.
//!
//! The Slint UI thread talks to this thread through a channel plus a posted
//! wake-up message; this thread reports back through an event channel.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW,
    FindWindowW, GA_ROOT, GetAncestor, GetClassNameW, GetForegroundWindow, GetMessageW,
    GetWindowLongPtrW, HWND_MESSAGE, IsWindow, KillTimer, MSG, PostMessageW, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetTimer, SetWindowLongPtrW, TranslateMessage,
    WINDOW_LONG_PTR_INDEX, WM_APP, WM_DESTROY, WM_HOTKEY, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW,
    WS_POPUP, WindowFromPoint,
};
use windows::core::{PCWSTR, w as wstr};

use crate::autopin;
use crate::config::Config;
use crate::hotkey;
use crate::overlay::{self, WM_PIN_REQ};
use crate::pin::{self, WM_PIN_STATUS};

#[link(name = "imm32")]
unsafe extern "system" {
    /// `TRUE` on success.  Disables the IME for the given thread; must be
    /// called before that thread's first top-level window receives
    /// `WM_CREATE`.
    fn ImmDisableIME(id_thread: u32) -> i32;
}

const WM_ENGINE_WAKE: u32 = WM_APP + 20;

#[derive(Debug, Clone)]
pub enum Command {
    EnterPinMode,
    RemoveAllPins,
    RemovePin(u64),
    Apply(Box<Config>),
    Shutdown,
}

#[derive(Debug, Clone)]
pub struct PinInfo {
    pub id: u64,
    pub title: String,
}

#[derive(Debug)]
pub enum Event {
    Pins(Vec<PinInfo>),
    /// The engine replaced the running configuration (for example after a
    /// hotkey registration failed and the previous values were restored).
    Config(Config),
    Error(&'static str),
    Warning(&'static str),
}

#[derive(Clone)]
pub struct Handle {
    tx: Sender<Command>,
    hwnd: isize,
}

impl Handle {
    pub fn send(&self, cmd: Command) {
        if self.tx.send(cmd).is_ok() && self.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(self.hwnd as *mut _),
                    WM_ENGINE_WAKE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

pub struct Engine {
    handle: Handle,
    events: Receiver<Event>,
    join: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn spawn(config: &Config) -> Result<Self, String> {
        let cfg = config.clone();
        let (tx, rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();

        let join = thread::Builder::new()
            .name("deskpins-engine".into())
            .spawn(move || engine_main(cfg, rx, event_tx, ready_tx))
            .map_err(|e| format!("failed to start pin engine: {e}"))?;

        let hwnd = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "pin engine did not start".to_string())??;

        Ok(Self {
            handle: Handle { tx, hwnd },
            events: event_rx,
            join: Some(join),
        })
    }

    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }

    pub fn drain(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn shutdown(&mut self) {
        if let Some(join) = self.join.take() {
            self.handle.send(Command::Shutdown);
            let _ = join.join();
        }
    }
}

struct Ctx {
    hwnd: HWND,
    rx: Receiver<Command>,
    events: Sender<Event>,
    config: Config,
    overlay: Option<HWND>,
}

fn engine_main(
    config: Config,
    rx: Receiver<Command>,
    event_tx: Sender<Event>,
    ready_tx: Sender<Result<isize, String>>,
) {
    // Every window on this thread is a decoration: the pin, the pin-mode
    // overlay and the engine's own message window never take text input.  If
    // the IME is left enabled, Windows attaches a 64-bit IME/TSF input context
    // to each new pin window: the first click on a fresh pin then waits for
    // `WM_IME_SETCONTEXT`/`WM_SETFOCUS` before `WM_LBUTTONDOWN` is delivered
    // (measured at ~630 ms, against ~30 ms for the original 32-bit DeskPins on
    // the same machine).  Disabling it here also keeps the text-input stack
    // (about 40 MB) out of the process.  A failure only restores that old
    // behaviour, so the result is not worth reporting to the user.
    unsafe {
        ImmDisableIME(GetCurrentThreadId());
    }

    unsafe {
        let inst = HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0);
        pin::register_class(inst);
        overlay::register_class(inst);
        register_engine_class(inst);

        let class = wide("DeskPinsEngineWnd");
        let hwnd = match CreateWindowExW(
            WS_EX_TOOLWINDOW,
            PCWSTR::from_raw(class.as_ptr()),
            wstr!("DeskPinsEngine"),
            WS_POPUP,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            HWND_MESSAGE,
            None,
            inst,
            None,
        ) {
            Ok(h) if !h.is_invalid() => h,
            _ => {
                let _ = ready_tx.send(Err("could not create engine window".into()));
                return;
            }
        };

        if !hotkey::register_all(
            hwnd,
            config.hotkeys_enabled,
            &config.hotkey_enter_pin,
            &config.hotkey_toggle_pin,
        ) {
            let _ = event_tx.send(Event::Warning("err_hotkey"));
        }
        autopin::init(hwnd, &config);
        if config.autopin_enabled {
            arm_autopin_timer(hwnd, &event_tx, config.autopin_delay);
        }

        let ctx = Box::new(Ctx {
            hwnd,
            rx,
            events: event_tx,
            config,
            overlay: None,
        });
        let ctx_ptr = Box::into_raw(ctx);
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(-21), ctx_ptr as isize);

        let _ = ready_tx.send(Ok(hwnd.0 as isize));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        drop(Box::from_raw(ctx_ptr));
    }
}

fn register_engine_class(inst: HINSTANCE) {
    let name = wide("DeskPinsEngineWnd");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(engine_proc),
        hInstance: inst,
        lpszClassName: PCWSTR::from_raw(name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
    }
}

unsafe extern "system" fn engine_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(-21)) as *mut Ctx;
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ctx = &mut *ptr;

    match msg {
        WM_ENGINE_WAKE => {
            while let Ok(cmd) = ctx.rx.try_recv() {
                if !handle_command(ctx, cmd) {
                    break;
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            handle_hotkey(ctx, wparam.0 as i32);
            LRESULT(0)
        }
        msg if msg == WM_PIN_REQ => {
            ctx.overlay = None;
            handle_pin_request(ctx, wparam.0 as i32, lparam.0 as i32);
            LRESULT(0)
        }
        msg if msg == WM_PIN_STATUS => {
            emit_pins(ctx);
            LRESULT(0)
        }
        msg if msg == autopin::WM_QUEUE_WINDOW => {
            let target = HWND(wparam.0 as *mut _);
            // Auto-Pin goes through the same gates as a manual click, minus
            // the message boxes: a window that is already pinned, the
            // desktop or the taskbar is skipped silently.
            if pin_block_reason(target).is_none() {
                // Auto-Pin never takes the foreground: the window appeared on
                // its own, and stealing focus from what the user is typing
                // into would be hostile.
                pin_window(ctx, target, false);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == 1 {
                autopin::check_pending(&ctx.config);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Returns false when the engine should stop.
unsafe fn handle_command(ctx: &mut Ctx, cmd: Command) -> bool {
    match cmd {
        Command::EnterPinMode => start_pin_mode(ctx),
        Command::RemoveAllPins => {
            pin::remove_all_pins();
            emit_pins(ctx);
        }
        Command::RemovePin(id) => {
            for pin in pin::enumerate_pins() {
                if pin.0 as usize as u64 == id {
                    let _ = DestroyWindow(pin);
                    break;
                }
            }
            emit_pins(ctx);
        }
        Command::Apply(cfg) => apply_config(ctx, *cfg),
        Command::Shutdown => {
            cleanup(ctx);
            return false;
        }
    }
    true
}

unsafe fn cleanup(ctx: &mut Ctx) {
    autopin::term();
    hotkey::unregister_all(
        ctx.hwnd,
        ctx.config.hotkeys_enabled,
        &ctx.config.hotkey_enter_pin,
        &ctx.config.hotkey_toggle_pin,
    );
    pin::remove_all_pins();
    if let Some(overlay) = ctx.overlay.take()
        && IsWindow(overlay).as_bool()
    {
        let _ = DestroyWindow(overlay);
    }
    let _ = DestroyWindow(ctx.hwnd);
}

unsafe fn apply_config(ctx: &mut Ctx, new_cfg: Config) {
    let old = std::mem::replace(&mut ctx.config, new_cfg.clone());

    if old.hotkeys_enabled != new_cfg.hotkeys_enabled
        || old.hotkey_enter_pin != new_cfg.hotkey_enter_pin
        || old.hotkey_toggle_pin != new_cfg.hotkey_toggle_pin
    {
        hotkey::unregister_all(
            ctx.hwnd,
            old.hotkeys_enabled,
            &old.hotkey_enter_pin,
            &old.hotkey_toggle_pin,
        );
        if !hotkey::register_all(
            ctx.hwnd,
            new_cfg.hotkeys_enabled,
            &new_cfg.hotkey_enter_pin,
            &new_cfg.hotkey_toggle_pin,
        ) {
            // Registration can fail after the first hotkey was accepted, so
            // drop whatever the new configuration managed to register, put the
            // previous hotkeys back and keep the configuration on disk in step
            // with what is actually registered.
            hotkey::unregister_all(
                ctx.hwnd,
                new_cfg.hotkeys_enabled,
                &new_cfg.hotkey_enter_pin,
                &new_cfg.hotkey_toggle_pin,
            );
            ctx.config.hotkeys_enabled = old.hotkeys_enabled;
            ctx.config.hotkey_enter_pin = old.hotkey_enter_pin.clone();
            ctx.config.hotkey_toggle_pin = old.hotkey_toggle_pin.clone();
            let restored = hotkey::register_all(
                ctx.hwnd,
                old.hotkeys_enabled,
                &old.hotkey_enter_pin,
                &old.hotkey_toggle_pin,
            );
            let _ = ctx.config.save();
            let _ = ctx.events.send(Event::Config(ctx.config.clone()));
            if restored {
                let _ = ctx.events.send(Event::Warning("err_hotkey_reverted"));
            } else {
                let _ = ctx.events.send(Event::Error("err_hotkey"));
            }
        }
    }

    if old.track_rate != new_cfg.track_rate {
        for pin in pin::enumerate_pins() {
            let _ = SendMessageW(
                pin,
                pin::WM_PIN_RESET_TIMER,
                WPARAM(new_cfg.track_rate as usize),
                LPARAM(0),
            );
        }
    }

    // The pin is a decoration the user just changed; applying it only to pins
    // created afterwards would leave the windows already on screen stale.
    if old.pin_color != new_cfg.pin_color || old.pin_size != new_cfg.pin_size {
        for pin in pin::enumerate_pins() {
            if old.pin_color != new_cfg.pin_color {
                let _ = SendMessageW(
                    pin,
                    pin::WM_PIN_SET_COLOR,
                    WPARAM(new_cfg.pin_color as usize),
                    LPARAM(0),
                );
            }
            if old.pin_size != new_cfg.pin_size {
                let _ = SendMessageW(
                    pin,
                    pin::WM_PIN_SET_SIZE,
                    WPARAM(new_cfg.pin_size as usize),
                    LPARAM(0),
                );
            }
        }
    }

    if old.autopin_enabled != new_cfg.autopin_enabled || old.autopin_delay != new_cfg.autopin_delay
    {
        kill_timer(ctx.hwnd, 1);
        autopin::term();
        autopin::init(ctx.hwnd, &new_cfg);
        if new_cfg.autopin_enabled {
            arm_autopin_timer(ctx.hwnd, &ctx.events, new_cfg.autopin_delay);
        }
    }
}

/// Arms the Auto-Pin sweep timer.
///
/// Nothing else drains the queue of windows waiting out their delay, so when
/// Windows refuses the timer Auto-Pin would quietly never fire while still
/// piling entries up.  Shut the hook down and say so instead.
unsafe fn arm_autopin_timer(hwnd: HWND, events: &Sender<Event>, delay: u32) {
    if unsafe { SetTimer(hwnd, 1, delay, None) } == 0 {
        autopin::term();
        let _ = events.send(Event::Warning("warn_autopin_timer"));
    }
}

unsafe fn kill_timer(hwnd: HWND, id: usize) {
    let _ = KillTimer(hwnd, id);
}

unsafe fn start_pin_mode(ctx: &mut Ctx) {
    if let Some(overlay) = ctx.overlay {
        if IsWindow(overlay).as_bool() {
            return;
        }
        ctx.overlay = None;
    }

    let inst = HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0);
    match overlay::enter_pin_mode(inst, ctx.hwnd) {
        Some(h) => ctx.overlay = Some(h),
        None => {
            let _ = ctx.events.send(Event::Error("err_pin_create"));
        }
    }
}

unsafe fn handle_hotkey(ctx: &mut Ctx, id: i32) {
    if ctx.overlay.is_some_and(|h| IsWindow(h).as_bool()) {
        return;
    }
    if id == hotkey::HotkeyId::EnterPinMode as i32 {
        start_pin_mode(ctx);
    } else if id == hotkey::HotkeyId::TogglePin as i32 {
        let fg = GetForegroundWindow();
        if !fg.is_invalid() {
            toggle_pin(ctx, fg);
        }
    }
}

unsafe fn handle_pin_request(ctx: &mut Ctx, x: i32, y: i32) {
    let hit = WindowFromPoint(POINT { x, y });
    if hit.is_invalid() {
        let _ = ctx.events.send(Event::Error("err_no_window"));
        return;
    }

    let target = get_top_parent(hit);
    if let Some(reason) = pin_block_reason(target) {
        let _ = ctx.events.send(Event::Error(reason));
        return;
    }

    // The user clicked this window to pin it, so it should also come to the
    // front, as it does in the original DeskPins.
    pin_window(ctx, target, true);
}

/// Why `target` must not be pinned, if it must not be.  The click path turns
/// the reason into a message box; the Auto-Pin path drops the window silently.
unsafe fn pin_block_reason(target: HWND) -> Option<&'static str> {
    if target.is_invalid() || !IsWindow(target).as_bool() {
        return Some("err_no_window");
    }
    if is_desktop(target) {
        return Some("err_cannot_pin_desktop");
    }
    if is_taskbar(target) {
        return Some("err_cannot_pin_taskbar");
    }
    if has_pin(target) {
        return Some("err_already_topmost");
    }
    None
}

unsafe fn pin_window(ctx: &mut Ctx, target: HWND, bring_to_front: bool) {
    let inst = HINSTANCE(GetModuleHandleW(PCWSTR::null()).unwrap_or_default().0);
    if pin::create_pin(
        inst,
        ctx.hwnd,
        ctx.config.pin_color,
        ctx.config.pin_size,
        target,
        ctx.config.track_rate,
        bring_to_front,
    )
    .is_none()
    {
        let _ = ctx.events.send(Event::Error("err_pin_create"));
        return;
    }
    emit_pins(ctx);
}

unsafe fn toggle_pin(ctx: &mut Ctx, target: HWND) {
    if has_pin(target) {
        remove_pin_for(target);
        emit_pins(ctx);
    } else {
        pin_window(ctx, target, false);
    }
}

unsafe fn has_pin(target: HWND) -> bool {
    let class = pin::class_name();
    let mut found = match FindWindowW(PCWSTR::from_raw(class.as_ptr()), PCWSTR::null()) {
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
        found = match FindWindowExW(
            None,
            found,
            PCWSTR::from_raw(class.as_ptr()),
            PCWSTR::null(),
        ) {
            Ok(h) if !h.is_invalid() => h,
            _ => return false,
        };
    }
}

unsafe fn remove_pin_for(target: HWND) {
    let class = pin::class_name();
    let mut found = match FindWindowW(PCWSTR::from_raw(class.as_ptr()), PCWSTR::null()) {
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
            return;
        }
        found = match FindWindowExW(
            None,
            found,
            PCWSTR::from_raw(class.as_ptr()),
            PCWSTR::null(),
        ) {
            Ok(h) if !h.is_invalid() => h,
            _ => return,
        };
    }
}

unsafe fn emit_pins(ctx: &Ctx) {
    let pins: Vec<PinInfo> = pin::enumerate_pins()
        .into_iter()
        .map(|h| PinInfo {
            id: h.0 as usize as u64,
            title: short_title(&pin::get_target_title(h)),
        })
        .collect();
    let _ = ctx.events.send(Event::Pins(pins));
}

fn short_title(title: &str) -> String {
    if title.chars().count() > 60 {
        let mut s: String = title.chars().take(59).collect();
        s.push('…');
        s
    } else {
        title.to_string()
    }
}

unsafe fn get_top_parent(hwnd: HWND) -> HWND {
    let mut wnd = hwnd;
    loop {
        let parent = GetAncestor(wnd, GA_ROOT);
        if parent.is_invalid() || parent == wnd {
            break;
        }
        wnd = parent;
    }
    wnd
}

unsafe fn is_desktop(hwnd: HWND) -> bool {
    let class = get_class_name(hwnd);
    class == "Progman" || class == "WorkerW"
}

unsafe fn is_taskbar(hwnd: HWND) -> bool {
    get_class_name(hwnd) == "Shell_TrayWnd"
}

unsafe fn get_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = GetClassNameW(hwnd, &mut buf);
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

fn wide(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}
