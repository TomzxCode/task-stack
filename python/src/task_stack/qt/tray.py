from PySide6.QtCore import Qt
from PySide6.QtGui import QColor, QIcon, QPainter, QPixmap
from PySide6.QtWidgets import QApplication, QMenu, QSystemTrayIcon

from .. import settings, stack
from ..icon import _fg_for


def counter(count: int, config: settings.Settings) -> QIcon:
    thresholds = config.resolved_icon_thresholds()
    rgb = (120, 120, 120)
    if count:
        rgb = next((color for n, color in reversed(thresholds) if n <= count), thresholds[0][1])
    icon = QIcon()
    for size in (16, 22, 24, 32, 44, 48, 64, 128):
        pix = QPixmap(size, size)
        pix.fill(Qt.transparent)
        with QPainter(pix) as painter:
            painter.setRenderHint(QPainter.Antialiasing)
            painter.setBrush(QColor(*rgb))
            painter.setPen(Qt.NoPen)
            painter.drawEllipse(pix.rect().adjusted(1, 1, -1, -1))
            if count:
                label = str(min(count, 99))
                font = QApplication.font()
                font.setBold(True)
                font.setPixelSize(int(size * (0.65 if count < 10 else 0.48)))
                painter.setFont(font)
                painter.setPen(QColor(*_fg_for(rgb)))
                bounds = painter.fontMetrics().tightBoundingRect(label)
                painter.drawText(pix.rect().center() - bounds.center(), label)
        icon.addPixmap(pix)
    return icon


class Tray(QSystemTrayIcon):
    def __init__(self, window, shortcut):
        super().__init__(window)
        self.menu = QMenu(window)
        self.current = self.menu.addAction("")
        self.current.setEnabled(False)
        self.menu.addSeparator()
        self.open_action = self.menu.addAction(f"Open Stack ({shortcut})", window.present)
        self.done = self.menu.addAction("Mark Done (pop)", window.complete)
        self.menu.addSeparator()
        self.menu.addAction("Settings…", window.preferences)
        self.menu.addAction("Keyboard Shortcuts", window.help)
        self.menu.addAction("Quit", QApplication.quit)
        self.setContextMenu(self.menu)
        self.activated.connect(
            lambda reason: (
                window.present() if reason == QSystemTrayIcon.ActivationReason.Trigger else None
            )
        )
        window.changed.connect(self.refresh)
        self.refresh(window.tasks)

    def refresh(self, tasks: list[stack.Task]):
        title = tasks[0].text if tasks else "No tasks"
        self.current.setText(title.replace("&", "&&"))
        self.done.setEnabled(bool(tasks))
        self.setToolTip(title)
        icon = counter(len(tasks), settings.load())
        self.setIcon(icon)
        QApplication.setWindowIcon(icon)
