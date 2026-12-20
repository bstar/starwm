"""Single-monitor ScreenCast backend. Launched with private pipes by STAR/WM."""
import json
import os
import secrets
import signal
import struct
import subprocess
import sys
import time
from pathlib import Path

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gst", "1.0")
from gi.repository import Gio, GLib, Gst, Gtk

signal.signal(signal.SIGPIPE, signal.SIG_DFL)
Gst.init(None)
V = GLib.Variant
BUS = Gio.bus_get_sync(Gio.BusType.SESSION)
NAME = "org.freedesktop.impl.portal.desktop.starwm"
FRONT = "org.freedesktop.portal.Desktop"
BASE = "org.freedesktop.impl.portal."
ROOT = "/org/freedesktop/portal/desktop"
sessions = {}
active = None


def interface(name):
    path = Path("/usr/share/dbus-1/interfaces") / (BASE + name + ".xml")
    return Gio.DBusNodeInfo.new_for_xml(path.read_text()).interfaces[0]


def command(text):
    print(text, flush=True)
    header = sys.stdin.buffer.read(4)
    if len(header) != 4:
        raise SystemExit
    return sys.stdin.buffer.read(struct.unpack("<I", header)[0])


def owner():
    return BUS.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus",
                         "org.freedesktop.DBus", "GetNameOwner", V("(s)", (FRONT,)),
                         None, Gio.DBusCallFlags.NONE, 1000, None).unpack()[0]


def reply(call, code, **values):
    call.return_value(V("(ua{sv})", (code, values)))


def version(*args):
    return V("u", 1)


class Session:
    def __init__(self, path, sender, app):
        self.path, self.sender, self.app = path, sender, app
        self.session = BUS.register_object(path, interface("Session"), self.close, version, None)
        self.request = self.pending = self.dialog = self.pipeline = self.timer = None
        self.cursor = None

    def close(self, conn, sender, path, iface, method, params, call):
        if sender != self.sender:
            call.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Wrong sender")
            return
        call.return_value(None)
        self.stop(iface.endswith(".Request"))

    def finish(self, code, **values):
        if self.request:
            BUS.unregister_object(self.request)
            self.request = None
        if self.pending:
            reply(self.pending, code, **values)
            self.pending = None

    def stop(self, notify=True):
        global active
        if not sessions.pop(self.path, None):
            return
        if self.timer:
            GLib.source_remove(self.timer)
        if self.dialog:
            self.dialog.destroy()
        if self.pipeline:
            self.pipeline.set_state(Gst.State.NULL)
        self.finish(1)
        if active is self:
            active = None
            command("stop")
        if notify:
            BUS.emit_signal(self.sender, self.path, BASE + "Session", "Closed", None)
        BUS.unregister_object(self.session)

    def prompt(self, handle, call):
        global active
        active = self
        self.pending = call
        self.request = BUS.register_object(handle, interface("Request"), self.close, None, None)
        names = command("list").decode().splitlines()
        if not names:
            self.stop()
            return
        dialog = self.dialog = Gtk.Dialog(title="STAR/WM • Share a display")
        dialog.set_border_width(18)
        dialog.add_button("Cancel", Gtk.ResponseType.CANCEL)
        dialog.add_button("Share", Gtk.ResponseType.OK)
        dialog.set_default_response(Gtk.ResponseType.CANCEL)
        box = dialog.get_content_area()
        box.set_spacing(14)
        box.add(Gtk.Label(label=(self.app or "An application") + " wants to see everything on this display."))
        picker = Gtk.ComboBoxText()
        for name in names:
            picker.append_text(name)
        picker.set_active(0)
        box.add(picker)
        dialog.connect("response", lambda _, response: self.choose(response, picker))
        dialog.show_all()

    def choose(self, response, picker):
        if response != Gtk.ResponseType.OK:
            self.stop()
            return
        self.index = picker.get_active()
        name = picker.get_active_text()
        self.dialog.destroy()
        self.dialog = Gtk.Dialog(title="STAR/WM • Screen sharing")
        self.dialog.add_button("Stop sharing " + name, Gtk.ResponseType.CLOSE)
        self.dialog.connect("response", lambda *_: self.stop())
        self.dialog.show_all()
        self.node = "starwm-" + secrets.token_hex(12)
        self.deadline = time.monotonic() + 5
        self.timer = GLib.timeout_add(50, self.tick)

    def start(self, width, height):
        self.size = (width, height)
        # Give pipewiresink fixed upstream caps before its first query.
        # Identical input and output formats let videoconvert pass through.
        caps = f"video/x-raw,format=RGBA,width={width},height={height},framerate=20/1"
        self.pipeline = Gst.parse_launch(
            "appsrc name=source is-live=true do-timestamp=true format=time "
            "max-buffers=1 leaky-type=downstream "
            f"caps={caps} ! videoconvert ! {caps} "
            "! pipewiresink mode=provide sync=false "
            f"stream-properties=props,node.name={self.node},media.class=Video/Source,media.role=Screen")
        self.source = self.pipeline.get_by_name("source")
        self.pipeline.set_state(Gst.State.PLAYING)

    def tick(self):
        try:
            data = command(f"{self.index} {int(self.cursor)}")
            if not data:
                raise ValueError("output no longer available")
            if len(data) > 1:
                size = struct.unpack_from("<II", data)
                if self.pipeline is None:
                    self.start(*size)
                if size != self.size or len(data) != 8 + 4 * size[0] * size[1]:
                    raise ValueError("display changed")
                self.frame = Gst.Buffer.new_wrapped(data[8:])
            if self.pipeline.get_bus().pop_filtered(Gst.MessageType.ERROR | Gst.MessageType.EOS):
                raise RuntimeError("PipeWire stream ended")
            if self.source.emit("push-buffer", self.frame.copy()) != Gst.FlowReturn.OK:
                raise RuntimeError("PipeWire rejected frame")
            if self.pending:
                nodes = json.loads(subprocess.check_output(["/usr/bin/pw-dump"], timeout=2))
                for node in nodes:
                    props = (node.get("info") or {}).get("props", {})
                    if props.get("node.name") == self.node and node["type"] == "PipeWire:Interface:Node":
                        self.finish(0, streams=V("a(ua{sv})", [(node["id"], {"source_type": V("u", 1)})]))
                        break
                if self.pending and time.monotonic() > self.deadline:
                    raise TimeoutError("no PipeWire node")
            return True
        except Exception as error:
            print("starwm screen share:", error, file=sys.stderr)
            self.timer = None
            self.stop()
            return False


