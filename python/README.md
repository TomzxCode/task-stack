# task-stack

A small persistent task-stack tray app. The top of the stack is your current
task; everything below it is queued. A global hotkey opens a compact window
where you can add, reorder, promote, and remove tasks.

State and deletions are kept in YAML files in your home directory, so it's
easy to inspect or back up.

## Features

- Tray icon with the current task as the tooltip and a quick "Mark Done (pop)"
  menu item.
- Compact stack window with keyboard- and mouse-driven editing.
- Configurable global hotkey (default: **Ctrl+Shift+T**) to bring the window
  forward from anywhere.
- Persists window size and position across launches; centers a sensible default
  on first run.
- Soft-deletes: removed/popped tasks are kept in the YAML file with a
  `deleted_at` timestamp, so you have a history.
- Tracks session events per task: each time a task becomes active, an event
  records `started_at` and `ended_at`, from which `started_at`, `last_current`,
  and `duration` are derived.

## Requirements

- Python **3.14+** (set via `.python-version`)
- macOS, Linux, or Windows
- On macOS, Tk-enabled Python is required. The recommended interpreter is
  Homebrew's `python@3.14` plus `python-tk@3.14`:

  ```bash
  brew install python-tk@3.14
  ```

  uv-managed standalone Python builds do not currently ship a working Tcl/Tk
  on macOS. If you must use one, install `tcl-tk` and rely on the included
  fallback in `task_stack/tcl_tk_env.py`.

## Install

