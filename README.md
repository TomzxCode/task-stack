# Task Stack for KDE Plasma

Task Stack keeps one task active at a time. When an interruption comes in,
put it on top of the stack. Mark it done and the previous task becomes active
again, with its time tracking resumed.

This fork builds on [Tom Rochette’s Task Stack](https://github.com/TomzxCode/task-stack).
It adds a **Qt 6 interface for Linux**, with a focus on KDE Plasma, Wayland
and high-resolution displays.

![Task Stack showing the active task, queued work, recorded time and notes](docs/images/task-stack-qt.png)

## Why this fork exists

On my Plasma desktop, the original Python app's tray icon appeared as a
colored square. Right-clicking did nothing, and the task window was hard to
read at my display scale. The menu was already in the code, but the Xorg
backend selected by `pystray` could not display it.

I kept the original task engine and keyboard workflow and rebuilt the Linux
window and tray with Qt Widgets and PySide6.

## What changed

- **Plasma tray integration.** Qt publishes the icon and menu through
  StatusNotifierItem over D-Bus. Left-click to open the stack or right-click
  to finish the current task, open settings, view shortcuts or quit.
  The counter is rendered at multiple sizes with a transparent background.
- **Wayland and HiDPI.** The window uses Qt's display scaling. The task list
  hides secondary columns as the window narrows, keeping the title and
  duration visible.
- **Desktop appearance.** The app uses Breeze when the Qt style plugin is
  available. It also reads Plasma colors and fonts from `kdeglobals` and
  watches for color changes. The default task text is at least 11 pt.
- **Graphical settings.** Press <kbd>Ctrl</kbd> + <kbd>,</kbd> or choose
  **Settings…** in the window or tray. Change the global shortcut, preview
  fonts, edit tray color thresholds and choose whether to show the window
  at startup or remember its size. Saving updates the running app.
- **Linux packaging.** The Python package includes a desktop entry and an
  SVG application icon. See the [launcher instructions](python/README.md#linux-and-kde-plasma)
  for a local checkout.

| General settings | Tray colors and thresholds |
| --- | --- |
| ![Shortcut, startup options and font preview](docs/images/settings-general.png) | ![Editable task counts and color swatches](docs/images/settings-tray.png) |

## What comes from upstream

Tom Rochette’s original Python app provides the task stack, keyboard commands,
notes, filtering, multi-selection, time tracking and task history. The fork
reuses its YAML storage and global shortcut listener. Existing Python users
can keep their files without a migration.

| File | Contents |
| --- | --- |
| `~/.task-stack.yaml` | Active stack and timing events |
| `~/.task-stack.history.yaml` | Completed and removed tasks |
| `~/.task-stack.settings.yaml` | Shortcut, appearance and window preferences |

The Qt interface is the default on Linux. Windows and macOS retain the
original Tk interface. The separate [Go implementation](go/) is unchanged.

## Quick start

From the repository root, use [uv](https://docs.astral.sh/uv/) with Python 3.14 or newer.

```bash
cd python
uv sync
uv run task-stack --show
```

To add **Task Stack** to the KDE application menu, run `./init.sh` from
`python/`. It also supports Distrobox. Use `./init.sh --dry-run` to preview
the launcher before installing it.

Type a task and press **Enter** to make it current. **Shift+Enter** queues
it next. Press **Esc** to clear the selection or hide the window. Closing
the window keeps the app in the tray. Choose **Quit** to stop it.

For a tray-only start with the default settings, run `uv run task-stack`.
The default global shortcut is **Ctrl+Shift+T**.

**Wayland note.** The compositor controls window placement and focus.
Plasma shortcuts use KGlobalAccel via `gdbus`. The `pynput` fallback may
only work while an XWayland app has focus. You can always open the stack from the Plasma tray.

To try the previous interface on Linux, quit the running instance first,
then run `TASK_STACK_UI=tk uv run task-stack` with a Tk-enabled Python.

## Documentation and development

- [Python installation and platform notes](python/README.md)
- [Keyboard shortcuts](docs/user-guide/keyboard-shortcuts.md) and [configuration](docs/user-guide/configuration.md)
- [Architecture](docs/developer-guide/architecture.md) and [Qt source](python/src/task_stack/qt/)

Run the Linux UI tests from the `python/` directory. They use temporary
data files and an offscreen Qt window.

```bash
uv run python -m unittest discover -s tests
uv run ruff check src/task_stack/qt tests
```

To preview the full documentation, run `uv run mkdocs serve` from the
repository root.

## License

[MIT](LICENSE). Original project copyright © 2026 Tom Rochette.
