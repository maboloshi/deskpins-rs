# Native Win32 UI

DeskPins now uses a plain Win32 user interface on the main thread and keeps
the pin engine on its own worker thread.  No GUI framework is involved.

## Architecture

- **Main thread** (`src/app.rs`)
  - A hidden top-level window (`DeskPinsMainWnd`) owns the
    notification-area icon and hosts the 80 ms `WM_TIMER` that drains
    engine events.  It is a normal (invisible) top-level window rather than
    a message-only one, because message-only windows do not receive
    broadcast messages.
  - The notification icon uses `NOTIFYICON_VERSION_4`; the callback decodes
    the v4 event in `LOWORD(lParam)` and the anchor coordinates from
    `wParam`.  The context menu is built from the current pin list, has a
    "Pinned windows" submenu and a default item, and is dismissed correctly
    by restoring the foreground window around `TrackPopupMenu`.
  - The tray gesture that enters pin mode is configurable.  A single click
    enters it immediately; with "double-click the tray icon" enabled, the
    double-click is reported on the second button *down*, so the app defers
    the request until the button is released — starting pin mode while the
    button is still down loses the overlay's arming click.
  - `TaskbarCreated` re-adds the icon after Explorer restarts, and
    `WM_ENDSESSION` saves the configuration on log-off.
  - A named mutex (`EFDeskPinsRunning`) enforces a single instance.
- **Engine thread** (`src/engine.rs`, reused from the verified Slint work)
  owns hotkeys, pin windows, the click overlay and the Auto-Pin hook.  The UI
  sends `Command` values and polls `Event` values through channels.

  Entering pin mode shows a 1×1 topmost overlay that captures the mouse
  without taking the foreground (`WS_EX_NOACTIVATE` and
  `SW_SHOWNOACTIVATE`): activating it would make Windows load the whole
  text-input stack, including every installed IME, into the process.  A right
  click cancels it, and so do `Esc` (polled from a timer, because the overlay
  never takes focus) and losing the mouse capture — without those the overlay
  would survive with no way to click it again.  The overlay also gives up if
  the arming click never arrives within 1.5 s, so one lost click cannot block
  every later attempt.

  The engine thread disables the IME for itself before it creates any window
  (`ImmDisableIME`).  Without that, Windows attaches a 64-bit input context to
  the first click on each new pin window and holds the button message back
  until `WM_IME_SETCONTEXT` and `WM_SETFOCUS` complete: measured at ~630 ms
  from the mouse hook to the pin's window procedure, against ~30 ms for the
  original 32-bit DeskPins.  Disabling it also keeps the text-input stack
  (about 40 MB) out of the process.  The call only affects this thread, so the
  dialogs on the main thread keep their normal input behaviour; if it fails,
  the pin simply falls back to the old timing.

  Each pin repositions itself on a `WM_TIMER` at the configured tracking rate,
  but only when the caption position actually changed; a pin that sits still
  costs a few window queries per tick instead of a `SetWindowPos` round trip.
  A new pin is created at its final size and caption position with its window
  region already set, so its first paint is shaped and placed; the pin shape
  for a given scale is built once and copied per pin.

  The pin's edge length is the configured DIP value (small 16, medium 24,
  large 32) scaled by the target window's DPI.  It is placed against the
  window's real title bar — `WM_GETTITLEBARINFOEX` under a 50 ms
  `SMTO_ABORTIFHUNG` timeout, because a hung target must not stall the tracker
  — cached per window size and DPI so moving a window costs nothing.  A
  window with no measurable bar (borderless, desktop) falls back to the system
  caption height anchored at the visible top.  The bar is measured instead of
  derived from the client rectangle because a menu bar would otherwise be
  folded into the "title bar" and the pin would hang over the menu.

  Vertically the pin is centred on the bar but never above it: a pin taller
  than the bar overhangs into the client area rather than floating over
  whatever sits above the window.  Horizontally it sits left of the caption
  buttons with a gap of a quarter of the bar height, clipped to the visible
  window; on a narrow window it slides over the title text, and when even that
  does not fit it shrinks instead of covering the buttons.  The visible frame
  comes from `DWMWA_EXTENDED_FRAME_BOUNDS`: `GetWindowRect` includes the
  resize border that DWM draws outside the visible edge.

  Pinning a window by clicking it also brings that window to the foreground,
  as the original DeskPins does.  The raise is `SetForegroundWindow` on a
  throwaway thread: the call is a request Windows completes out of band, so
  the calling thread can sit in it, and the pin's first `WM_PAINT` would be
  queued behind it.  It is issued once the pin exists (and is owned by the
  target) and before the `HWND_TOPMOST` raise — activating the window first
  also makes that first raise cheap (measured at ~190 ms on a non-activated
  window against ~45 ms on the same window once active, on a 150 % display).
  A pin created by Auto-Pin never takes the foreground: that window appeared
  on its own.

  Removing a pin clears the target's `WS_EX_TOPMOST` with
  `SWP_ASYNCWINDOWPOS`, so the request is posted to the target's thread
  instead of sent from the engine thread.  A synchronous `SetWindowPos` on a
  window owned by another thread waits for that thread to handle
  `WM_WINDOWPOSCHANGING`: 3–6 ms against a thread that pumps its queue,
  ~190 ms against one that pumps every 20 ms, and as long as it takes against
  one that never pumps.  The pin's own teardown was queued behind that wait;
  now the pin disappears immediately and the target leaves the topmost band
  as soon as its thread gets to the request.