The project is managed with [uv](https://docs.astral.sh/uv/).

```bash
uv sync
```

If you bumped Python or just installed `python-tk@3.14`, recreate the venv so
uv picks up the Tk-enabled interpreter:

```bash
rm -rf .venv && uv venv --python /opt/homebrew/bin/python3.14 && uv sync
```

## Run

```bash
uv run task-stack
```

The app starts in the menu bar / system tray and the stack window stays hidden
until you press the hotkey or pick **Open Stack** from the tray menu.

### Linux and KDE Plasma

Linux uses Qt 6 (PySide6 Essentials) by default. Run `uv run task-stack --show`
to start with the window open. Left-click the tray icon to show the stack and
right-click for actions. Closing the window keeps the app in the tray.
Use **Quit** to stop it before starting another instance.

Open **Settings…** in the window or tray, or press **Ctrl+,**. The General
tab controls the shortcut, startup visibility, remembered geometry and task
font. The Tray icon tab lets you add and remove color thresholds. Save applies
changes immediately and writes `~/.task-stack.settings.yaml`. Cancel discards
changes. The `--show` flag overrides the startup visibility preference.

Qt uses Breeze when the style plugin is available. The Plasma fallback reads
colors and fonts from `kdeglobals`. The default window font is at least 11 pt.
Wayland controls window placement and focus. On Plasma, Task Stack uses
KGlobalAccel via `gdbus` for the shortcut. The fallback uses pynput and may
only work in XWayland applications. Reopening the app on the same session
bus brings the existing window forward.
To use the previous Tk interface, run `TASK_STACK_UI=tk uv run task-stack`.

#### Install the application launcher

Run the following from the `python/` directory on Linux. For Distrobox, run
it **inside** the container that should run Task Stack. The container and host
must share the user data directory.

```bash
./init.sh --dry-run
./init.sh
```

The script uses uv to install a copy in `$XDG_DATA_HOME/task-stack/venv`, adds a launcher and icon
under `$XDG_DATA_HOME` (default `~/.local/share`), and refreshes the KDE
application cache if available. Search for **Task Stack** in the application
menu. The launcher opens the window with `--show`. It does not enable autostart.

Rerun the script after updating the source, then quit and reopen the app.
The installed copy runs independently of the checkout. Keep the Distrobox
available if you installed from a container. To install from another checkout, use
`./init.sh --project-dir "$HOME/code/task-stack/python"`.
Use `./init.sh --help` for all options.

Run the isolated Qt tests with `uv run python -m unittest discover -s tests`.

### macOS permissions

The global hotkey listener uses `pynput`, which needs both **Accessibility**
and **Input Monitoring** access. The app prompts for these on first launch and
opens the relevant System Settings pane if you previously denied. Permissions
are tied to the **interpreter binary** (e.g. `/opt/homebrew/opt/python@3.14/bin/python3.14`),
not to "task-stack", so you'll see that entry in the list.

After granting access, quit and relaunch.

## Keyboard shortcuts

In the stack window:

| Action | Shortcut |
| --- | --- |
| Open the window from anywhere | **Ctrl+Shift+T** (configurable) |
| Add task to top (becomes current) | **Enter** in the input field |
| Add task as next (after current) | **Shift+Enter** in the input |
| Edit selected task text | **Enter** with a row selected (then Enter to save, Esc to cancel) |
| Select a row by index | **0**–**9** |
| Move selection up / down | **Up** / **Down** |
| Reorder selected row | **Left** / **Right** |
| Promote selected row to top | **/** |
| Remove selected row | **Backspace** / **Delete** |
| Hide the window | **Esc** |

## Tray menu

- **\<current task\>** — non-clickable label showing the active task.
- **Open Stack (\<hotkey\>)** — show the stack window.
- **Mark Done (pop)** — pop the current task off the top.
- **Quit** — exit.

## Files

The app stores everything in your home directory:

| File | Purpose |
| --- | --- |
| `~/.task-stack.yaml` | Active tasks and soft-deleted history (YAML list of tasks). |
| `~/.task-stack.history.yaml` | Soft-deleted tasks (moved here from the main file on migration). |
| `~/.task-stack.settings.yaml` | Window geometry and hotkey configuration (YAML). |

### Customize the hotkey

Edit `~/.task-stack.settings.yaml` and set the `hotkey` field, then restart
the app. Examples:

```yaml
hotkey: ctrl+shift+t
# hotkey: alt+space
# hotkey: cmd+shift+space
# hotkey: ctrl+f1
# hotkey: alt+/
```

Tokens are joined with `+` and are case-insensitive:

- **Modifiers**: `ctrl`/`control`, `shift`, `alt`/`option`/`opt`,
  `cmd`/`command`/`super`/`win`/`meta`.
- **Key** (exactly one): a single ASCII letter/digit/punctuation
  (`t`, `1`, `/`, …), `f1`–`f24`, or one of `space`, `tab`,
  `enter`/`return`, `esc`/`escape`, `up`, `down`, `left`, `right`,
  `home`, `end`, `page_up`, `page_down`, `delete`, `backspace`,
  `insert` (where the platform supports it).

The current hotkey is shown next to **Open Stack** in the tray menu.

### Task data format

Each task in `~/.task-stack.yaml` is a YAML mapping. Example:

```yaml
- text: Write README
  created_at: '2026-05-01T15:00:00+00:00'
  events:
    - started_at: '2026-05-01T15:00:00+00:00'
      ended_at: '2026-05-01T15:30:00+00:00'
- text: Old task
  created_at: '2026-04-30T10:00:00+00:00'
  deleted_at: '2026-04-30T12:00:00+00:00'
  events:
    - started_at: '2026-04-30T10:00:00+00:00'
      ended_at: '2026-04-30T11:15:00+00:00'
```

Active tasks come first (in stack order); soft-deleted tasks are appended at
the end, each with a `deleted_at` timestamp.

## Debugging

- **Hotkey not firing**: run with `TASK_STACK_DEBUG_HOTKEY=1` to log every
  key event and show when the hotkey matches:

  ```bash
  TASK_STACK_DEBUG_HOTKEY=1 uv run task-stack
  ```

  On macOS, task-stack also prints any of these warnings at startup:

  - **No `key press:` lines at all** → Accessibility is not granted for the
    Python binary. Add it in System Settings → Privacy & Security →
    **Accessibility**.
  - **Only modifier keys (`Ctrl`/`Shift`/`Alt`/`Cmd`) appear, never letters** →
    Input Monitoring is not granted. Add the binary in System Settings →
    Privacy & Security → **Input Monitoring**. Same symptom appears if the
    Homebrew `python@3.14` formula was upgraded since you last granted access:
    macOS keys grants by the resolved Cellar path, so re-add the new binary.
  - **Permissions look fine but nothing fires** → check whether macOS Secure
    Input is on. Any process can enable it (typically a hidden system auth
    dialog from `UserNotificationCenter`); while it is on, all event taps stop
    receiving keystrokes. Find it with:

    ```bash
    ioreg -l -w 0 | grep kCGSSessionSecureInputPID
    ```

    A non-zero PID means something is holding it. Resolve the dialog (it may
    be on another Space) or, as a last resort, `kill <pid>`.

- **Tk errors on macOS**: if you see `Can't find a usable init.tcl`, your
  Python lacks a Tk runtime. Install `python-tk@3.14` (or use Homebrew's
  Python) as described above.

## Development

```bash
uv sync
uv run ruff check .
uv run task-stack
```

The codebase is small:

- `src/task_stack/__main__.py` — wires everything together.
- `src/task_stack/app.py` — Tk tray and coordinator.
- `src/task_stack/hotkey_listener.py` — shared listener.
- `src/task_stack/qt/` — Linux application, tray, theme and stack window.
- `src/task_stack/window.py` — Tk window UI.
- `src/task_stack/stack.py` — YAML-backed task store with soft deletes.
- `src/task_stack/settings.py` — window geometry + hotkey config.
- `src/task_stack/hotkey.py` — hotkey-spec parser and matcher.
- `src/task_stack/macos_permissions.py` — Accessibility / Input Monitoring
  prompts on macOS.
- `src/task_stack/tcl_tk_env.py` — best-effort Tcl/Tk discovery on macOS for
  Python builds with broken default paths.
- `src/task_stack/icon.py` — generates the tray icon image.
