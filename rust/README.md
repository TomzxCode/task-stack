# task-stack (Rust)

Rust port of the Python task-stack tray app.

## Build and run

```bash
cd rust
cargo run
```

The app starts in the system tray with the stack window hidden until the
hotkey (default `ctrl+shift+t`) or **Open Stack** from the tray menu.

## Modules

- `src/stack.rs`: YAML-backed task store, soft deletes, and session events.
- `src/settings.rs`: settings and legacy JSON migration.
- `src/hotkey.rs`: hotkey spec parser and platform key mapping.
- `src/icon.rs`: dynamic 64x64 tray icon generation.
- `src/window.rs`: egui stack window, keyboard/mouse interaction, help dialog.
- `src/tray.rs`: tray menu on Linux (StatusNotifierItem) and macOS/Windows.
- `src/app.rs`: coordinator queue, global hotkey listener, app bootstrap.
- `src/macos_permissions.rs`: Accessibility and Input Monitoring checks.

## Test

```bash
cargo test
```

Data files are shared with the Python app: `~/.task-stack.yaml`,
`~/.task-stack.history.yaml`, and `~/.task-stack.settings.yaml`.
