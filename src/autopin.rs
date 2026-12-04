//! Auto-pin: monitors window creation via `SetWinEventHook` and
//! automatically pins windows matching user-defined rules.
//!
//! Incoming window-creation events are queued with a timestamp and
//! checked periodically (via WM_TIMER) against the configured delay
//! and rule set.
//!
//! The hook sees the whole desktop, so the queue only ever holds top-level
//! windows owned by other processes: our own pins, the pin-mode overlay and
//! the dialogs are filtered out, otherwise a broad rule would keep pinning
//! the pin windows it just created.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CREATE, GA_ROOT, GetAncestor, GetClassNameW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, OBJID_WINDOW, PostMessageW,
    WINEVENT_OUTOFCONTEXT,
};

use crate::config::{AutoPinRule, Config};

/// Message posted to the main window when a new window is created and should be queued.
pub const WM_QUEUE_WINDOW: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;

/// How many windows the pending queue may hold.  Starting an application can
/// create dozens of windows at once, and none of them may grow the queue
/// without bound.
const PENDING_LIMIT: usize = 256;

/// Process id of this application, read by the window-event callback so it can
/// drop the windows we create ourselves.
static OUR_PID: AtomicU32 = AtomicU32::new(0);

/// Internal queue entry.
struct PendingWindow {
    hwnd: isize, // stored as raw isize for Send/Sync
    timestamp: u32,
}

thread_local! {
    /// Engine-thread-only state for the auto-pin subsystem.
    static AUTOPIN_STATE: RefCell<Option<AutopinState>> = const { RefCell::new(None) };
}

struct AutopinState {
    hook: Option<HWINEVENTHOOK>,
    main_wnd: isize,
    pending: VecDeque<PendingWindow>,
}

/// Initialize auto-pin. Returns the hook handle (0 if disabled or failed).
pub fn init(main_wnd: HWND, config: &Config) -> bool {
    OUR_PID.store(std::process::id(), Ordering::Relaxed);

    let state = AutopinState {
        hook: None,
        main_wnd: main_wnd.0 as isize,
        pending: VecDeque::new(),
    };

    AUTOPIN_STATE.with(|s| *s.borrow_mut() = Some(state));

    if config.autopin_enabled {
        install_hook(main_wnd)
    } else {
        true // not an error, just disabled
    }
}

/// Install the WinEvent hook.
fn install_hook(_main_wnd: HWND) -> bool {
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_CREATE,
            None,
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };

    let ok = !hook.is_invalid();
    if ok {
        AUTOPIN_STATE.with(|s| {
            if let Some(state) = s.borrow_mut().as_mut() {
                state.hook = Some(hook);
            }
        });
    }
    ok
}

/// Uninstall the hook and clean up.
pub fn term() {
    AUTOPIN_STATE.with(|s| {
        if let Some(state) = s.borrow_mut().as_mut()
            && let Some(hook) = state.hook.take()
        {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    });
}

/// Process the pending-window queue. Call from a WM_TIMER handler.
/// Checks each pending window against rules after the configured delay.
pub fn check_pending(config: &Config) {
    let now = unsafe { GetTickCount() };

    AUTOPIN_STATE.with(|s| {
        if let Some(state) = s.borrow_mut().as_mut() {
            let main_wnd = HWND(state.main_wnd as *mut _);
            let mut i = state.pending.len();
            while i > 0 {
                i -= 1;
                let entry = &state.pending[i];
                let elapsed = now.wrapping_sub(entry.timestamp);
                if elapsed >= config.autopin_delay {
                    let hwnd = HWND(entry.hwnd as *mut _);
                    // The window may have been destroyed while it waited.
                    if unsafe { IsWindow(hwnd).as_bool() }
                        && window_matches_rules(hwnd, &config.autopin_rules)
                    {
                        let _ = unsafe {
                            PostMessageW(
                                main_wnd,
                                WM_QUEUE_WINDOW,
                                WPARAM(entry.hwnd as usize),
                                LPARAM(0),
                            )
                        };
                    }
                    state.pending.remove(i);
                }
            }
        }
    });
}

/// Add a window to the pending queue.
pub fn queue_window(hwnd: HWND) {
    AUTOPIN_STATE.with(|s| {
        if let Some(state) = s.borrow_mut().as_mut() {
            let now = unsafe { GetTickCount() };
            // A window can report creation more than once; keep a single
            // entry and restart its delay instead of pinning it twice.
            if let Some(entry) = state
                .pending
                .iter_mut()
                .find(|entry| entry.hwnd == hwnd.0 as isize)
            {
                entry.timestamp = now;
                return;
            }
            if state.pending.len() >= PENDING_LIMIT {
                state.pending.pop_front();
            }
            state.pending.push_back(PendingWindow {
                hwnd: hwnd.0 as isize,
                timestamp: now,
            });
        }
    });
}

// --- WinEvent callback ---

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if event != EVENT_OBJECT_CREATE || id_object != OBJID_WINDOW.0 || hwnd.is_invalid() {
        return;
    }

    // The hook is installed for every process and thread on the desktop, so it
    // also reports the windows this application creates (pins, the pin-mode
    // overlay, dialogs, message boxes).  Pinning those is never intended.
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid != 0 && pid == OUR_PID.load(Ordering::Relaxed) {
        return;
    }

    // Child windows are pinned through their top-level window; queueing each
    // control of a new application would pin its UI pieces one by one.
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return;
    }

    queue_window(hwnd);
}

