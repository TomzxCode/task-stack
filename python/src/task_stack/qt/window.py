import os
import re

from PySide6.QtCore import QEvent, QItemSelectionModel, Qt, QTimer, QUrl, Signal
from PySide6.QtGui import QDesktopServices, QPalette, QShortcut, QTextCursor
from PySide6.QtWidgets import (
    QAbstractItemView,
    QApplication,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QMessageBox,
    QPushButton,
    QTextEdit,
    QTreeWidget,
    QTreeWidgetItem,
    QVBoxLayout,
    QWidget,
)

from .. import settings, stack
from .plasma import PlasmaActivation
from .preferences import Preferences, task_font


def timestamp(value):
    label = stack.format_timestamp(value)
    return value.astimezone().strftime("%H:%M") if len(label) == 2 else label


def matches(query, title):
    chars = iter(title.casefold())
    return all(ch in chars for ch in query.casefold())


class Notes(QTextEdit):
    def __init__(self):
        super().__init__()
        self.setAcceptRichText(False)
        self.setPlaceholderText("Add a description…")
        self.textChanged.connect(self.links)

    def links(self):
        selections = []
        text = self.toPlainText()
        for match in re.finditer(r"https?://[^\s<>]+", text):
            selection = QTextEdit.ExtraSelection()
            cursor = self.textCursor()
            # Qt positions count UTF-16 code units.
            start = len(text[: match.start()].encode("utf-16-le")) // 2
            cursor.setPosition(start)
            cursor.setPosition(
                start + len(match[0].encode("utf-16-le")) // 2, QTextCursor.KeepAnchor
            )
            selection.cursor = cursor
            selection.format.setFontUnderline(True)
            selection.format.setForeground(self.palette().link())
            selections.append(selection)
        self.setExtraSelections(selections)

    def mouseReleaseEvent(self, event):
        super().mouseReleaseEvent(event)
        if event.button() == Qt.LeftButton and not self.textCursor().hasSelection():
            pos = self.cursorForPosition(event.position().toPoint()).position()
            for item in self.extraSelections():
                if item.cursor.selectionStart() <= pos < item.cursor.selectionEnd():
                    QDesktopServices.openUrl(QUrl(item.cursor.selectedText()))
                    break


class Tasks(QTreeWidget):
    moved = Signal(int, int)

    def __init__(self):
        super().__init__()
        self.setHeaderLabels(["#", "Task", "Runs", "Started", "Last active", "Duration"])
        self.setRootIsDecorated(False)
        self.setSelectionMode(QAbstractItemView.ExtendedSelection)
        self.setDragDropMode(QAbstractItemView.InternalMove)
        self.setDefaultDropAction(Qt.MoveAction)
        self.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.header().setStretchLastSection(False)
        self.header().setSectionResizeMode(QHeaderView.ResizeToContents)
        self.header().setSectionResizeMode(1, QHeaderView.Stretch)
        self.header().setSectionsMovable(False)
        self.setStyleSheet("QTreeView::item { padding: 7px 4px; }")

    def resizeEvent(self, event):
        super().resizeEvent(event)
        em = self.fontMetrics().height()
        for column, width in [(2, 31), (3, 39), (4, 34)]:
            self.setColumnHidden(column, self.width() < em * width)

    def dropEvent(self, event):
        if event.source() is self and self.currentItem():
            target = self.itemAt(event.position().toPoint()) or self.topLevelItem(
                self.topLevelItemCount() - 1
            )
            self.moved.emit(self.currentItem().data(0, Qt.UserRole), target.data(0, Qt.UserRole))
            # The stack owns the move. Qt must not delete the source rows again.
            event.ignore()


