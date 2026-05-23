# RustCopy

RustCopy is a Rust desktop utility for clipboard history, global hotkeys, tray background running, and an immersive child mode that blocks keyboard and mouse input until the configured unlock hotkey is pressed.

The project is built with `eframe/egui`, `arboard`, `rdev`, `tray-icon`, `serde_json`, and `crossbeam-channel`.

## Features

- Clipboard history: records text clipboard changes, displays entries in the UI, and lets you click an entry to put it back into the system clipboard.
- Persistent history: stores clipboard entries in `history.json`, so restart does not clear the list.
- Storage limit: configurable history size, with automatic cleanup of old entries when the limit is exceeded.
- Faster copy capture: normal polling plus a short high-frequency probe after `Ctrl+C` / `Ctrl+X`, reducing missed entries during fast copy operations.
- Child mode: blocks keyboard and mouse input through `rdev::grab`, and only exits through the configured unlock hotkey.
- Tray mode: supports hiding to the system tray, showing the main window from the tray menu, and quitting fully.
- Startup options: supports starting minimized to tray and Windows auto-start on login.
- Settings persistence: saves shortcuts, storage size, close behavior, startup behavior, and auto-start state to `config.json`.

## Screens

The app has three tabs:

- `词条`: clipboard history list, click to reuse, delete individual entries.
- `模式`: child mode switch and status.
- `设置`: storage size, hotkeys, close behavior, start minimized, and auto-start options.

## Architecture

RustCopy keeps the UI responsive by separating long-running work into background threads:

- UI thread: `eframe/egui` renders tabs, settings, history entries, tray actions, and window lifecycle commands.
- Clipboard thread: polls the system clipboard with `arboard`, receives probe commands from the hook thread, and sends changes to the UI through `crossbeam-channel`.
- Hook thread: uses `rdev::grab` for global keyboard and mouse events. In normal mode it handles hotkeys; in child mode it swallows input and only reacts to the unlock shortcut.

Window visibility is controlled through egui viewport commands:

- Hide to tray: `ViewportCommand::Visible(false)`.
- Restore window: `Visible(true)`, `Minimized(false)`, and `Focus`.
- Close interception: when close behavior is set to tray mode, the app sends `ViewportCommand::CancelClose` and hides the window instead of exiting.

## Local Data

Default Windows paths:

- Config: `%APPDATA%\RustCopy\config.json`
- Clipboard history: `%APPDATA%\RustCopy\history.json`

macOS:

- Config: `~/Library/Application Support/RustCopy/config.json`
- Clipboard history: `~/Library/Application Support/RustCopy/history.json`

Linux:

- Config: `$XDG_CONFIG_HOME/rustcopy/config.json` or `~/.config/rustcopy/config.json`
- Clipboard history: same directory as the config file, named `history.json`

## Build

```powershell
cargo check
cargo test
cargo build --release
```

The Windows release executable is generated at:

```text
target\release\rustcopy.exe
```

Release builds use `windows_subsystem = "windows"`, so the app starts without a console window.

## Permissions

### Windows

Normal user permission is enough for clipboard history, tray mode, settings, and current-user auto-start. The auto-start option writes to:

```text
HKCU\Software\Microsoft\Windows\CurrentVersion\Run\RustCopy
```

If you need child mode to block input inside administrator-level windows, run RustCopy as administrator too. Windows integrity levels prevent a lower-privilege process from intercepting higher-privilege windows.

### macOS

Global input monitoring and interception require system permission:

- System Settings -> Privacy & Security -> Accessibility
- System Settings -> Privacy & Security -> Input Monitoring

After changing permissions, restart the app.

## Dependencies

```toml
arboard = "=3.6.1"
crossbeam-channel = "=0.5.15"
eframe = { version = "=0.34.2", features = ["default_fonts", "wgpu"] }
egui = "=0.34.2"
rdev = { version = "=0.5.3", features = ["unstable_grab"] }
serde = { version = "=1.0.228", features = ["derive"] }
serde_json = "=1.0.150"
tray-icon = "=0.24.0"
windows = { version = "=0.62.2", features = ["Win32_Foundation", "Win32_System_Registry", "Win32_UI_Input_KeyboardAndMouse"] }
```

`rdev::grab` requires the `unstable_grab` feature.
