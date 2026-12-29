"""Register the configured key with Plasma, including native Wayland sessions."""

import json
import os
import shutil
import subprocess
from contextlib import suppress
from time import monotonic

from PySide6.QtCore import QObject, QThreadPool, QTimer, Signal, Slot
from PySide6.QtDBus import QDBusConnection, QDBusMessage
from PySide6.QtGui import QKeySequence
from PySide6.QtWidgets import QApplication

SERVICE = "org.kde.kglobalaccel"
ACTION = "['taskstack', 'show', 'Task Stack', 'Open Stack']"
SET_PRESENT = 2
NO_AUTOLOADING = 4


def key_code(spec):
    modifiers = {"cmd": "Meta", "ctrl": "Ctrl", "shift": "Shift", "alt": "Alt"}
    key = spec.char or spec.named_key.name
    key = {"page_up": "PgUp", "page_down": "PgDown", "esc": "Esc"}.get(key, key)
    sequence = QKeySequence("+".join([*(modifiers[m] for m in spec.modifiers), key]))
    if sequence.isEmpty() or not sequence.toString():
        raise ValueError(f"Unknown Plasma shortcut: {spec.pretty}")
    return sequence[0].toCombined()


def call(method, *args):
    # gdbus marshals the typed arrays and unsigned flags using introspection.
    return subprocess.check_output(
        [
            "gdbus",
            "call",
            "--session",
            "--dest",
            SERVICE,
            "--object-path",
            "/kglobalaccel",
            "--method",
            "org.kde.KGlobalAccel." + method,
            *args,
        ],
        text=True,
        timeout=3,
    ).strip()


class PlasmaShortcut(QObject):
    def __init__(self, callback):
        super().__init__()
        self.callback = callback
        self.code = None

    @staticmethod
    def available():
        bus = QDBusConnection.sessionBus()
        return (
            "KDE" in os.getenv("XDG_CURRENT_DESKTOP", "").upper()
            and shutil.which("gdbus")
            and bus.isConnected()
            and bus.interface().isServiceRegistered(SERVICE).value()
        )

    def start(self, spec):
        call("doRegister", ACTION)
        try:
            if not QDBusConnection.sessionBus().connect(
                SERVICE,
                "/component/taskstack",
                "org.kde.kglobalaccel.Component",
                "globalShortcutPressed",
                self,
                "1pressed(QString,QString,qlonglong)",
            ):
                raise RuntimeError("Cannot connect to Plasma shortcut events")
            self.set_shortcut(spec)
        except Exception:
            self.stop()
            raise

    def set_shortcut(self, spec):
        code = key_code(spec)
        if code == self.code:
            return
        flags = str(SET_PRESENT | NO_AUTOLOADING)
        result = call("setShortcut", ACTION, f"[{code}]", flags)
        if result != f"([{code}],)":
            if self.code is not None:
                call("setShortcut", ACTION, f"[{self.code}]", flags)
            raise ValueError(f"Plasma could not assign {spec.pretty}. Check KDE Shortcuts.")
        self.code = code

    @Slot(str, str, "qlonglong")
    def pressed(self, component, action, timestamp):
        if component == "taskstack" and action == "show":
            self.callback()

    def stop(self):
        call("unRegister", ACTION)


def _kwin_query(path, interface, method, argument):
    result = subprocess.check_output(
        [
            "busctl",
            "--user",
            "--json=short",
            "call",
            "org.kde.KWin",
            path,
            interface,
            method,
            "s",
            argument,
        ],
        timeout=0.5,
        stderr=subprocess.DEVNULL,
    )
    return json.loads(result)["data"][0]


def _window_match(title, pid):
    """Match only the current application's own top-level window."""
    try:
        matches = _kwin_query("/WindowsRunner", "org.kde.krunner1", "Match", title)
        for match_id, caption, *_ in matches:
            if caption != title or not match_id.startswith("0_{"):
                continue
            info = _kwin_query("/KWin", "org.kde.KWin", "getWindowInfo", match_id[2:])
            if info.get("pid", {}).get("data") == pid:
                return match_id
    except OSError, subprocess.SubprocessError, ValueError, TypeError, IndexError, KeyError:
        return None


class PlasmaActivation(QObject):
    """Use KWin's window switcher if a Wayland activation request lost focus."""

    found = Signal(int, str)

    def __init__(self, window):
        super().__init__(window)
        self.window = window
        self.request = 0
        self.deadline = 0
        self.found.connect(self.activate)
        self.delay = QTimer(self, singleShot=True)
        self.delay.timeout.connect(self.lookup)

    def schedule(self):
        self.request += 1
        self.deadline = monotonic() + 1
        self.delay.start(100)

    def needed(self):
        return (
            monotonic() < self.deadline
            and self.window.isVisible()
            and not self.window.isMinimized()
            and not self.window.isActiveWindow()
            and not QApplication.activeModalWidget()
        )

    def lookup(self):
        if not self.needed():
            return
        bus = QDBusConnection.sessionBus()
        if not bus.isConnected():
            return
        # The bus sees the host PID, unlike os.getpid() inside Distrobox.
        pid = bus.interface().servicePid(bus.baseService()).value()
        if not pid:
            return
        request, title = self.request, self.window.windowTitle()

        def find():
            match = _window_match(title, pid)
            if match:
                # The window may have been destroyed during the D-Bus query.
                with suppress(RuntimeError):
                    self.found.emit(request, match)

        QThreadPool.globalInstance().start(find)

    @Slot(int, str)
    def activate(self, request, match):
        if request != self.request or not match or not self.needed():
            return
        message = QDBusMessage.createMethodCall(
            "org.kde.KWin", "/WindowsRunner", "org.kde.krunner1", "Run"
        )
        message.setArguments([match, ""])
        QDBusConnection.sessionBus().asyncCall(message)