// --- Rule matching ---

/// Check if a window matches any auto-pin rule.
fn window_matches_rules(hwnd: HWND, rules: &[AutoPinRule]) -> bool {
    if !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return false;
    }

    let title = get_window_text(hwnd);
    let class = get_window_class(hwnd);

    rules.iter().any(|rule| rule_matches(rule, &title, &class))
}

/// Match one rule against one window.
///
/// An empty pattern only means "no constraint on this field"; a rule with both
/// fields empty matches nothing, because it would match every window on the
/// desktop.
fn rule_matches(rule: &AutoPinRule, title: &str, class: &str) -> bool {
    if !rule.enabled {
        return false;
    }
    if rule.title_pattern.is_empty() && rule.class_pattern.is_empty() {
        return false;
    }
    (rule.title_pattern.is_empty() || wildmatch(&rule.title_pattern, title))
        && (rule.class_pattern.is_empty() || wildmatch(&rule.class_pattern, class))
}

/// Simple wildcard matching: `*` matches any sequence, `?` matches any single char.
/// Case-insensitive.
fn wildmatch(pattern: &str, text: &str) -> bool {
    if pattern.is_empty() {
        return true; // empty pattern matches everything
    }
    wildmatch_impl(&pattern.to_lowercase(), &text.to_lowercase())
}

fn wildmatch_impl(p: &str, t: &str) -> bool {
    let p: Vec<char> = p.chars().collect();
    let t: Vec<char> = t.chars().collect();
    let plen = p.len();
    let tlen = t.len();

    let mut pi = 0usize;
    let mut ti = 0usize;
    let mut star_idx = usize::MAX;
    let mut match_idx = 0usize;

    while ti < tlen {
        if pi < plen && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < plen && p[pi] == '*' {
            star_idx = pi;
            match_idx = ti;
            pi += 1;
        } else if star_idx != usize::MAX {
            pi = star_idx + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < plen && p[pi] == '*' {
        pi += 1;
    }

    pi == plen
}

fn get_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

fn get_window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    unsafe {
        let len = GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(title: &str, class: &str, enabled: bool) -> AutoPinRule {
        AutoPinRule {
            description: String::new(),
            title_pattern: title.to_string(),
            class_pattern: class.to_string(),
            enabled,
        }
    }

    #[test]
    fn a_rule_without_patterns_matches_nothing() {
        // An all-empty rule used to match every window, including our own pins.
        assert!(!rule_matches(&rule("", "", true), "Notepad", "Notepad"));
        assert!(!rule_matches(&rule("", "", true), "", ""));
    }

    #[test]
    fn an_empty_pattern_leaves_only_that_field_unconstrained() {
        assert!(rule_matches(
            &rule("", "Notepad", true),
            "whatever",
            "Notepad"
        ));
        assert!(!rule_matches(
            &rule("", "Notepad", true),
            "whatever",
            "Chrome_WidgetWin_1"
        ));
        assert!(rule_matches(
            &rule("Doc - *", "", true),
            "Doc - README",
            "Notepad"
        ));
        assert!(!rule_matches(
            &rule("Doc - *", "", true),
            "Picture",
            "Notepad"
        ));
    }

    #[test]
    fn both_patterns_must_match_when_both_are_set() {
        assert!(rule_matches(&rule("*", "Notepad", true), "x", "Notepad"));
        assert!(!rule_matches(&rule("*", "Notepad", true), "x", "Other"));
        assert!(!rule_matches(&rule("x", "*", true), "y", "Other"));
    }

    #[test]
    fn disabled_rules_never_match() {
        assert!(!rule_matches(&rule("*", "*", false), "x", "y"));
    }

    #[test]
    fn wildcards_are_case_insensitive() {
        assert!(wildmatch("*report*", "Q3 REPORT final"));
        assert!(wildmatch("doc?ment", "Document"));
        assert!(!wildmatch("doc?ment", "Docmnt"));
    }
}
