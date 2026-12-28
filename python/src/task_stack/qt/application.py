import signal
import sys

from PySide6.QtCore import QStandardPaths, Qt
from PySide6.QtWidgets import QApplication, QStyleFactory

from .. import settings
from .theme import PlasmaTheme
from .tray import Tray
from .window import StackWindow


def run():
    app = QApplication(sys.argv)
    app.setApplicationName("Task Stack")
    # A launcher inside a uv virtualenv is invisible to the host portal.
    if QStandardPaths.locate(QStandardPaths.ApplicationsLocation, "task-stack.desktop"):
        app.setDesktopFileName("task-stack")
    app.setQuitOnLastWindowClosed(False)
    if "breeze" in (key.lower() for key in QStyleFactory.keys()):
        app.setStyle("Breeze")
    app.plasma_theme = PlasmaTheme(app)
    window = StackWindow()
    window.requested.connect(window.present, Qt.QueuedConnection)
    listener = None
    shortcut = "unavailable"
    try:
        from .. import hotkey
        from ..hotkey_listener import HotkeyListener

        spec = hotkey.parse_or_default(settings.load().hotkey, settings.DEFAULT_HOTKEY)
        listener = HotkeyListener(window.requested.emit, spec)
        listener.start()
        shortcut = spec.pretty
    except (ImportError, OSError, RuntimeError) as error:
        print(f"Global shortcut unavailable: {error}", file=sys.stderr)

    tray = Tray(window, shortcut)

    def apply_shortcut(spec):
        if listener and spec is not None:
            listener.set_shortcut(spec)
            tray.open_action.setText(f"Open Stack ({spec.pretty})")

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
