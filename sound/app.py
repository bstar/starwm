"""Playtronics headphone manager."""

import argparse
import copy
import json
import math
import os
import sys
from pathlib import Path

import audio
from controls import Number, Picker
from PySide6.QtCore import QPointF, QRectF, Qt, QTimer
from PySide6.QtGui import QColor, QFont, QPainter, QPainterPath, QPen
from PySide6.QtNetwork import QLocalServer, QLocalSocket
from PySide6.QtWidgets import (
    QApplication,
    QFrame,
    QHBoxLayout,
    QInputDialog,
    QLabel,
    QMessageBox,
    QPushButton,
    QSlider,
    QVBoxLayout,
    QWidget,
)

INK = "#e6e9ed"
DIM = "#9ca9b5"
MINT = "#96e4cc"
PEACH = "#ffca93"
LILAC = "#c7b0ff"
COLORS = ["#88cfff", MINT, "#afdf96", PEACH, "#f79db2", LILAC, "#89dadd"]
CENTER = Qt.AlignmentFlag.AlignCenter


def label(text, color=DIM):
    w = QLabel(text)
    w.setStyleSheet(f"color:{color}")
    return w


def button(text, slot):
    b = QPushButton(text)
    b.clicked.connect(lambda: slot())
    return b


def row(layout, *items):
    h = QHBoxLayout()
    h.setSpacing(8)
    for item in items:
        if isinstance(item, int):
            h.addStretch(item)
        else:
            h.addWidget(item)
    layout.addLayout(h)
    return h


class Graph(QWidget):
    def __init__(self, editor):
        super().__init__()
        self.ed = editor
        self.drag = False
        self.setMinimumHeight(248)
        self.setMouseTracking(True)
        self.setToolTip(
            "Drag a point to tune frequency and gain. Scroll over a point to adjust Q. Double-click empty space to add a band."
        )

    def x(self, hz):
        return 48 + math.log10(hz / 20) / 3 * (self.width() - 78)

    def y(self, db):
        return 23 + (self.span - db) / (2 * self.span) * (self.height() - 58)

    def pos(self, b):
        return QPointF(self.x(b["hz"]), self.y(b["db"]))

    def at(self, pos):
        for i, b in reversed(list(enumerate(self.ed.profile["bands"]))):
            if (self.pos(b) - pos).manhattanLength() < 17:
                return i

    def paintEvent(self, event):
        bands = self.ed.profile["bands"]
        fs = [audio.coeff(b) for b in bands]
        curve = [audio.response(fs, 20 * 1000 ** (i / 450)) for i in range(451)]
        self.span = 24 if max(map(abs, curve + [b["db"] for b in bands])) > 12 else 12
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        p.setFont(QFont("DejaVu Sans Mono", 8))
        p.setPen(QPen(QColor("#353d44")))
        p.setBrush(QColor("#15181b"))
        p.drawRoundedRect(QRectF(self.rect()).adjusted(0.5, 0.5, -0.5, -0.5), 8, 8)
        for hz in (
            20,
            30,
            40,
            50,
            60,
            80,
            100,
            150,
            200,
            300,
            400,
            500,
            600,
            800,
            1000,
            1500,
            2000,
            3000,
            4000,
            5000,
            6000,
            8000,
            10000,
            15000,
            20000,
        ):
            x = self.x(hz)
            major = hz in (20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000)
            p.setPen(QColor("#30373e" if major else "#21262b"))
            p.drawLine(QPointF(x, 18), QPointF(x, self.y(-self.span)))
            if major:
                p.setPen(QColor(DIM))
                p.drawText(
                    QRectF(x - 22, self.height() - 28, 44, 18),
                    CENTER,
                    str(hz) if hz < 1000 else f"{hz // 1000}k",
                )
        for i in range(-4, 5):
            db = i * self.span // 4
            y = self.y(db)
            p.setPen(QColor("#495660" if i == 0 else "#292f34"))
            p.drawLine(QPointF(45, y), QPointF(self.width() - 22, y))
            p.setPen(QColor(DIM))
            p.drawText(QRectF(5, y - 10, 34, 20), CENTER, f"{db:+d}" if db else "0")
        path = QPainterPath()
        for i, g in enumerate(curve):
            (path.moveTo if not i else path.lineTo)(
                self.x(20 * 1000 ** (i / 450)),
                self.y(min(self.span, max(-self.span, g))),
            )
        col = QColor(self.ed.accent)
        p.strokePath(path, QPen(col, 2))
        path.lineTo(self.x(20000), self.y(0))
        path.lineTo(self.x(20), self.y(0))
        col.setAlpha(32)
        p.fillPath(path, col)
        for i, b in enumerate(bands):
            point = self.pos(b)
            color = QColor(COLORS[i % len(COLORS)] if b["on"] else "#77818b")
            p.setPen(QPen(color, 1.5))
            p.setBrush(Qt.BrushStyle.NoBrush)
            if i == self.ed.index:
                p.drawEllipse(point, 14, 14)
            p.setBrush(color if b["on"] else QColor("#15181b"))
            p.drawEllipse(point, 9, 9)
            p.setPen(QColor("#15181b" if b["on"] else INK))
            p.drawText(
                QRectF(point.x() - 11, point.y() - 10, 22, 20), CENTER, str(i + 1)
            )
        p.end()

    def mousePressEvent(self, e):
        i = self.at(e.position())
        if i is not None:
            self.ed.select(i)
            self.drag = True

    def mouseReleaseEvent(self, e):
        self.drag = False

    def value(self, pos):
        return 20 * 1000 ** max(
            0, min(1, (pos.x() - 48) / (self.width() - 78))
        ), self.span * (1 - 2 * (pos.y() - 23) / (self.height() - 58))

    def mouseMoveEvent(self, e):
        self.setCursor(
            Qt.CursorShape.SizeAllCursor
            if self.drag or self.at(e.position()) is not None
            else Qt.CursorShape.CrossCursor
        )
        if self.drag:
            hz, db = self.value(e.position())
            self.ed.set_band(hz=round(hz, 2), db=round(max(-24, min(24, db)), 2))

    def mouseDoubleClickEvent(self, e):
        if self.at(e.position()) is None:
            self.ed.add(*self.value(e.position()))

    def wheelEvent(self, e):
        i = self.at(e.position())
        if i is None:
            return
        self.ed.select(i)
        self.ed.set_band(
            q=round(self.ed.current["q"] * 1.1 ** (e.angleDelta().y() / 120), 2)
        )


