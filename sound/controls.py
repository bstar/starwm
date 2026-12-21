"""Playtronics precision controls. Keep Qt's editing, keyboard and popup behavior."""

from PySide6.QtCore import QPointF, QSize, Qt
from PySide6.QtGui import QColor, QPainter, QPen
from PySide6.QtWidgets import (
    QAbstractSpinBox, QComboBox, QDoubleSpinBox, QStyle, QStyledItemDelegate,
    QToolButton,
)

INK = "#e6e9ed"
DIM = "#a6b2bc"
LINE = "#394148"
FIELD = "#16191c"
HEIGHT = 34
STEP = 24


def tint(accent, amount):
    base, tone = QColor(FIELD), QColor(accent)
    return QColor(*(round(a + (b - a) * amount)
                    for a, b in zip(base.getRgb()[:3], tone.getRgb()[:3])))


def field(p, widget, accent, active):
    p.fillRect(widget.rect(), QColor(FIELD))
    p.setPen(QColor(accent if active else "#56636d" if widget.underMouse() else LINE))
    p.drawRect(widget.rect().adjusted(0, 0, -1, -1))


class Step(QToolButton):
    def __init__(self, owner, up):
        super().__init__(owner)
        self.up = up
        self.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.setAutoRepeat(True)
        self.setAutoRepeatDelay(380)
        self.setAutoRepeatInterval(75)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setAccessibleName(("Increase " if up else "Decrease ") + owner.accessibleName())
        self.clicked.connect(owner.stepUp if up else owner.stepDown)

    def paintEvent(self, event):
        p = QPainter(self)
        accent = self.parent().accent
        hot = self.underMouse() and self.isEnabled()
        p.fillRect(self.rect(), tint(accent, .24 if self.isDown() else .13 if hot else .045))
        p.fillRect(0, 0, 1, self.height(), QColor(LINE))
        color = QColor(accent if hot else INK if self.isEnabled() else "#59636d")
        x, y = self.width() // 2, self.height() // 2
        p.fillRect(x - 4, y - 1, 10, 2, color)
        if self.up:
            p.fillRect(x, y - 5, 2, 10, color)


class Number(QDoubleSpinBox):
    def __init__(self, name, accent):
        super().__init__()
        self.accent = accent
        self.setAccessibleName(name)
        self.setButtonSymbols(QAbstractSpinBox.ButtonSymbols.NoButtons)
        self.setFixedHeight(HEIGHT)
        self.setStyleSheet(f"""
            QDoubleSpinBox {{border:0; padding:0 {2 * STEP + 6}px 0 8px; background:transparent;}}
            QLineEdit {{border:0; padding:0; background:transparent; font:12px 'DejaVu Sans Mono';}}
            QLineEdit:disabled {{color:#69737c;}}
        """)
        self.down, self.up = Step(self, False), Step(self, True)
        self.valueChanged.connect(self.sync_steps)

    def sync_steps(self):
        self.down.setEnabled(self.value() > self.minimum())
        self.up.setEnabled(self.value() < self.maximum())

    def resizeEvent(self, event):
        super().resizeEvent(event)
        for i, button in enumerate((self.down, self.up)):
            button.setGeometry(self.width() - 1 - (2 - i) * STEP, 1, STEP, self.height() - 2)
        self.sync_steps()

    def paintEvent(self, event):
        field(QPainter(self), self, self.accent, self.hasFocus())


class Choices(QStyledItemDelegate):
    def sizeHint(self, option, index):
        return QSize(option.fontMetrics.horizontalAdvance(index.data()) + 42, 32)

    def paint(self, p, option, index):
        r = option.rect
        selected = option.state & QStyle.StateFlag.State_Selected
        active = index.row() == self.parent().currentIndex()
        accent = self.parent().accent
        p.save()
        p.fillRect(r, tint(accent, .13) if selected else QColor("#1e2124"))
        if active:
            p.fillRect(r.left(), r.top() + 6, 2, r.height() - 12, QColor(accent))
        p.setPen(QColor(accent if active else INK))
        p.setFont(option.font)
        text = option.fontMetrics.elidedText(index.data(), Qt.TextElideMode.ElideRight, r.width() - 22)
        p.drawText(r.adjusted(11, 0, -11, 0), Qt.AlignmentFlag.AlignVCenter, text)
        p.restore()


class Picker(QComboBox):
    def __init__(self, name, accent):
        super().__init__()
        self.accent = accent
        self.setAccessibleName(name)
        self.setFixedHeight(HEIGHT)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setStyleSheet("""
            QComboBox {border:0; padding:0 28px 0 8px; combobox-popup:0;}
            QComboBox QAbstractItemView {background:#1e2124; border:1px solid #465059;
                padding:3px; outline:0;}
        """)
        self.setItemDelegate(Choices(self))
        self.view().setMouseTracking(True)

    def paintEvent(self, event):
        p = QPainter(self)
        opened = self.view().isVisible()
        field(p, self, self.accent, self.hasFocus() or opened)
        x = self.width() - 31
        p.fillRect(x, 1, 30, self.height() - 2, tint(self.accent, .14 if self.underMouse() or opened else .055))
        p.fillRect(x, 1, 1, self.height() - 2, QColor(LINE))
        p.setPen(QColor(INK if self.isEnabled() else DIM))
        text = self.fontMetrics().elidedText(self.currentText(), Qt.TextElideMode.ElideRight, x - 16)
        p.drawText(9, 0, x - 16, self.height(), Qt.AlignmentFlag.AlignVCenter, text)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        p.setPen(QPen(QColor(self.accent if self.isEnabled() else DIM), 1.7))
        y, d = self.height() / 2, -2 if opened else 2
        p.drawPolyline([QPointF(x + 11, y - d), QPointF(x + 15, y + d), QPointF(x + 19, y - d)])