- **Auto-Pin** (`src/autopin.rs`) watches `EVENT_OBJECT_CREATE` on the whole
  desktop and pins windows that match a rule after a short delay.  The hook
  deliberately ignores the windows this process creates (pins, the pin-mode
  overlay, dialogs) and only queues top-level windows, so a broad rule cannot
  feed on its own pins.  A window is queued once even if it reports creation
  several times, the queue is capped at 256 entries, and a window that is
  destroyed during the delay is dropped.  An empty pattern only means "no
  constraint on that field"; a rule whose title and class patterns are both
  empty never matches.  The Auto-Pin path goes through the same checks as a
  manual click — already pinned, desktop, taskbar — but skips silently instead
  of showing a message box.  The rule editor still has no UI; rules live in
  `config.json` (see Known limitations).

## Dialogs

`src/dialog.rs` contains a small toolkit that builds a `DLGTEMPLATE` in
memory and populates it with native controls at runtime.  The dialogs are
real Win32 dialog windows (`#32770`), and the modal loop calls
`IsDialogMessage`, so Tab/Shift+Tab, Enter, Esc and mnemonic keys work.
Interactive controls carry `&` accelerators.  Chinese strings use the
customary `(&X)` suffix (for example `确定(&O)`), so the mnemonics stay
reachable from a Latin keyboard.

The chrome the dialogs would otherwise repeat — creating the UI fonts for
the dialog DPI, handing them to every control, applying the window and
control themes, recreating the brushes on a live theme switch, and answering
`WM_ERASEBKGND`/`WM_CTLCOLORDLG`/`WM_CLOSE` — lives in `dialog::DialogHost`.
A new dialog keeps its own controls and messages and shares the rest: the
toolkit creates the children at scaled coordinates (`dialog::Children`), runs
the create / center / modal-loop / close sequence (`dialog::run_modal_dialog`),
answers `WM_CTLCOLORSTATIC` and `WM_CTLCOLORBTN`, and draws the owner-drawn
text and outlines through the same helpers.

`Options` (`src/options/`) is a tabbed dialog with four pages.  The module is
split by concern: `mod.rs` holds the dialog state and messages, `paint.rs` the
painters and window subclasses for the controls the dialog draws itself, and
`rules.rs` the Auto-Pin list model and its reordering.