class Editor(QWidget):
    def __init__(self, accent):
        super().__init__()
        self.accent = accent
        self.setWindowTitle("STAR/SOUND")
        self.resize(900, 548)
        self.data = audio.profiles()
        if not (audio.ROOT / "profiles.json").exists():
            audio.write(audio.ROOT / "profiles.json", json.dumps(self.data, indent=2))
        self.index = 0
        self.node = None
        self.loading = True
        self.dirty = False
        self.pending = QTimer(self, singleShot=True, interval=90)
        self.pending.timeout.connect(self.apply)
        v = QVBoxLayout(self)
        v.setContentsMargins(20, 16, 20, 12)
        v.setSpacing(14)
        self.output = Picker("Output", accent)
        self.output.setMinimumWidth(240)
        self.output.setMaximumWidth(330)
        self.bypass = button("Bypass", self.compare)
        self.bypass.setCheckable(True)
        self.power = button("Enable EQ", self.toggle)
        self.power.setObjectName("power")
        self.volume = QSlider(Qt.Orientation.Horizontal)
        self.volume.setRange(0, 100)
        self.volume.setFixedWidth(104)
        self.voltext = button("100%", self.mute)
        self.voltext.setFixedWidth(67)
        self.volume.actionTriggered.connect(
            lambda _: QTimer.singleShot(0, self.commit_volume)
        )
        self.volume.sliderReleased.connect(self.volume_changed)
        self.voltext.setToolTip("Mute or unmute the output")
        self.volume.valueChanged.connect(lambda n: self.voltext.setText(f"{n}%"))
        row(
            v,
            label("OUTPUT", accent),
            self.output,
            button("↻", self.refresh),
            1,
            self.volume,
            self.voltext,
            self.bypass,
            self.power,
        )
        self.output.activated.connect(self.route)
        self.output.setToolTip("Changing outputs returns to direct playback")
        self.names = Picker("Profile", LILAC)
        self.names.setMinimumWidth(186)
        self.names.activated.connect(self.choose)
        self.headroom = label("", MINT)
        row(
            v,
            label("PROFILE", LILAC),
            self.names,
            button("Save as…", self.duplicate),
            button("Delete", self.remove_profile),
            1,
            self.headroom,
        )
        self.graph = Graph(self)
        v.addWidget(self.graph, 1)
        self.number = Picker("Band", accent)
        self.number.activated.connect(self.select)
        self.kind = Picker("Filter type", MINT)
        self.kind.addItems(audio.KINDS.values())
        self.kind.activated.connect(lambda i: self.set_band(kind=list(audio.KINDS)[i]))
        self.enabled = button("On", lambda: self.set_band(on=not self.current["on"]))
        self.enabled.setFixedWidth(78)
        self.fields = {}
        for key, lo, hi, step, suffix in [
            ("hz", 20, 20000, 1, " Hz"),
            ("db", -24, 24, 0.25, " dB"),
            ("q", 0.1, 20, 0.05, ""),
            ("gain", -30, 0, 0.5, " dB"),
        ]:
            w = Number({"hz": "Frequency", "db": "Gain", "q": "Q", "gain": "Preamp"}[key], accent)
            w.setRange(lo, hi)
            w.setDecimals(2)
            w.setSingleStep(step)
            w.setSuffix(suffix)
            w.setKeyboardTracking(False)
            w.valueChanged.connect(lambda val, k=key: self.spin(k, val))
            self.fields[key] = w
        row(
            v,
            self.number,
            self.enabled,
            self.kind,
            self.fields["hz"],
            self.fields["db"],
            label("Q", MINT),
            self.fields["q"],
            1,
            button("+ Band", self.add),
            button("−", self.remove),
        )
        row(
            v,
            label("PREAMP", PEACH),
            self.fields["gain"],
            label("Auto headroom", MINT),
            1,
            label("Drag  /  frequency + gain      Scroll  /  Q"),
        )
        line = QFrame()
        line.setFixedHeight(1)
        line.setStyleSheet("background:#394048")
        v.addWidget(line)
        self.status = label("", INK)
        row(v, self.status, 1, label("PIPEWIRE    /    STEREO", accent))
        self.reload()
        self.poll()
        self.timer = QTimer(self, interval=3000)
        self.timer.timeout.connect(self.poll)
        self.timer.start()

    @property
    def profile(self):
        return self.data["items"][self.data["index"]]

    @property
    def current(self):
        return self.profile["bands"][self.index]

    def reload(self):
        self.names.clear()
        self.names.addItems([p["name"] for p in self.data["items"]])
        self.names.setCurrentIndex(self.data["index"])
        if not self.profile["bands"]:
            self.profile["bands"].append(audio.band())
        self.select(0)
        self.summary()

    def select(self, i):
        self.loading = True
        self.index = i
        self.number.clear()
        self.number.addItems(
            [f"Band {n + 1:02}" for n in range(len(self.profile["bands"]))]
        )
        self.number.setCurrentIndex(i)
        self.kind.setCurrentIndex(list(audio.KINDS).index(self.current["kind"]))
        self.enabled.setText("On" if self.current["on"] else "Bypass")
        self.enabled.setStyleSheet("color:" + (MINT if self.current["on"] else DIM))
        for k, w in self.fields.items():
            w.setValue(self.profile["gain"] if k == "gain" else self.current[k])
        self.fields["db"].setEnabled(
            self.current["kind"] in ("bell", "low_shelf", "high_shelf")
        )
        self.loading = False
        self.graph.update()

    def spin(self, key, value):
        if self.loading:
            return
        if key == "gain":
            self.profile[key] = value
            self.changed()
        else:
            self.set_band(**{key: value})

    def set_band(self, **values):
        self.profile["bands"][self.index] = audio.band(**(self.current | values))
        self.select(self.index)
        self.changed()

    def add(self, hz=1000, db=0):
        if len(self.profile["bands"]) >= audio.MAX:
            return
        self.profile["bands"].append(audio.band(hz, db))
        self.select(len(self.profile["bands"]) - 1)
        self.changed()

    def remove(self):
        self.profile["bands"].pop(self.index)
        if not self.profile["bands"]:
            self.profile["bands"].append(audio.band())
        self.select(max(0, self.index - 1))
        self.changed()

    def choose(self, i):
        self.data["index"] = i
        self.reload()
        self.changed()

    def duplicate(self):
        name, ok = QInputDialog.getText(self, "Save profile", "Headphone name")
        if not ok or not name.strip():
            return
        if name.strip().casefold() in [
            p["name"].casefold() for p in self.data["items"]
        ]:
            QMessageBox.warning(self, "Profile", "Choose a unique name.")
            return
        self.data["items"].append(copy.deepcopy(self.profile) | {"name": name.strip()})
        self.choose(len(self.data["items"]) - 1)

    def remove_profile(self):
        if (
            len(self.data["items"]) > 1
            and QMessageBox.question(
                self,
                "Delete profile",
                "Delete " + self.profile["name"] + " from STAR/SOUND?",
            )
            == QMessageBox.StandardButton.Yes
        ):
            self.data["items"].pop(self.data["index"])
            self.choose(0)

    def changed(self):
        self.dirty = True
        self.pending.start()

    def summary(self):
        params, gain = audio.controls(self.profile)
        self.headroom.setText(f"Effective preamp   {gain:+.1f} dB")
        return params

    def apply(self):
        self.pending.stop()
        audio.write(audio.ROOT / "profiles.json", json.dumps(self.data, indent=2))
        self.dirty = False
        params = self.summary()
        if self.node is not None and not self.bypass.isChecked():
            s = audio.sinks().get(audio.SINK)
            if s and s["properties"]["object.id"] == self.node:
                audio.update(self.node, params)
                audio.bypass_mark().unlink(missing_ok=True)

    def compare(self):
        # Keep preamp attenuation while comparing to avoid a loudness jump.
        if self.bypass.isChecked():
            sink = audio.sinks().get(audio.SINK)
            if not sink or sink["properties"]["object.id"] != self.node:
                self.refresh()
                return
            gain = audio.controls(self.profile)[1]
            audio.update(self.node, audio.controls({"gain": gain, "bands": []})[0])
            audio.write(audio.bypass_mark(), str(self.serial))
        else:
            self.apply()
        self.refresh()

    def closeEvent(self, event):
        if self.bypass.isChecked():
            self.bypass.setChecked(False)
            self.dirty = True
        if self.dirty:
            self.apply()
        event.accept()

    def poll(self):
        try:
            self.refresh()
        except (RuntimeError, OSError, TimeoutError):
            self.status.setText("PipeWire unavailable · reconnecting")
            self.power.setEnabled(False)
            self.bypass.setEnabled(False)

    def refresh(self):
        if not self.dirty and not self.bypass.isChecked():
            latest = audio.profiles()
            if latest != self.data:
                self.data = latest
                self.reload()
        if self.volume.isSliderDown() or self.output.view().isVisible():
            return
        sinks = audio.sinks()
        default = audio.default()
        eq = sinks.get(audio.SINK)
        self.node = eq["properties"]["object.id"] if eq else None
        self.serial = eq["properties"].get("object.serial") if eq else None
        target = self.data.get("target") if eq else default
        devices = {n: s["description"] for n, s in sinks.items() if n != audio.SINK}
        if getattr(self, "devices", None) != devices:
            self.devices = devices
            self.output.clear()
            for name, text in devices.items():
                self.output.addItem(text, name)
        self.output.setCurrentIndex(self.output.findData(target or ""))
        self.bypass.setEnabled(bool(eq))
        if not eq:
            self.bypass.setChecked(False)
        self.power.setText("Disable EQ" if eq else "Enable EQ")
        self.power.setEnabled(bool(devices))
        active = eq and default == audio.SINK and target in devices
        self.status.setText(
            "○   Bypassed · level matched"
            if active and self.bypass.isChecked()
            else "●   Processing default output"
            if active
            else "Output changed · disable EQ to reset routing"
            if eq
            else "○   Direct output   ·   EQ off"
        )
        self.status.setStyleSheet("color:" + (MINT if active else PEACH if eq else DIM))
        self.device = target if active else default
        dev = sinks.get(self.device)
        if dev:
            n = round(max(c["value"] for c in dev["volume"].values()) * 100 / 65536)
            self.volume.setValue(min(100, n))
            self.voltext.setText("Muted" if dev["mute"] else f"{n}%")

    def commit_volume(self):
        if not self.volume.isSliderDown():
            self.volume_changed()

    def volume_changed(self):
        audio.run("pactl", "set-sink-volume", self.device, f"{self.volume.value()}%")
        self.refresh()

    def mute(self):
        audio.run("pactl", "set-sink-mute", self.device, "toggle")
        self.refresh()

    def route(self, i):
        target = self.output.itemData(i)
        if self.node is not None:
            audio.disable(target)
        audio.run("pactl", "set-default-sink", target)
        self.refresh()

    def toggle(self):
        target = self.output.currentData()
        if self.node is not None:
            audio.disable(target)
        elif target:
            self.data["target"] = target
            self.apply()
            audio.enable(target, self.summary())
        self.refresh()


