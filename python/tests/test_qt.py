import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
os.environ.setdefault("PYNPUT_BACKEND", "dummy")

from PySide6.QtCore import Qt
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication, QSystemTrayIcon

from task_stack import settings, stack
from task_stack.qt.tray import Tray, counter
from task_stack.qt.window import StackWindow


class WindowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])
        cls.app.setQuitOnLastWindowClosed(False)

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        for module, names in [
            (stack, ["STACK_FILE", "HISTORY_FILE", "_TMP", "_HISTORY_TMP"]),
            (settings, ["SETTINGS_FILE", "_TMP"]),
        ]:
            for name in names:
                self.enterContext(
                    patch.object(module, name, Path(directory.name) / (module.__name__ + name))
                )
        self.w = StackWindow()
        self.tray = Tray(self.w, "Ctrl+Shift+T")
        self.addCleanup(self.w.deleteLater)
        self.addCleanup(self.w.close)
        self.w.present()
        self.app.processEvents()

    def add(self, text, key=Qt.Key_Return, modifier=Qt.NoModifier):
        QTest.keyClicks(self.w.entry, text)
        QTest.keyClick(self.w.entry, key, modifier)

    def test_tray(self):
        self.assertFalse(self.tray.done.isEnabled())
        self.add("First")
        self.add("Second")
        self.assertEqual(self.tray.toolTip(), "Second")
        self.w.close()
        self.tray.activated.emit(QSystemTrayIcon.Trigger)
        self.assertTrue(self.w.isVisible())
        self.tray.done.trigger()
        self.assertEqual(self.w.tree.topLevelItemCount(), 1)
        self.assertEqual(stack.deleted()[0].text, "Second")
        self.tray.done.trigger()
        self.assertFalse(self.tray.done.isEnabled())

    def test_edit_and_history(self):
        self.add("First")
        self.add("Last", Qt.Key_End)
        self.add("Next", Qt.Key_Return, Qt.ShiftModifier)
        self.assertEqual([t.text for t in stack.load()], ["First", "Next", "Last"])
        tree = self.w.tree
        QTest.keyClick(tree, Qt.Key_1)
        QTest.keyClick(tree, Qt.Key_Return)
        self.add("Edited")
        QTest.keyClicks(self.w.notes, "notes https://example.org")
        QTest.keyClick(self.w.notes, Qt.Key_Escape)
        QTest.keyClick(tree, Qt.Key_Left)
        self.assertEqual(stack.load()[0].text, "Edited")
        self.assertEqual(stack.load()[0].description, "notes https://example.org")
        QTest.keyClick(tree, Qt.Key_Down, Qt.ShiftModifier)
        self.assertEqual(self.w.selected(), {0, 1})
        QTest.keyClick(tree, Qt.Key_Delete)
        self.assertEqual([t.text for t in stack.load()], ["Last"])
        self.assertEqual(len(stack.deleted()), 2)
        self.assertEqual(self.w.notes.toPlainText(), "")

    def test_filter_and_group(self):
        for title in ("Alpha", "Beta", "Gamma"):
            self.add(title, Qt.Key_End)
        QTest.keyClicks(self.w.tree, "gm")
        self.assertEqual(self.w.tree.topLevelItemCount(), 1)
        QTest.keyClick(self.w.entry, Qt.Key_Down)
        self.assertEqual(self.w.selected(), {2})
        QTest.keyClick(self.w.tree, Qt.Key_Escape)
        self.w.select_row(0, False)
        self.w.select_row(1, True)
        self.w.move_tasks(1, 2)
        self.assertEqual([t.text for t in stack.load()], ["Gamma", "Alpha", "Beta"])

    def test_icons(self):
        for n in (0, 1, 6, 11, 99, 100):
            pix = counter(n, settings.Settings()).pixmap(32).toImage()
            self.assertEqual(pix.pixelColor(0, 0).alpha(), 0)
            self.assertEqual(pix.pixelColor(16, 16).alpha(), 255)

    def test_theme_reload(self):
        from task_stack.qt.theme import PlasmaTheme

        old = self.app.palette()
        self.addCleanup(self.app.setPalette, old)
        with patch.dict(
            os.environ,
            XDG_CURRENT_DESKTOP="KDE",
            XDG_CONFIG_HOME=str(settings.SETTINGS_FILE.parent),
        ):
            path = settings.SETTINGS_FILE.parent / "kdeglobals"
            path.write_text("[Colors:Window]\nBackgroundNormal=12,23,34\n")
            theme = PlasmaTheme(self.app)
            self.assertEqual(self.app.palette().window().color().name(), "#0c1722")
            path.write_text("[Colors:Window]\nBackgroundNormal=255,255,255\n")
            QTest.qWait(350)
            self.assertEqual(self.app.palette().window().color().name(), "#ffffff")
            theme.watcher.removePath(str(path))

    def test_window_geometry_and_shortcut_signal(self):
        self.w.resize(730, 420)
        self.w.close()
        self.assertEqual(settings.load().window.width, 730)
        self.w.requested.connect(self.w.present, Qt.QueuedConnection)
        self.w.requested.emit()
        self.app.processEvents()
        self.assertTrue(self.w.isVisible())
        self.assertGreaterEqual(self.w.tree.font().pointSizeF(), 11)
        self.assertGreaterEqual(self.w.grab().width(), 730)

    def test_preferences_save_and_reopen(self):
        from PySide6.QtCore import QTimer
        from PySide6.QtGui import QColor

        from task_stack.qt.preferences import Preferences

        self.add("Example")
        self.w.select_row(0, False)
        seen = []
        self.w.shortcut_changed.connect(lambda spec: seen.append(spec.pretty))

        def edit():
            dialog = self.app.activeModalWidget()
            dialog.hotkey.setText("ctrl+alt+k")
            dialog.auto.setChecked(False)
            dialog.point_size.setValue(16)
            dialog.start.setChecked(True)
            dialog.remember.setChecked(False)
            dialog.rows[0].set_color(QColor("#aa6633"))
            dialog.add_threshold()
            dialog.accept()
            if dialog.isVisible():
                dialog.reject()

        QTimer.singleShot(0, edit)
        QTimer.singleShot(
            1500, lambda: self.app.activeModalWidget() and self.app.activeModalWidget().reject()
        )
        next(a for a in self.tray.menu.actions() if a.text() == "Settings…").trigger()
        self.assertEqual(seen, ["Ctrl+Alt+k"])
        self.assertEqual(self.w.tree.font().pointSize(), 16)
        self.assertEqual(self.w.selected(), {0})
        self.assertEqual(self.tray.icon().pixmap(32).toImage().pixelColor(16, 5).name(), "#aa6633")
        self.w.persist()
        config = settings.load()
        self.assertTrue(config.show_on_start)
        self.assertIsNone(config.window)
        self.assertFalse(config.remember_geometry)
        dialog = Preferences(self.w, True)
        self.assertEqual(dialog.hotkey.text(), "ctrl+alt+k")
        self.assertEqual(len(dialog.rows), 4)
        self.assertEqual(dialog.point_size.value(), 16)
        dialog.reject()

    def test_preferences_invalid_cancel_and_io_error(self):
        from task_stack.qt.preferences import Preferences

        dialog = Preferences(self.w, True)
        dialog.hotkey.setText("ctrl+shift")
        dialog.accept()
        self.assertIn("missing", dialog.error.text())
        dialog.hotkey.setText("ctrl+alt+x")
        dialog.rows[1].count.setValue(1)
        dialog.accept()
        self.assertIn("different", dialog.error.text())
        dialog.remove_row(dialog.rows[1])
        with patch.object(settings, "_TMP", settings.SETTINGS_FILE.parent):
            dialog.accept()
        self.assertIn("Cannot save", dialog.error.text())
        dialog.reject()
        self.assertFalse(settings.SETTINGS_FILE.exists())

    def test_shortcut_replacement(self):
        from pynput import keyboard

        from task_stack import hotkey
        from task_stack.hotkey_listener import HotkeyListener

        fired = []
        listener = HotkeyListener(lambda: fired.append(True), hotkey.parse("a"))
        listener.set_shortcut(hotkey.parse("b"))
        listener._on_press(keyboard.KeyCode.from_char("a"))
        self.assertFalse(fired)
        listener._on_press(keyboard.KeyCode.from_char("b"))
        self.assertTrue(fired)

    def test_plasma_shortcut(self):
        from task_stack.hotkey import parse
        from task_stack.qt.plasma import PlasmaShortcut, key_code

        fired = []
        listener = PlasmaShortcut(lambda: fired.append(True))
        spec = parse("win+shift+t")
        self.assertEqual(key_code(spec), Qt.META.value | Qt.SHIFT.value | Qt.Key_T.value)
        with patch("task_stack.qt.plasma.call") as call:
            call.return_value = f"([{key_code(spec)}],)"
            listener.set_shortcut(spec)
            listener.set_shortcut(spec)
            self.assertEqual(call.call_count, 1)
            call.return_value = "([0],)"
            with self.assertRaises(ValueError):
                listener.set_shortcut(parse("ctrl+alt+k"))
            self.assertEqual(listener.code, key_code(spec))
        listener.pressed("other", "show", 0)
        listener.pressed("taskstack", "show", 0)
        self.assertEqual(fired, [True])

    def test_kwin_matches_own_window_only(self):
        from task_stack.qt.plasma import _window_match

        matches = [
            ("0_{other}", "Task Stack"),
            ("1_{close}", "Task Stack"),
            ("0_{different}", "Task Stack Settings"),
            ("0_{ours}", "Task Stack"),
        ]
        with patch(
            "task_stack.qt.plasma._kwin_query",
            side_effect=[
                matches,
                {"pid": {"data": 345}},
                {"pid": {"data": 678}},
            ],
        ) as query:
            self.assertEqual(_window_match("Task Stack", 678), "0_{ours}")
            self.assertEqual(query.call_count, 3)
        with patch("task_stack.qt.plasma._kwin_query", side_effect=FileNotFoundError):
            self.assertIsNone(_window_match("Task Stack", 678))

    def test_kwin_ignores_outdated_and_hidden_requests(self):
        from task_stack.qt.plasma import PlasmaActivation

        activation = PlasmaActivation(self.w)
        activation.schedule()
        activation.delay.stop()
        with (
            patch("task_stack.qt.plasma.QDBusConnection") as dbus,
            patch.object(self.w, "isActiveWindow", return_value=False),
        ):
            activation.activate(0, "0_{old}")
            self.w.hide()
            activation.activate(1, "0_{ours}")
            dbus.sessionBus.assert_not_called()
            self.w.show()
            activation.activate(1, "0_{ours}")
            call = dbus.sessionBus.return_value.asyncCall
            call.assert_called_once()
            self.assertEqual(call.call_args.args[0].arguments(), ["0_{ours}", ""])