class StackWindow(QWidget):
    requested = Signal()
    changed = Signal(list)
    shortcut_changed = Signal(object)
    shortcut_available = True

    def __init__(self):
        super().__init__()
        self.setWindowTitle("Task Stack")
        self.plasma_activation = None
        if (
            QApplication.platformName().startswith("wayland")
            and "KDE" in os.getenv("XDG_CURRENT_DESKTOP", "").upper()
        ):
            self.plasma_activation = PlasmaActivation(self)
        self.setMinimumSize(320, 160)
        self.tasks = stack.load()
        self.editing = None
        self.query = ""
        self.entry = QLineEdit(placeholderText="Add or filter tasks…", clearButtonEnabled=True)
        self.entry.setAccessibleName("Task title or filter")
        self.entry.textEdited.connect(self.filter)
        self.tree = Tasks()
        self.tree.itemSelectionChanged.connect(self.selection)
        self.tree.itemDoubleClicked.connect(lambda *_: self.edit())
        self.tree.moved.connect(self.move_tasks)
        self.notes = Notes()
        self.notes.setAccessibleName("Description")
        self.notes.hide()
        self.status = QLabel()
        help_button = QPushButton("Keyboard shortcuts  ?")
        help_button.clicked.connect(self.help)
        layout = QVBoxLayout(self)
        layout.setContentsMargins(14, 14, 14, 12)
        layout.setSpacing(10)
        layout.addWidget(self.entry)
        layout.addWidget(self.tree, 3)
        layout.addWidget(self.notes, 1)
        footer = QHBoxLayout()
        footer.addWidget(self.status)
        footer.addStretch()
        preferences = QPushButton("Settings…")
        preferences.clicked.connect(self.preferences)
        QShortcut("Ctrl+,", self, activated=self.preferences)
        footer.addWidget(preferences)
        footer.addWidget(help_button)
        layout.addLayout(footer)
        for widget in (self.entry, self.tree, self.notes):
            widget.installEventFilter(self)
        config = settings.load()
        self.apply_font(config)
        geo = config.window if config.remember_geometry else None
        self.resize(geo.width if geo else 800, geo.height if geo else 460)
        if geo and not QApplication.platformName().startswith("wayland"):
            self.move(geo.x, geo.y)
            if not any(
                s.availableGeometry().contains(self.geometry().center())
                for s in QApplication.screens()
            ):
                self.move(QApplication.primaryScreen().availableGeometry().topLeft())
        self.timer = QTimer(self, interval=1000)
        self.timer.timeout.connect(self.tick)
        self.timer.start()
        self.render()

    def apply_font(self, config):
        font = task_font(config)
        self.setFont(font)
        self.tree.setFont(font)
        self.tree.header().setFont(font)
        self.tree.header().setMinimumHeight(self.fontMetrics().height() + 10)
        self.entry.setTextMargins(8, 0, 8, 0)
        self.entry.setMinimumHeight(self.fontMetrics().height() * 2)
        for row in range(self.tree.topLevelItemCount()):
            item = self.tree.topLevelItem(row)
            if item.data(0, Qt.UserRole) == 0:
                bold = self.font()
                bold.setBold(True)
                item.setFont(1, bold)
                item.setFont(5, bold)

    def preferences(self):
        dialog = Preferences(self, self.shortcut_available)
        if dialog.exec():
            self.apply_font(dialog.config)
            self.shortcut_changed.emit(dialog.spec)
            self.changed.emit(self.tasks)
        dialog.deleteLater()

    def present(self):
        self.save_notes()
        tasks = stack.load()
        if tasks != self.tasks or not self.isVisible():
            self.replace(tasks)
        if not self.isVisible() or self.isMinimized():
            self.showNormal()
        self.raise_()
        self.activateWindow()
        if self.plasma_activation:
            self.plasma_activation.schedule()
        self.tree.setFocus()
        self.tick()

    def persist(self):
        self.save_notes()
        config = settings.load()
        if not config.remember_geometry:
            return
        rect = self.normalGeometry() if self.isMaximized() else self.geometry()
        config.window = settings.WindowGeometry(rect.width(), rect.height(), rect.x(), rect.y())
        settings.save(config)

    def closeEvent(self, event):
        self.persist()
        event.accept()

    def selected(self):
        return {item.data(0, Qt.UserRole) for item in self.tree.selectedItems()}

    def save_notes(self):
        if self.editing is not None and self.notes.document().isModified():
            self.tasks = stack.update_description(self.editing, self.notes.toPlainText())
            self.notes.document().setModified(False)
            for row in range(self.tree.topLevelItemCount()):
                item = self.tree.topLevelItem(row)
                if item.data(0, Qt.UserRole) == self.editing:
                    item.setText(1, self.title(self.editing))
                    break

    def title(self, index):
        task = self.tasks[index]
        return ("▶  " if index == 0 else "") + task.text + ("  ✎" if task.description else "")

    def selection(self):
        self.save_notes()
        selected = self.selected()
        self.editing = next(iter(selected)) if len(selected) == 1 else None
        if self.editing is not None:
            self.anchor = self.tree.indexOfTopLevelItem(self.tree.selectedItems()[0])
        self.notes.setVisible(self.editing is not None)
        if self.editing is None:
            if self.entry.text() != self.query:
                self.entry.setText(self.query)
        else:
            task = self.tasks[self.editing]
            self.entry.setText(task.text)
            self.notes.setPlainText(task.description)
        self.entry.setPlaceholderText(
            "Edit task…" if self.editing is not None else "Add or filter tasks…"
        )

    def filter(self, text):
        if self.editing is None:
            self.query = text
            self.render()

    def replace(self, tasks, selected=None):
        self.editing = None
        self.tasks = tasks
        self.query = ""
        self.render(selected)
        self.changed.emit(tasks)

    def render(self, selected=None):
        self.tree.blockSignals(True)
        self.anchor = None
        self.tree.clear()
        for i, task in enumerate(self.tasks):
            if not matches(self.query, task.text):
                continue
            row = self.tree.topLevelItemCount()
            item = QTreeWidgetItem(
                self.tree,
                [
                    str(row),
                    self.title(i),
                    f"×{task.execution_count}",
                    timestamp(task.started_at),
                    timestamp(task.last_current),
                    stack.format_duration(task.live_duration()),
                ],
            )
            item.setData(0, Qt.UserRole, i)
            item.setToolTip(1, task.text)
            item.setTextAlignment(5, Qt.AlignRight | Qt.AlignVCenter)
            if i == 0:
                font = self.font()
                font.setBold(True)
                item.setFont(1, font)
                item.setFont(5, font)
                item.setForeground(0, self.palette().brush(QPalette.Highlight))
            if selected and i in selected:
                self.tree.setCurrentItem(
                    item, 1, QItemSelectionModel.Select | QItemSelectionModel.Rows
                )
        self.tree.blockSignals(False)
        self.selection()
        count = len(self.tasks)
        prefix = f"{self.tree.topLevelItemCount()} of " if self.query else ""
        self.status.setText(
            f"{prefix}{count} task{'s' if count != 1 else ''}"
            if count
            else "No tasks — type above and press Enter"
        )
        if self.tree.currentItem():
            self.tree.scrollToItem(self.tree.currentItem())

    def tick(self):
        item = self.tree.topLevelItem(0)
        if self.isVisible() and item and item.data(0, Qt.UserRole) == 0:
            item.setText(5, stack.format_duration(self.tasks[0].live_duration()))

    def complete(self):
        self.save_notes()
        _, tasks = stack.pop()
        self.replace(tasks)

    def move_tasks(self, source, target):
        group = self.selected()
        if source in group and source != target:
            self.save_notes()
            tasks, mapping = stack.reorder_group(group, source, target)
            self.replace(tasks, {mapping[i] for i in group})

    def edit(self):
        if self.editing is not None:
            self.entry.setFocus()
            self.entry.selectAll()

    def submit(self, key, shift):
        title = self.entry.text().strip()
        if title:
            self.save_notes()
            if self.editing is not None:
                self.replace(stack.update_text(self.editing, title), {self.editing})
            else:
                push = (
                    stack.push_last
                    if key == Qt.Key_End
                    else (stack.push_next if shift and key != Qt.Key_Home else stack.push)
                )
                self.replace(push(title))
        self.tree.setFocus()

    def eventFilter(self, obj, event):
        if event.type() == QEvent.FocusOut and obj is self.notes:
            self.save_notes()
        if event.type() != QEvent.KeyPress:
            return False
        key = event.key()
        shift = bool(event.modifiers() & Qt.ShiftModifier)
        if key == Qt.Key_Escape:
            if obj is self.notes:
                self.save_notes()
            elif obj is self.tree and not self.selected() and not self.query:
                self.close()
                return True
            else:
                self.query = ""
                self.render()
            self.tree.setFocus()
            return True
        if obj is self.notes:
            return False
        if obj is self.entry:
            if key in (Qt.Key_Return, Qt.Key_Enter, Qt.Key_Home, Qt.Key_End):
                self.submit(key, shift)
                return True
            if key in (Qt.Key_Up, Qt.Key_Down):
                self.tree.setFocus()
                self.navigate(key, shift)
                return True
            return False
        if event.modifiers() & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier):
            return False
        if key in (Qt.Key_Return, Qt.Key_Enter):
            self.edit()
        elif key in (Qt.Key_Up, Qt.Key_Down):
            self.navigate(key, shift)
        elif (
            shift
            and 10 <= event.nativeScanCode() <= 19
            and QApplication.platformName() in ("wayland", "xcb")
        ):
            self.select_row((event.nativeScanCode() - 9) % 10, True)
        elif Qt.Key_0 <= key <= Qt.Key_9:
            self.select_row(key - Qt.Key_0, shift)
        elif key in (Qt.Key_Backspace, Qt.Key_Delete):
            indices = self.selected()
            if indices:
                self.save_notes()
                tasks = stack.remove_many(indices)
                self.replace(tasks, {min(min(indices), len(tasks) - 1)} if tasks else None)
        elif key in (Qt.Key_Left, Qt.Key_Right, Qt.Key_Home, Qt.Key_End):
            if self.editing is not None:
                i = self.editing
                dest = {
                    Qt.Key_Left: i - 1,
                    Qt.Key_Right: i + 1,
                    Qt.Key_Home: 0,
                    Qt.Key_End: len(self.tasks) - 1,
                }[key]
                if 0 <= dest < len(self.tasks):
                    self.save_notes()
                    self.replace(
                        stack.reorder(i, dest),
                        {dest} if key in (Qt.Key_Left, Qt.Key_Right) else None,
                    )
        elif event.text() == "?":
            self.help()
        elif event.text() and event.text().isprintable():
            self.entry.setFocus()
            if self.editing is not None:
                self.entry.selectAll()
            self.entry.insert(event.text())
        else:
            return False
        return True

    def navigate(self, key, shift):
        row = self.tree.indexOfTopLevelItem(self.tree.currentItem())
        last = self.tree.topLevelItemCount() - 1
        if not self.selected():
            row = 0 if key == Qt.Key_Down else last
        else:
            row = min(last, max(0, row + (1 if key == Qt.Key_Down else -1)))
        self.select_row(row, shift)

    def select_row(self, row, shift):
        item = self.tree.topLevelItem(row)
        if item is None:
            return
        if shift and self.selected():
            anchor = getattr(self, "anchor", None)
            if anchor is None or anchor >= self.tree.topLevelItemCount():
                anchor = self.tree.indexOfTopLevelItem(self.tree.currentItem())
            self.tree.blockSignals(True)
            self.tree.setCurrentItem(item, 1, QItemSelectionModel.NoUpdate)
            for i in range(self.tree.topLevelItemCount()):
                self.tree.topLevelItem(i).setSelected(min(anchor, row) <= i <= max(anchor, row))
            self.tree.blockSignals(False)
            self.selection()
        else:
            self.anchor = row
            self.tree.setCurrentItem(
                item, 1, QItemSelectionModel.ClearAndSelect | QItemSelectionModel.Rows
            )
        self.tree.scrollToItem(item)

    def help(self):
        QMessageBox.information(
            self,
            "Keyboard shortcuts",
            "Enter   Add at top / edit selected task\nShift+Enter   Add next\n"
            "Home / End   Move or add at top / bottom\n"
            "0–9 / ↑ ↓   Select a task (Shift extends selection)\n"
            "← →   Move selected task\nDelete / Backspace   Remove selection\n"
            "Type   Filter or edit selection\nEsc   Cancel, clear selection or hide\n"
            "?   Show this help",
        )