def style(app, accent):
    app.setStyle("Fusion")
    app.setStyleSheet(f"""
    QWidget {{background:#1e2124;color:{INK};font:13px 'DejaVu Sans';}}
    QLabel {{font:12px 'DejaVu Sans Mono';}}
    QPushButton,QLineEdit {{background:#252a2e;border:1px solid #394148;border-radius:5px;padding:6px 9px;min-height:18px;}}
    QPushButton:hover {{border-color:{accent};color:{accent};}}
    QPushButton:checked {{color:{PEACH};border-color:{PEACH};}}
    QPushButton:pressed {{background:#39434b;}}
    QPushButton#power {{color:{accent};font-weight:600;min-width:88px;}}
    QSlider::groove:horizontal {{background:#404950;height:4px;border-radius:2px;}}
    QSlider::sub-page:horizontal {{background:{accent};}}
    QSlider::handle:horizontal {{background:{INK};width:10px;margin:-3px 0;border-radius:5px;}}
    """)


def main():
    parser = argparse.ArgumentParser(
        prog="starsound", description="STAR/SOUND headphone profiles and system output"
    )
    parser.add_argument("--accent", default="84d6ff")
    parser.add_argument("--off", action="store_true", help="Restore direct playback")
    args = parser.parse_args()
    if args.off:
        if audio.SINK in audio.sinks():
            audio.disable(audio.profiles().get("target"))
        else:
            audio.remember(None)
        return
    app = QApplication(sys.argv[:1])
    app.setDesktopFileName("starsound")
    socket = str(Path(os.environ["XDG_RUNTIME_DIR"]) / "star-sound.sock")
    peer = QLocalSocket()
    peer.connectToServer(socket)
    if peer.waitForConnected(200):
        if os.getenv("WAYLAND_DISPLAY"):
            try:
                audio.run("starwm", "msg", "win", "focus", "starsound")
            except (RuntimeError, OSError):
                pass
        return
    QLocalServer.removeServer(socket)
    server = QLocalServer()
    if not server.listen(socket):
        raise RuntimeError(server.errorString())
    accent = QColor("#" + args.accent)
    accent = accent.name() if accent.isValid() else "#84d6ff"
    style(app, accent)

    def error(kind, value, tb):
        sys.__excepthook__(kind, value, tb)
        QMessageBox.warning(None, "STAR/SOUND", str(value)[:300])

    sys.excepthook = error
    win = Editor(accent)

    def show():
        if server.hasPendingConnections():
            server.nextPendingConnection().deleteLater()
        win.showNormal()
        win.raise_()
        win.activateWindow()

    server.newConnection.connect(show)
    win.show()
    return app.exec()


if __name__ == "__main__":
    sys.exit(main())
