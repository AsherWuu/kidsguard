# Release Notes

## v0.1.0

Initial public release of RustCopy.

### Release Assets

- Version: `v0.1.0`
- Windows x64: `kidsguard-v0.1.0-windows-x64.zip`
- SHA256: `8E3755FE4F2297D76B47ACB1865FF8E663AD590307886099B14AC5E9EE17714C`

### Highlights

- Clipboard history with click-to-reuse entries.
- Persistent `history.json`, so clipboard history survives app restarts.
- Configurable storage limit with automatic old-entry cleanup.
- Faster clipboard capture after `Ctrl+C` and `Ctrl+X` through short high-frequency probing.
- Immersive child mode that intercepts keyboard and mouse input.
- Hotkey-based child mode exit, with a Windows physical-key watchdog for safer recovery.
- System tray integration with show and quit actions.
- Close-button behavior setting: hide to tray or exit directly.
- Startup settings: start minimized to tray and Windows auto-start on login.
- Local `config.json` settings persistence.

### Windows Download Note

Build the release executable with:

```powershell
cargo build --release
```

The generated executable is:

```text
target\release\rustcopy.exe
```

For GitHub Releases, attach `kidsguard-v0.1.0-windows-x64.zip`, which contains the executable and release documents.

### Permissions

- Windows normal user permission is enough for clipboard history, tray mode, settings, and current-user auto-start.
- Run as administrator only if child mode needs to intercept input for administrator-level windows.
- macOS requires Accessibility and Input Monitoring permissions for global input hooks.

### Known Limitations

- Clipboard listening is polling-based. The app now probes faster after copy/cut shortcuts, but extremely rapid clipboard replacement by other applications can still skip intermediate states.
- Child mode relies on OS-level hook permissions and can be limited by platform security policies.
