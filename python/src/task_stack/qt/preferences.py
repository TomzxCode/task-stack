import subprocess
from dataclasses import replace

from PySide6.QtCore import Qt
from PySide6.QtGui import QColor, QFont, QIcon, QPixmap
from PySide6.QtWidgets import (
    QApplication,
    QCheckBox,
    QColorDialog,
    QDialog,
    QDialogButtonBox,
    QFontComboBox,
    QFormLayout,
    QGroupBox,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QPushButton,
    QScrollArea,
    QSpinBox,
    QTabWidget,
    QVBoxLayout,
    QWidget,
)

from .. import settings


def task_font(config):
    font = QFont(QApplication.font())
    if config.font_family != settings.DEFAULT_FONT_FAMILY:
        font.setFamily(config.font_family)
    if config.follow_system_size and config.font_size == settings.DEFAULT_FONT_SIZE:
        font.setPointSizeF(max(settings.DEFAULT_FONT_SIZE, font.pointSizeF()))
    else:
        font.setPointSize(config.font_size)
    return font


class Threshold(QWidget):
    def __init__(self, count, rgb, remove):
        super().__init__()
        layout = QHBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        self.count = QSpinBox(minimum=1, maximum=2147483647, value=count)
        self.count.setAccessibleName("Minimum task count")
        self.pick = QPushButton()
        self.pick.clicked.connect(self.choose)
        self.set_color(QColor(*rgb))
        self.remove = QPushButton("Remove")
        self.remove.clicked.connect(lambda: remove(self))
        layout.addWidget(QLabel("From"))
        layout.addWidget(self.count, 1)
        layout.addWidget(self.pick, 1)
        layout.addWidget(self.remove)

    def set_color(self, color):
        self.color = color
        swatch = QPixmap(32, 32)
        swatch.fill(color)
        self.pick.setIcon(QIcon(swatch))
        self.pick.setText(color.name())

    def choose(self):
        color = QColorDialog.getColor(self.color, self, "Tray color")
        if color.isValid():
            self.set_color(color)