- **Pins**: pin colour (with the system colour picker), pin size (small /
  medium / large), tracking rate, tray double-click behaviour and
  "Run on startup".  Applying options updates the pins already on screen:
  the engine sends the new colour and size to every pin window instead of
  waiting for the next pin.
- **Auto-Pin**: turns Auto-Pin on or off, sets the delay before a matching
  window is pinned, and lists the rules in a view list.  Each row shows a
  check mark for enabled rules and falls back to a `title ~ … / class ~ …`
  summary when the rule has no description; clicking the mark (or pressing
  Space on the focused row) toggles it, double-clicking opens the editor.
  New / Edit / Delete and Move up / Move down maintain the list, whose order
  is the order the rules are stored in.  The editor dialog (`src/rule_edit.rs`)
  has description, title and class fields; its two Pick buttons capture a
  window by dragging the held mouse over it, filling the field and outlining
  the window with an XOR frame without activating it.
- **Hotkeys**: `msctls_hotkey32` controls, read and written with
  `HKM_GETHOTKEY` / `HKM_SETHOTKEY` (no text parsing).  `HKM_SETRULES`
  lists "no modifier" as invalid with `Ctrl` as the substitute, so pressing a
  bare key records `Ctrl` + that key instead of a combination that could only
  be rejected when OK is pressed.  The controls are painted by the dialog
  rather than by comctl32, and the labels cover the navigation and editing
  keys, the numpad and OEM punctuation (`PgUp`, `Home`, `Insert`, `Num 5`, …).
- **Language**: Follow Windows / English / 简体中文.

`About` (`src/about.rs`) is also a real dialog with the application icon,
version, pin count and a `SysLink` pointing at the original project.

The rule editor validates that at least one pattern is set; an all-empty rule
would never match, and the list reports such a rule (for example one edited by
hand in `config.json`) as `(no pattern)`.

## Dark mode

- `DWMWA_USE_IMMERSIVE_DARK_MODE` on the dialog and `WM_SETTINGCHANGE`
  (`ImmersiveColorSet`) to refresh live.
- `SetWindowTheme(..., "DarkMode_Explorer")` for the dialog and child
  controls.
- `WM_CTLCOLORDLG`, `WM_CTLCOLORSTATIC`, `WM_CTLCOLORBTN`,
  `WM_CTLCOLOREDIT` and `WM_CTLCOLORLISTBOX` hand out brushes; the dialog
  also paints its own background in `WM_ERASEBKGND`.
- Push buttons, the tab strip, the hotkey controls and the language combo
  are native controls drawn by their parent (`WM_DRAWITEM` / a window
  subclass) so they do not fall back to light system colours.
- The palette also carries `border`, `hover`, `pressed`, `accent` and
  `disabled` colours.  Push buttons are rounded, follow the mouse through
  `TrackMouseEvent(TME_LEAVE)`, and find the default button with
  `DM_GETDEFID` rather than the button style (an owner-drawn button's style
  already contains the `BS_DEFPUSHBUTTON` bit).
- Group boxes and the two `msctls_updown32` spinners are subclassed and
  painted with the palette border, and the numeric `EDIT` fields drop
  `WS_BORDER` in favour of the same 1 px outline, which turns accent-coloured
  while focused.
- A single-line `EDIT` always draws its text at the top of the client area,
  so the numeric fields looked top-heavy in their 24-DLU frames.  Their
  subclass shrinks the client to one line in `WM_NCCALCSIZE` (the text, caret
  and selection are then centred by the system) and paints the remaining
  frame strips plus the outline itself with a window DC; the outline follows
  the frame, not the smaller client.
- The same fields get `EM_SETMARGINS` padding (`EC_LEFTMARGIN` 7 px at 96 DPI,
  `EC_RIGHTMARGIN` 4 px) so the value starts at the same distance from the
  frame as the combo box text instead of touching the left border.
