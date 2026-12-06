# DeskPins

**Pin any window on top — a native Win32 rebuild in Rust for Windows 11.**

DeskPins keeps the windows you care about above everything else. Click the tray
icon, then click a window: a small pin appears in its title bar and the window
stays on top until you click that pin. A single executable, no installer, no
runtime, no GUI framework.

This is a from-scratch Rust rebuild of the classic
[DeskPins 1.32](https://efotinis.neocities.org/deskpins/index.html) by Elias
Fotinis. It keeps the original's spirit — tiny, instant, and out of the way —
while the UI is plain Win32 rather than a portable GUI toolkit.

English | [简体中文](README.zh-CN.md)

![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4)
![License](https://img.shields.io/github/license/maboloshi/deskpins-rs)
![Release](https://img.shields.io/github/v/release/maboloshi/deskpins-rs)

## Features

- **Pin by click.** One left click on the tray icon enters pin mode; the cursor
  becomes a pin, and clicking any window pins it. Right-click or `Esc` cancels.
- **A pin you can see.** The marker is drawn from a 64 px artwork, recoloured by
  hue to the configured colour, sized from the setting and the target window's
  DPI, and placed against the real title bar rather than guessed from the client
  rectangle. It follows the window when it moves or resizes, and clicking the
  pin unpins the window.
- **Tray-first.** DeskPins has no main window and no taskbar button. The tray
  menu lists every pinned window, enters pin mode, removes all pins, and opens
  the options and About dialogs.
- **Global hotkeys.** `Ctrl+F11` enters pin mode and `Ctrl+F12` pins or unpins
  the active window. Both are configurable; at least one of Ctrl, Alt or Shift
  is required.
- **Auto-Pin.** Pin new windows automatically when their title or class matches
  a rule. Patterns accept `*` and `?` wildcards, rules are ordered and can be
  enabled individually, and each rule has a delay so a window can finish
  appearing before the pin is attached.
- **Native options dialog.** Four tabbed pages — Pins, Auto-Pin, Hotkeys and
  Language — as a real `#32770` dialog with keyboard navigation, mnemonics and
  dark-mode painting.
- **Light and dark.** Dialogs, owner-drawn controls and the tray menu all follow
  the system theme, and switch live when Windows changes it.
- **Per-monitor DPI.** The manifest asks for PerMonitorV2; fonts and layouts are
  recreated at the new DPI when a window moves between displays.
- **Well-behaved.** A single instance per session, run-on-startup through
  `HKCU\...\Run`, a configuration file that is written atomically and survives
  corruption, and no elevation.

## Requirements

- Windows 10 or Windows 11, x64.
- No runtime prerequisites: the executable links the C runtime statically.

## Install

### Scoop

```powershell
scoop bucket add scoop-private https://github.com/maboloshi/scoop-private
scoop install scoop-private/deskpins
```

### Portable

Download `DeskPins-v2.0.0-win-x64.zip` from the
[releases page](https://github.com/maboloshi/deskpins-rs/releases), extract it
anywhere, and run `DeskPins.exe`. Nothing is written outside
`%APPDATA%\DeskPins\` and the startup registry value (only if you enable it).

## Usage

1. Start `DeskPins.exe`. It appears in the notification area; Windows 11 may
   keep the new icon in the overflow area until you pin it to the taskbar.
2. **Pin a window:** left-click the tray icon (or press `Ctrl+F11`), then click
   the window. The cursor is a pin while pin mode is active. A right-click or
   `Esc` leaves pin mode without pinning anything.
3. **Unpin:** click the pin in the window's title bar, use `Ctrl+F12` on the
   active window, or use *Pinned windows* in the tray menu. *Remove all pins*
   clears everything at once.
4. **Options:** right-click the tray icon and choose *Options…*.

The tray menu also opens the pinned-window list and the About dialog.

## Options

| Page | What it controls |
| --- | --- |
| **Pins** | Pin colour (system colour picker), pin size (small 16 DIP, medium 24 DIP, large 32 DIP), tracking rate in milliseconds, whether a tray double-click is required to enter pin mode, and run-on-startup. Applying the dialog recolours and resizes the pins already on screen. |
| **Auto-Pin** | Enable Auto-Pin, the delay before a matching window is pinned, and the ordered rule list: *New…*, *Edit*, *Delete*, *Up*, *Down*. Double-click a rule to edit it; click the check mark on the left to enable or disable it. |
| **Hotkeys** | Enable hotkeys and record the two combinations. Click a box and press the shortcut; a recorder shows the keys by name (`Ctrl`, `F11`, …). |
| **Language** | Follow Windows, English, or 简体中文. The choice applies when you press OK. |

The language default follows the Windows display language; only English and
Simplified Chinese strings ship in the executable.

### Auto-Pin rules

A rule has a description, a window-title pattern, a window-class pattern and an
enabled flag. A pattern uses `*` (any sequence) and `?` (any single character);
an empty pattern means "no constraint on that field", and a rule with both
patterns empty never matches — it is shown as `(no pattern)` in the list.
Rules are evaluated in list order.

In the rule editor, *Pick…* captures a window by dragging the held mouse over
it: its title or class is copied into the field and the window is outlined
without being activated.

## Configuration

Settings live in `%APPDATA%\DeskPins\config.json` and are created with defaults
on first start. The options dialog is the supported way to edit them; the file
is JSON for users who want to script or copy a configuration.

- The file is written atomically (write, then replace), so a crash cannot leave
  a half-written config behind.
- An unreadable file is moved aside to `config.json.bak` and defaults are used,
  so a damaged file never makes the program unstartable.
- Numeric values are clamped on load: the pin size to 12–48 DIP, the tracking
  rate to 5–1000 ms, and the Auto-Pin delay to at least 10 ms.
- Hotkeys use virtual-key codes, for example `{"vk":122,"modifiers":2}` for
  `Ctrl+F11`. A hotkey with the Windows key can be written here even though the
  hotkey control cannot record it.

## Building

Prerequisites:

- Rust stable (edition 2024, so 1.85 or newer) with the MSVC toolchain and a
  Windows SDK.
- LLVM's `clang-cl` in `PATH`. The repository's `.cargo/config.toml` selects it
  as the C compiler and `rust-lld.exe` as the linker; Rust 1.84+ ships the
  latter.

```powershell
cargo build --release   # target\release\DeskPins.exe
cargo test              # unit tests for config, rules, pin geometry and dialogs
```

The release profile uses `opt-level = "z"`, LTO, one codegen unit, symbol
stripping and `panic = "abort"`, and links the C runtime statically. The result
is a portable executable with no DLL dependencies beyond Windows itself.

`DESKPINS_DEV_OPTIONS=1` and `DESKPINS_DEV_ABOUT=1` open the corresponding
dialog right after startup; they exist for UI screenshots and are not needed in
normal use.

## Design notes

The UI runs on the main thread as plain Win32, while the pin engine owns a
separate message-loop thread. [docs/native-ui.md](docs/native-ui.md) describes
the architecture, the pin placement rules, the dark-mode painting, and the
measurements behind the performance decisions. [CHANGELOG.md](CHANGELOG.md)
lists what changed in each release.

## Differences from the original DeskPins

- This is a 64-bit Rust reimplementation, MIT licensed; the original was a
  32-bit freeware utility by Elias Fotinis.
- The hotkey control cannot represent the Windows-key modifier. A Win-modified
  hotkey still works when written into `config.json`, but editing it in Options
  drops the modifier.
- Classic system UI that Windows itself does not theme (message boxes and the
  colour picker) stays light in dark mode; the program leaves those dialogs
  native on purpose.
- Language strings are JSON files compiled into the executable instead of
  external language DLLs, and only English and Simplified Chinese are included.

## Known limitations

- There is no main window or taskbar button by design: DeskPins lives in the
  notification area.
- Auto-Pin watches windows as they are created. A window that already existed
  before the rule (or before DeskPins started) is not pinned retroactively.
- Pinning the desktop or the taskbar is refused, because those windows are owned
  by the shell and cannot be raised meaningfully.

## Credits and licence

Original DeskPins © 2002–2015 Elias Fotinis —
<https://efotinis.neocities.org/deskpins/index.html>.

This rebuild is released under the MIT licence; see [LICENSE](LICENSE).