class Preferences(QDialog):
    def __init__(self, parent, shortcut_available):
        super().__init__(parent)
        self.setFont(task_font(settings.Settings()))
        self.setWindowTitle("Task Stack Settings")
        self.config = settings.load()
        self.spec = None
        layout = QVBoxLayout(self)
        tabs = QTabWidget()
        layout.addWidget(tabs)
        general = QWidget()
        tabs.addTab(general, "General")
        body = QVBoxLayout(general)
        body.setSpacing(12)
        behavior = QGroupBox("Window")
        form = QFormLayout(behavior)
        self.hotkey = QLineEdit(self.config.hotkey)
        self.hotkey.setEnabled(shortcut_available)
        form.addRow("Global shortcut", self.hotkey)
        if not shortcut_available:
            form.addRow(QLabel("Shortcut listener unavailable in this session."))
        self.start = QCheckBox("Show window on startup")
        self.start.setChecked(self.config.show_on_start)
        self.remember = QCheckBox("Remember window size and position where supported")
        self.remember.setChecked(self.config.remember_geometry)
        form.addRow(self.start)
        form.addRow(self.remember)
        body.addWidget(behavior)

        text = QGroupBox("Task text")
        font_form = QFormLayout(text)
        self.system = QCheckBox("Use system font")
        self.family = QFontComboBox()
        self.family.setCurrentFont(task_font(self.config))
        self.system.toggled.connect(self.family.setDisabled)
        self.system.setChecked(self.config.font_family == settings.DEFAULT_FONT_FAMILY)
        self.auto = QCheckBox("Use system size (at least 11 pt)")
        self.point_size = QSpinBox(minimum=6, maximum=72, suffix=" pt", value=self.config.font_size)
        self.auto.toggled.connect(self.point_size.setDisabled)
        self.auto.setChecked(self.config.follow_system_size)
        font_form.addRow(self.system)
        font_form.addRow("Font", self.family)
        font_form.addRow(self.auto)
        font_form.addRow("Size", self.point_size)
        self.preview = QLabel("Review project notes")
        self.preview.setFixedHeight(self.fontMetrics().height() * 4)
        self.preview.setMinimumWidth(1)
        self.preview.setTextFormat(Qt.PlainText)
        self.preview.setAlignment(Qt.AlignCenter)
        font_form.addRow(self.preview)
        for signal in (
            self.system.toggled,
            self.auto.toggled,
            self.point_size.valueChanged,
            self.family.currentFontChanged,
        ):
            signal.connect(self.update_preview)
        self.update_preview()
        body.addWidget(text)
        body.addStretch()

        colors = QWidget()
        tabs.addTab(colors, "Tray icon")
        column = QVBoxLayout(colors)
        column.addWidget(QLabel("Choose the color from each task count. An empty stack is gray."))
        scroll = QScrollArea(widgetResizable=True)
        content = QWidget()
        self.rows = []
        self.list_layout = QVBoxLayout(content)
        self.list_layout.setAlignment(Qt.AlignTop)
        scroll.setWidget(content)
        column.addWidget(scroll)
        controls = QHBoxLayout()
        add = QPushButton("Add threshold")
        add.clicked.connect(self.add_threshold)
        reset = QPushButton("Restore default colors")
        reset.clicked.connect(lambda: self.populate(settings.Settings()))
        controls.addWidget(add)
        controls.addStretch()
        controls.addWidget(reset)
        column.addLayout(controls)
        self.populate(self.config)
        self.error = QLabel(wordWrap=True)
        self.error.setTextFormat(Qt.PlainText)
        self.error.hide()
        layout.addWidget(self.error)
        buttons = QDialogButtonBox(QDialogButtonBox.Save | QDialogButtonBox.Cancel)
        buttons.accepted.connect(self.accept)
        buttons.rejected.connect(self.reject)
        layout.addWidget(buttons)
        self.resize(490, self.sizeHint().height())

    def font_settings(self):
        return replace(
            self.config,
            font_family=settings.DEFAULT_FONT_FAMILY
            if self.system.isChecked()
            else self.family.currentText(),
            font_size=settings.DEFAULT_FONT_SIZE
            if self.auto.isChecked()
            else self.point_size.value(),
            follow_system_size=self.auto.isChecked(),
        )

    def update_preview(self):
        font = task_font(self.font_settings())
        self.preview.setFont(font)
        self.preview.setText("Aa" if font.pointSizeF() > 25 else "Review project notes")

    def populate(self, config):
        for row in self.rows.copy():
            self.remove_row(row)
        for count, rgb in config.resolved_icon_thresholds():
            self.append_row(count, rgb)

    def append_row(self, count, rgb):
        row = Threshold(count, rgb, self.remove_row)
        self.rows.append(row)
        self.list_layout.addWidget(row)
        self.rows[0].remove.setEnabled(len(self.rows) > 1)

    def add_threshold(self):
        self.append_row(max(row.count.value() for row in self.rows) + 1, (70, 130, 180))
        self.rows[-1].count.setFocus()

    def remove_row(self, row):
        self.rows.remove(row)
        self.list_layout.removeWidget(row)
        row.hide()
        row.deleteLater()
        if len(self.rows) == 1:
            self.rows[0].remove.setEnabled(False)

    def accept(self):
        config = self.font_settings()
        config.show_on_start = self.start.isChecked()
        config.remember_geometry = self.remember.isChecked()
        if not config.remember_geometry:
            config.window = None
        config.hotkey = self.hotkey.text().strip()
        try:
            if self.hotkey.isEnabled():
                from ..hotkey import parse

                self.spec = parse(config.hotkey)
            thresholds = [
                settings.IconThreshold(row.count.value(), row.color.getRgb()[:3])
                for row in self.rows
            ]
            if len({t.min_count for t in thresholds}) != len(thresholds):
                raise ValueError("Tray thresholds must have different task counts.")
            if (
                sorted((t.min_count, t.color) for t in thresholds)
                != config.resolved_icon_thresholds()
            ):
                config.icon_thresholds = thresholds
            plasma = getattr(self.parent(), "plasma_shortcut", None)
            if plasma and self.spec:
                plasma.set_shortcut(self.spec)
            if not settings.save(config):
                if plasma and self.spec:
                    plasma.set_shortcut(parse(self.config.hotkey))
                raise OSError(f"Cannot save {settings.SETTINGS_FILE}")
        except (ValueError, ImportError, OSError, subprocess.SubprocessError) as exc:
            self.error.setText(str(exc))
            self.error.show()
            return
        self.config = config
        super().accept()
