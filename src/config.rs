//! Application configuration — persisted as JSON in %APPDATA%/DeskPins/config.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::error::Result;

/// A single auto-pin rule.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoPinRule {
    pub description: String,
    pub title_pattern: String,
    pub class_pattern: String,
    pub enabled: bool,
}

impl Default for AutoPinRule {
    fn default() -> Self {
        Self {
            description: String::new(),
            title_pattern: String::new(),
            class_pattern: String::new(),
            enabled: true,
        }
    }
}

/// Hotkey definition (modifiers + virtual-key code).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HotkeyDef {
    pub vk: u32,
    pub modifiers: u32,
}

impl HotkeyDef {
    pub fn none() -> Self {
        Self {
            vk: 0,
            modifiers: 0,
        }
    }
}

/// All user-configurable options.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    // --- Pins ---
    /// Pin colour in 0xBBGGRR format.
    pub pin_color: u32,
    /// Tracking poll interval in milliseconds.
    pub track_rate: u32,
    /// Require double-click on tray to enter pin mode.
    pub double_click_tray: bool,
    /// Launch with Windows.
    pub run_on_startup: bool,

    // --- Hotkeys ---
    pub hotkeys_enabled: bool,
    pub hotkey_enter_pin: HotkeyDef,
    pub hotkey_toggle_pin: HotkeyDef,

    // --- Auto-pin ---
    pub autopin_enabled: bool,
    pub autopin_delay: u32,
    pub autopin_rules: Vec<AutoPinRule>,

    // --- Language ---
    /// Language code, e.g. "en" or "zh-CN".
    pub language: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pin_color: 0x0000FF, // red (BGR)
            track_rate: 20,
            double_click_tray: false,
            run_on_startup: false,

            hotkeys_enabled: true,
            // Ctrl+F11
            hotkey_enter_pin: HotkeyDef {
                vk: 0x7A,          // VK_F11
                modifiers: 0x0002, // MOD_CONTROL
            },
            // Ctrl+F12
            hotkey_toggle_pin: HotkeyDef {
                vk: 0x7B, // VK_F12
                modifiers: 0x0002,
            },

            autopin_enabled: false,
            autopin_delay: 200,
            autopin_rules: vec![],

            language: String::new(), // empty = system default
        }
    }
}

impl Config {
    /// Directory where config is stored.
    fn config_dir() -> PathBuf {
        let mut dir = dirs_appdata();
        dir.push("DeskPins");
        dir
    }

    /// Full path to config file.
    fn config_path() -> PathBuf {
        let mut p = Self::config_dir();
        p.push("config.json");
        p
    }

    /// Load config from disk, returning defaults if the file doesn't exist.
    pub fn load() -> Result<Self> {
        let path = Self::config_path();
        if path.exists() {
            let s = std::fs::read_to_string(&path)?;
            Ok(serde_json::from_str(&s)?)
        } else {
            let cfg = Config::default();
            cfg.save()?;
            Ok(cfg)
        }
    }

    /// Persist config to disk.
    pub fn save(&self) -> Result<()> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)?;
        let s = serde_json::to_string_pretty(self)?;
        std::fs::write(Self::config_path(), s)?;
        Ok(())
    }
}

/// Returns the user's AppData/Roaming directory.
fn dirs_appdata() -> PathBuf {
    // Use %APPDATA% env var
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata)
    } else {
        // Fallback
        let mut home = dirs_profile();
        home.push("AppData");
        home.push("Roaming");
        home
    }
}

fn dirs_profile() -> PathBuf {
    if let Ok(home) = std::env::var("USERPROFILE") {
        PathBuf::from(home)
    } else {
        PathBuf::from(".")
    }
}
