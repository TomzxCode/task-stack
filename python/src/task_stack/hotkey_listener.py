from __future__ import annotations

import os
import subprocess
import sys
import threading
from typing import Callable

from pynput import keyboard

from . import hotkey as hk
from . import settings as cfg


class HotkeyListener:
    """Global hotkey listener configured from `Settings.hotkey`.

    On macOS, the listener runs in a dedicated subprocess (see
    `task_stack._hotkey_subprocess`). Running pynput's CFRunLoop-based listener
    in the same process as Tk's `mainloop` on Python 3.14 reliably crashes with
    "PyEval_RestoreThread: ... GIL is released" — see pynput issues #366 / #511.
    Isolating it in a subprocess removes the offending interaction entirely.

    On other platforms, the listener runs in-process on a background thread.
    Matches by `KeyCode.char` AND by `KeyCode.vk` so combos like Ctrl+Shift+T
    keep working on macOS, where Ctrl masks the character translation.
    """

    def __init__(
        self,
        callback: Callable[[], None],
        spec: hk.HotkeySpec | None = None,
    ) -> None:
        self._callback = callback
        if spec is None:
            spec = hk.parse_or_default(cfg.load().hotkey, cfg.DEFAULT_HOTKEY)
        self._spec = spec
        self._listener: keyboard.Listener | None = None
        self._proc: subprocess.Popen[str] | None = None
        self._reader: threading.Thread | None = None
        self._held: dict[str, bool] = {"ctrl": False, "shift": False, "alt": False, "cmd": False}

    @property
    def pretty(self) -> str:
        return self._spec.pretty

    def start(self) -> None:
        if sys.platform == "darwin":
            self._start_subprocess()
        else:
            self._start_in_process()
        if os.environ.get("TASK_STACK_DEBUG_HOTKEY"):
            sys.stderr.write(f"[task-stack] hotkey listener registered for {self._spec.pretty}\n")
            sys.stderr.flush()

    def stop(self) -> None:
        if self._proc is not None:
            self._stop_subprocess()
            return
        listener = self._listener
        if listener is None:
            return
        listener.stop()
        if listener.is_alive():
            try:
                listener.join(timeout=2.0)
            except RuntimeError:
                pass
        self._listener = None

    # ------------------------------------------------------------------
    # Subprocess (macOS) implementation
    # ------------------------------------------------------------------

    def _start_subprocess(self) -> None:
        env = os.environ.copy()
        # Ensure the child can find the task_stack package without relying on
        # the parent's cwd. Prepending repo's src dir is unnecessary because we
        # invoke via -m and rely on the installed entry, but keep PYTHONPATH
        # pass-through for editable installs.
        proc = subprocess.Popen(
            [sys.executable, "-m", "task_stack._hotkey_subprocess", self._spec_to_arg()],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=None,  # inherit so debug logs still surface
            text=True,
            bufsize=1,  # line buffered
            env=env,
        )
        self._proc = proc
        self._reader = threading.Thread(
            target=self._read_subprocess,
            args=(proc,),
            name="hotkey-reader",
            daemon=True,
        )
        self._reader.start()

    def _spec_to_arg(self) -> str:
        return self._spec.pretty.lower()

    def _read_subprocess(self, proc: subprocess.Popen[str]) -> None:
        stdout = proc.stdout
        if stdout is None:
            return
        try:
            for line in stdout:
                if line.strip() != "FIRE":
                    continue
                try:
                    self._callback()
                except Exception as exc:
                    sys.stderr.write(f"[task-stack] hotkey callback error: {exc!r}\n")
                    sys.stderr.flush()
        except Exception:
            pass

    def _stop_subprocess(self) -> None:
        proc = self._proc
        self._proc = None
        if proc is None:
            return
        if proc.poll() is None:
            try:
                proc.terminate()
            except OSError:
                pass
            try:
                proc.wait(timeout=2.0)
            except subprocess.TimeoutExpired:
                try:
                    proc.kill()
                except OSError:
                    pass
                try:
                    proc.wait(timeout=1.0)
                except subprocess.TimeoutExpired:
                    pass
        reader = self._reader
        self._reader = None
        if reader is not None and reader.is_alive():
            reader.join(timeout=1.0)

    # ------------------------------------------------------------------
    # In-process implementation (Linux / Windows)
    # ------------------------------------------------------------------

    def _start_in_process(self) -> None:
        self._listener = keyboard.Listener(
            on_press=self._on_press,
            on_release=self._on_release,
        )
        self._listener.daemon = True
        self._listener.start()

    @staticmethod
    def _modifier_for_key(key: object) -> str | None:
        for mod in ("ctrl", "shift", "alt", "cmd"):
            if key in hk.modifier_keys(mod):
                return mod
        return None

    def set_shortcut(self, spec: hk.HotkeySpec) -> None:
        """Replace the in-process listener's immutable shortcut between key events."""
        self._spec = spec

    def _on_press(self, key: object) -> None:
        if os.environ.get("TASK_STACK_DEBUG_HOTKEY"):
            sys.stderr.write(f"[task-stack] key press: {key!r}\n")
            sys.stderr.flush()
        mod = self._modifier_for_key(key)
        if mod is not None:
            self._held[mod] = True
            return
        held_set = {m for m, v in self._held.items() if v}
        spec = self._spec
        if held_set != spec.modifiers:
            return
        if not spec.matches_key(key):
            return
        if os.environ.get("TASK_STACK_DEBUG_HOTKEY"):
            sys.stderr.write("[task-stack] hotkey fired\n")
            sys.stderr.flush()
        try:
            self._callback()
        except Exception as exc:
            sys.stderr.write(f"[task-stack] hotkey callback error: {exc!r}\n")
            sys.stderr.flush()

    def _on_release(self, key: object) -> None:
        mod = self._modifier_for_key(key)
        if mod is not None:
            self._held[mod] = False
