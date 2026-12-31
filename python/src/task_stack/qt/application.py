import signal
import subprocess
import sys

from PySide6.QtCore import ClassInfo, QObject, QStandardPaths, Qt, Slot
from PySide6.QtDBus import QDBusConnection, QDBusInterface
from PySide6.QtWidgets import QApplication, QStyleFactory

from .. import settings
from .plasma import PlasmaShortcut
from .theme import PlasmaTheme
from .tray import Tray
from .window import StackWindow

APP_ID = "org.taskstack.TaskStack"


@ClassInfo(**{"D-Bus Interface": APP_ID})
class Activation(QObject):
    def __init__(self, window):
        super().__init__(window)
        self.window = window

    @Slot()
    def Show(self):
        self.window.requested.emit()


def run():
    app = QApplication(sys.argv)
    app.setApplicationName("Task Stack")
    # A launcher inside a uv virtualenv is invisible to the host portal.
    if QStandardPaths.locate(QStandardPaths.ApplicationsLocation, "task-stack.desktop"):
        app.setDesktopFileName("task-stack")
    app.setQuitOnLastWindowClosed(False)
    if "breeze" in (key.lower() for key in QStyleFactory.keys()):
        app.setStyle("Breeze")
    bus = QDBusConnection.sessionBus()
    if bus.isConnected() and not bus.registerService(APP_ID):
        if bus.interface().isServiceRegistered(APP_ID).value():
            QDBusInterface(APP_ID, "/TaskStack", APP_ID, bus).call("Show")
            return
    app.plasma_theme = PlasmaTheme(app)
    window = StackWindow()
    window.requested.connect(window.present, Qt.QueuedConnection)
    activation = Activation(window)
    bus.registerObject("/TaskStack", activation, QDBusConnection.ExportAllSlots)
    listener = None
    shortcut = "unavailable"
    try:
        from .. import hotkey
        from ..hotkey_listener import HotkeyListener

        spec = hotkey.parse_or_default(settings.load().hotkey, settings.DEFAULT_HOTKEY)
        if PlasmaShortcut.available():
            try:
                plasma = PlasmaShortcut(window.requested.emit)
                plasma.start(spec)
                listener = plasma
            except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
                print(f"Plasma shortcut unavailable: {error}", file=sys.stderr)
        if listener is None:
            listener = HotkeyListener(window.requested.emit, spec)
            listener.start()
        shortcut = spec.pretty
    except (ImportError, OSError, RuntimeError) as error:
        print(f"Global shortcut unavailable: {error}", file=sys.stderr)

    tray = Tray(window, shortcut)

    def apply_shortcut(spec):
        if listener and spec is not None:
            if not isinstance(listener, PlasmaShortcut):
                listener.set_shortcut(spec)
            tray.open_action.setText(f"Open Stack ({spec.pretty})")

    if isinstance(listener, PlasmaShortcut):
        window.plasma_shortcut = listener
    window.shortcut_changed.connect(apply_shortcut)
    window.shortcut_available = shortcut != "unavailable"
    tray.show()
    if not tray.isSystemTrayAvailable():
        app.setQuitOnLastWindowClosed(True)
    if app.quitOnLastWindowClosed() or "--show" in sys.argv or settings.load().show_on_start:
        window.present()
    signal.signal(signal.SIGINT, lambda *_: app.quit())
    signal.signal(signal.SIGTERM, lambda *_: app.quit())
    app.aboutToQuit.connect(window.persist)
    try:
        app.exec()
    finally:
        tray.hide()
        if listener:
            listener.stop()