- The tab header is painted by a tab subclass.  The classic control draws the
  item frames itself, outside `WM_DRAWITEM`, and in dark mode those frames are
  white regardless of the control theme, so the subclass fills the header and
  draws each item (selected tab, accent underline and focus rectangle) from
  `TCM_GETITEMRECT`/`TCM_GETCURSEL` instead.
- The hotkey controls give themselves a `WS_EX_CLIENTEDGE` frame in the light
  system colour; the subclass removes that extended style and draws the same
  1 px palette border as the text fields.
- Combo boxes use their own font (`Microsoft YaHei UI`, falling back to
  `Segoe UI` when the family is missing).  The dialog's `Segoe UI` has no CJK
  glyphs; the static controls reach a Chinese face through GDI font linking,
  but the drop-down list paints through its own DC and fell back to the
  legacy bitmap font, so the items showed up as `SimSun`.  The combo subclass
  forwards `WM_SETFONT` to the list box (`GetComboBoxInfo`) and re-measures
  the rows with `CB_SETITEMHEIGHT`, and the painter selects the control font
  before drawing the closed field.
- The combo and spinner chevrons are glyphs from `Segoe MDL2 Assets`
  (`ChevronDown`/`ChevronUp`) instead of a 1 px polyline: GDI lines are
  aliased, so a thin V looked like a staircase at every scale.  The polyline
  remains the fallback when the icon face is unavailable.
- The page panel is sized from the tab control's measured width.  Shrinking
  the tab to "items + 8 px" left a sliver at its right edge that the classic
  tab body painted with the light `COLOR_3DFACE`, which showed up as a
  full-height pale strip in dark mode.
- The Auto-Pin rule list sets its own `LVM_SETBKCOLOR`/`LVM_SETTEXTCOLOR`,
  because a list view paints itself instead of using the dialog's
  `WM_CTLCOLOR*` brushes.  Its enabled-state column is a `✓`/`□` text marker
  rather than `LVS_EX_CHECKBOXES`: the visual-style check box is drawn in the
  light system theme, ignores a custom state image list, and stayed a white
  square in dark mode.  Clicking the marker toggles the rule.
- The tray popup menu is drawn by the shell, so it needs the process-wide
  opt-in instead: `SetPreferredAppMode` (`ForceDark` / `Default`),
  `AllowDarkModeForWindow` and `FlushMenuThemes`, all undocumented uxtheme
  exports resolved by name with the ordinal as a fallback.  `FlushMenuThemes`
  is what makes the switch take effect without restarting; it is re-applied on
  `ImmersiveColorSet`.  Where those exports are missing the menu stays light
  instead of failing.

## DPI

The manifest requests PerMonitorV2.  Dialog layout uses 96-DPI base
coordinates scaled with the window DPI; fonts are created at that DPI.
`WM_DPICHANGED` applies the suggested rectangle and re-runs layout.  This
was checked on a 150 % display.

## Known limitations

- Classic system UI that Windows itself does not theme stays light in dark
  mode: message boxes and `ChooseColor`.  They are deliberately left native.
- The hotkey control cannot represent the Windows-key modifier.  A
  Win-modified hotkey configured directly in `config.json` still works, but
  editing that hotkey in Options drops the Win modifier.
- There is no main window or taskbar button by design: DeskPins lives in
  the notification area.

## Developer hooks

For UI screenshots only, the binary understands `DESKPINS_DEV_OPTIONS=1`
and `DESKPINS_DEV_ABOUT=1`, which open the corresponding dialog directly
after startup.  They do not affect normal operation.

## Build

```powershell
cargo build --release
```

The application has no third-party GUI dependencies.  The release profile
uses `opt-level = "z"`, LTO, a single codegen unit, symbol stripping and
`panic = "abort"`.  Aborting instead of unwinding drops the unwind tables
and the panic/backtrace machinery, which is worth about a quarter of the
executable; there is no `catch_unwind` anywhere, so nothing depends on
unwinding.  A panic in any thread therefore ends the process.
