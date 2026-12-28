"""Register the configured key with Plasma, including native Wayland sessions."""

import os
import shutil
import subprocess

from PySide6.QtCore import QObject, Slot
from PySide6.QtDBus import QDBusConnection
from PySide6.QtGui import QKeySequence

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
