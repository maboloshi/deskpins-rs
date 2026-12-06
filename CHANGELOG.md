# Changelog

All notable changes to this project are documented in this file. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.0.0] — 2026-12-06

The first public release: the native Win32 UI replaces the earlier prototype,
and the program becomes a standalone utility with no GUI dependencies.

### Added

- Native Win32 user interface on the main thread: a notification-area icon, a
  tray menu listing the pinned windows, and an About dialog.
- Options dialog with four tabbed pages: Pins, Auto-Pin, Hotkeys and Language.
- Auto-Pin page and rule editor: an ordered rule list with enable marks,
  New/Edit/Delete/Move up/Move down, `*` and `?` wildcards, and drag-to-pick
  capture of a window title or class.
- Pin marker drawn from 64 px artwork, recoloured by hue to the configured
  colour, sized from the setting and the target's DPI, and placed against the
  measured title bar.
- Follow-the-window tracking with a configurable rate; a pin only repositions
  itself when the caption position actually changed.
- Global hotkeys to enter pin mode and to toggle the active window, with
  conflict detection and reversion.
- Light and dark themes for dialogs, owner-drawn controls and the tray menu,
  live-switched with the system setting.
- Per-monitor-v2 DPI support, including dialog relayout.
- Run on startup through `HKCU\...\Run`, with failure reporting and rollback.
- Configuration stored in `%APPDATA%\DeskPins\config.json`: atomic writes,
  damage quarantine to `config.json.bak`, value clamping, and forward-compatible
  defaults.
- English and Simplified Chinese interface strings, following the Windows
  display language by default.

### Changed

- The pin engine keeps the IME out of its thread, so a new pin appears in tens
  of milliseconds instead of waiting for the text-input stack, and the process
  stays smaller.
- Pin mode shows a non-activating overlay, cancels on `Esc` or lost capture, and
  gives up if the arming click never arrives.
- Removing a pin clears the target's topmost style asynchronously, so teardown
  no longer waits for the target thread.
- Pinning a window by hand brings it to the foreground, like the original.
- Release profile: `opt-level = "z"`, LTO, one codegen unit, stripped symbols,
  `panic = "abort"` and a static CRT; the build links with `rust-lld`.

### Fixed

- The tray icon acts once per gesture despite the duplicate callbacks of
  `NOTIFYICON_VERSION_4`.
- Shell broadcasts are received again by using a hidden top-level window
  instead of a message-only one.
- Hotkey registration failures no longer leave the configuration out of sync.
- A failed single-instance lock is reported instead of starting a second copy.
- Auto-Pin no longer pins the pins it creates, and an all-empty rule no longer
  matches everything.
- `Remove all pins` cannot loop forever on a window that refuses to close.
- Timer failures are reported instead of running with a dead timer.
- Owner-drawn text uses the control's font, and the colour picked in the dialog
  keeps the configuration's byte order.

[2.0.0]: https://github.com/maboloshi/deskpins-rs/releases/tag/v2.0.0
