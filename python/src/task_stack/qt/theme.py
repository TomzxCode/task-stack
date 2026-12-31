import os
from configparser import ConfigParser, Error
from pathlib import Path

from PySide6.QtCore import QFileSystemWatcher, QTimer
from PySide6.QtGui import QColor, QFont, QPalette


class PlasmaTheme:
    """PySide wheels may ship without KDE's platform theme plugin."""

    def __init__(self, app):
        self.app = app
        self.path = Path(os.getenv("XDG_CONFIG_HOME") or Path.home() / ".config") / "kdeglobals"
        self.base = app.palette()
        self.font = app.font()
        self.watcher = QFileSystemWatcher(app)
        self.timer = QTimer(app, singleShot=True, interval=150)
        self.timer.timeout.connect(self.apply)
        self.watcher.fileChanged.connect(lambda _: self.timer.start())
        if "KDE" in os.getenv("XDG_CURRENT_DESKTOP", "").upper():
            self.apply()

    def apply(self):
        config = ConfigParser(interpolation=None, strict=False)
        try:
            config.read(self.path, encoding="utf-8")
        except Error, UnicodeError:
            return
        if str(self.path) not in self.watcher.files():
            self.watcher.addPath(str(self.path))
        font = QFont(self.font)
        name = config.get("General", "font", fallback="")
        if name:
            font.fromString(name)
        self.app.setFont(font)
        palette = QPalette(self.base)
        for group, bg, fg in [
            ("View", QPalette.Base, QPalette.Text),
            ("Window", QPalette.Window, QPalette.WindowText),
            ("Button", QPalette.Button, QPalette.ButtonText),
            ("Selection", QPalette.Highlight, QPalette.HighlightedText),
            ("Tooltip", QPalette.ToolTipBase, QPalette.ToolTipText),
        ]:
            for key, role in [
                ("BackgroundNormal", bg),
                ("ForegroundNormal", fg),
                ("ForegroundInactive", QPalette.PlaceholderText),
                ("ForegroundLink", QPalette.Link),
            ]:
                value = config.get("Colors:" + group, key, fallback="")
                if role in (QPalette.PlaceholderText, QPalette.Link) and group != "View":
                    continue
                try:
                    r, g, b = map(int, value.split(","))
                except ValueError:
                    continue
                color = QColor(r, g, b)
                for state in (QPalette.Active, QPalette.Inactive):
                    palette.setColor(state, role, color)
                if role == QPalette.Highlight:
                    palette.setColor(QPalette.Accent, color)
                if key == "BackgroundNormal":
                    palette.setColor(QPalette.Disabled, role, color)
        self.app.setPalette(palette)
