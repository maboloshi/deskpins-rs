//! Application configuration — persisted as JSON in %APPDATA%/DeskPins/config.json.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
///
/// `default` keeps every older `config.json` loadable: a build that adds a
/// field must not make the previous file unreadable, because `Config::load`
/// moves an unparsable file aside and falls back to the defaults, losing the
/// user's hotkeys, colour and Auto-Pin rules.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    // --- Pins ---
    /// Pin colour in `0x00BBGGRR` format, the same layout as a Win32
    /// `COLORREF`; the options dialog passes it to and from `ChooseColorW`
    /// without swapping channels.
    pub pin_color: u32,
    /// Pin marker edge length in DIPs (96-DPI pixels).  The pin is drawn at
    /// this size scaled by the target window's DPI.
    pub pin_size: u32,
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
            pin_size: 24,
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
    /// Keep values inside the range the UI allows.  The file is plain text,
    /// and a zero tracking rate or delay would spin the engine thread.
    fn sanitise(&mut self) {
        self.pin_size = self.pin_size.clamp(12, 48);
        self.track_rate = self.track_rate.clamp(5, 1000);
        self.autopin_delay = self.autopin_delay.max(10);
    }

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
    ///
    /// A damaged file is moved aside as `config.json.bak` instead of making
    /// the application fail to start with no way back.
    pub fn load() -> Result<Self> {
        let path = Self::config_path();
        if path.exists() {
            if let Ok(s) = std::fs::read_to_string(&path)
                && let Ok(mut cfg) = serde_json::from_str::<Self>(&s)
            {
                cfg.sanitise();
                return Ok(cfg);
            }
            Self::quarantine(&path);
        }

        let mut cfg = Config::default();
        cfg.sanitise();
        cfg.save()?;
        Ok(cfg)
    }

    /// Move an unreadable file aside so the next save can succeed.
    fn quarantine(path: &Path) {
        let _ = std::fs::rename(path, path.with_extension("json.bak"));
    }

    /// Persist config to disk.
    ///
    /// The file is written to a temporary name and renamed into place, so an
    /// interrupted write cannot leave a half-written configuration behind.
    pub fn save(&self) -> Result<()> {
        let dir = Self::config_dir();
        std::fs::create_dir_all(&dir)?;
        let s = serde_json::to_string_pretty(self)?;
        let path = Self::config_path();
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, s)?;
        std::fs::rename(&temporary, &path)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitise_clamps_values_outside_the_ui_range() {
        let mut cfg = Config {
            pin_size: 0,
            track_rate: 0,
            autopin_delay: 0,
            ..Config::default()
        };
        cfg.sanitise();
        assert_eq!(cfg.pin_size, 12);
        assert_eq!(cfg.track_rate, 5);
        assert_eq!(cfg.autopin_delay, 10);

        let mut cfg = Config {
            pin_size: 400,
            track_rate: 100_000,
            autopin_delay: 5,
            ..Config::default()
        };
        cfg.sanitise();
        assert_eq!(cfg.pin_size, 48);
        assert_eq!(cfg.track_rate, 1000);
        assert_eq!(cfg.autopin_delay, 10);
    }

    #[test]
    fn sanitise_keeps_valid_values() {
        let mut cfg = Config {
            pin_size: 24,
            track_rate: 20,
            autopin_delay: 200,
            ..Config::default()
        };
        cfg.sanitise();
        assert_eq!(cfg.pin_size, 24);
        assert_eq!(cfg.track_rate, 20);
        assert_eq!(cfg.autopin_delay, 200);
    }

    #[test]
    fn a_config_file_from_before_the_pin_size_setting_still_loads() {
        // Adding a field must not quarantine the user's existing settings.
        let mut value = serde_json::to_value(Config::default()).unwrap();
        value.as_object_mut().unwrap().remove("pin_size");
        let cfg: Config = serde_json::from_value(value).unwrap();
        assert_eq!(cfg.pin_size, Config::default().pin_size);
        assert_eq!(cfg.pin_color, Config::default().pin_color);
    }
}
