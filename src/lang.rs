//! Multi-language string table.
//!
//! Language JSON files are embedded at compile time via `include_str!`.
//! Empty-string keys default to the English string.

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use crate::win32_raw::LOCALE_NAME_MAX_LENGTH;

static STRINGS: LazyLock<RwLock<HashMap<String, String>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));
static CURRENT_LANG: LazyLock<RwLock<String>> =
    LazyLock::new(|| RwLock::new(String::new()));

/// Language definitions embedded at compile time.
const LANG_EN: &str = include_str!("../resources/lang/en.json");
const LANG_ZH_CN: &str = include_str!("../resources/lang/zh-CN.json");

/// Set the active language. Pass "" for system default (Windows display language).
pub fn set_language(code: &str) {
    let code = if code.is_empty() {
        system_language()
    } else {
        code.to_string()
    };

    let json = match code.as_str() {
        "zh-CN" | "zh" | "zh-Hans" => LANG_ZH_CN,
        _ => LANG_EN,
    };

    if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(json) {
        *STRINGS.write().unwrap() = map;
    }
    *CURRENT_LANG.write().unwrap() = code;
}

/// Get a string by key. Returns the key itself if not found.
pub fn get(key: &str) -> String {
    STRINGS
        .read()
        .unwrap()
        .get(key)
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Get a string with a single `{}` replaced.
pub fn get_fmt(key: &str, arg: &str) -> String {
    get(key).replace("{}", arg)
}

/// Get the current language code.
pub fn current_lang() -> String {
    CURRENT_LANG.read().unwrap().clone()
}

/// Detect the system UI language from Windows.
fn system_language() -> String {
    let mut buf = [0u16; LOCALE_NAME_MAX_LENGTH as usize];
    unsafe {
        let len = windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf);
        if len > 0 {
            let s = String::from_utf16_lossy(&buf[..len as usize]);
            if s.starts_with("zh") {
                return "zh-CN".to_string();
            }
        }
    }
    "en".to_string()
}

/// List of available language codes (for the settings UI).
pub fn available_languages() -> Vec<(&'static str, &'static str)> {
    vec![
        ("en", "English"),
        ("zh-CN", "简体中文"),
    ]
}