def method(conn, sender, path, iface, name, params, call):
    handle, path, app, *rest = params.unpack()
    options = rest[-1]
    try:
        if sender != owner():
            reply(call, 2)
            return
        if name == "CreateSession" and path not in sessions:
            sessions[path] = Session(path, sender, app)
            reply(call, 0, session_id=V("s", path.split("/")[-1]))
            return
        session = sessions.get(path)
        if not session or session.sender != sender or session.app != app:
            reply(call, 2)
            return
        if name == "SelectSources" and session.cursor is None:
            mode = options.get("cursor_mode", 1)
            if options.get("types", 1) & 1 and mode in (1, 2):
                session.cursor = mode == 2
                reply(call, 0)
                return
        if name == "Start" and session.cursor is not None and active is None:
            session.prompt(handle, call)
            return
        reply(call, 2)
    except Exception as error:
        print("starwm portal:", error, file=sys.stderr)
        if active and active.pending is call:
            active.stop()
        else:
            reply(call, 2)


def lost(*args):
    for session in list(sessions.values()):
        session.stop(False)


def prop(conn, sender, path, iface, name):
    return V("u", {"AvailableSourceTypes": 1, "AvailableCursorModes": 3, "version": 3}[name])


BUS.register_object(ROOT, interface("ScreenCast"), method, prop, None)
Gio.bus_watch_name_on_connection(BUS, FRONT, Gio.BusNameWatcherFlags.NONE, None, lost)
Gio.bus_own_name_on_connection(BUS, NAME, Gio.BusNameOwnerFlags.DO_NOT_QUEUE, None, lambda *_: Gtk.main_quit())
GLib.io_add_watch(0, GLib.IOCondition.HUP | GLib.IOCondition.ERR, lambda *_: Gtk.main_quit())
Gtk.main()
