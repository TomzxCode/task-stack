# task-stack (Rust)

Rust port of the Python task-stack tray app.

## Build and run

```bash
cd rust
cargo run
```

The app starts in the system tray with the stack window hidden until the
hotkey (default `ctrl+shift+t`) or **Open Stack** from the tray menu.

## Agentic backend

The app can use the focus stack exposed by the Agentic HTTP API instead of the
local YAML files:

```bash
cd rust
TASK_STACK_BACKEND=agentic cargo run
# or:
cargo run -- --backend agentic
```

The stack window, tray menu, and hotkey all operate on the Agentic stack. The
app follows `/api/stack/stream`, so changes made in the web UI or CLI appear
immediately. Supported operations are push (top, next, last), pop, reorder,
promote, edit title/description, and remove.

The backend and URL can also be set in `~/.task-stack.settings.yaml`:

```yaml
backend: agentic
agentic_api_url: http://127.0.0.1:8600
```

Environment variables and command-line flags override the settings file.
Configuration can also come from the Agentic launcher variables:

| Variable | Default | Purpose |
| --- | --- | --- |
| `TASK_STACK_BACKEND` | settings `backend` | Set to `agentic` to use the Agentic API. |
| `AGENTIC_API_URL` | settings `agentic_api_url` | Agentic API base URL. `--api-url` overrides it. |
| `AGENTIC_AUTH_TOKEN` | (empty) | Optional bearer token (`AGENTIC_AUTH_API_TOKEN` is also accepted). |
| `AGENTIC_STACK_HOTKEY` | settings hotkey | Optional hotkey override. |
| `AGENTIC_STACK_DEBUG_HOTKEY` | (unset) | Log hotkey events (same as `TASK_STACK_DEBUG_HOTKEY`). |

## Modules

- `src/stack.rs`: YAML-backed task store, soft deletes, and session events.
- `src/agentic.rs`: reusable Agentic API client and SSE decoder.
- `src/backend.rs`: backend trait, local YAML backend, and Agentic backend.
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

The local backend shares data files with the Python app:
`~/.task-stack.yaml`, `~/.task-stack.history.yaml`, and
`~/.task-stack.settings.yaml`.
