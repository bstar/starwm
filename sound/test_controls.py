"""Test the editor without opening a display or contacting PipeWire."""

import os
import unittest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PySide6.QtCore import QPoint, Qt
from PySide6.QtTest import QTest

import app
from controls import Number, Picker


class Controls(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.qt = app.QApplication.instance() or app.QApplication([])
        app.style(cls.qt, "#ffa3b7")

    def test_step_targets_limits_and_keyboard(self):
        field = Number("Gain", "#ffa3b7")
        field.setRange(-24, 24)
        field.setSuffix(" dB")
        field.setSingleStep(.25)
        field.show()
        self.addCleanup(field.close)
        self.qt.processEvents()
        self.assertFalse(field.lineEdit().geometry().intersects(field.down.geometry()))
        self.assertFalse(field.up.geometry().intersects(field.down.geometry()))
        QTest.mouseClick(field.up, Qt.MouseButton.LeftButton)
        self.assertEqual(field.value(), .25)
        QTest.mouseClick(field.down, Qt.MouseButton.LeftButton)
        self.assertEqual(field.value(), 0)
        field.setValue(-24)
        self.assertFalse(field.down.isEnabled())
        QTest.keyClick(field, Qt.Key.Key_Up)
        self.assertEqual(field.value(), -23.75)
        self.assertTrue(field.down.isEnabled())
        field.setValue(24)
        self.assertFalse(field.up.isEnabled())

    def test_picker_opens_and_accepts_keyboard_selection(self):
        box = Picker("Filter type", "#96e4cc")
        box.addItems(["Bell", "High shelf"])
        box.show()
        self.addCleanup(box.close)
        self.qt.processEvents()
        QTest.mouseClick(box, Qt.MouseButton.LeftButton,
                         pos=box.rect().topRight() + QPoint(-14, 16))
        self.assertTrue(box.view().isVisible())
        QTest.keyClick(box.view(), Qt.Key.Key_Down)
        QTest.keyClick(box.view(), Qt.Key.Key_Return)
        self.assertEqual(box.currentText(), "High shelf")
