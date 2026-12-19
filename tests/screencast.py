"""Interactive portal smoke test. Discard three frames without storing pixels."""
import gi
gi.require_version("Gst", "1.0")

from gi.repository import Gio, GLib, Gst

BUS = Gio.bus_get_sync(Gio.BusType.SESSION)
DEST = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
CAST = "org.freedesktop.portal.ScreenCast"
V = GLib.Variant


def request(name, signature, *args):
    loop = GLib.MainLoop()
    response = []

    def receive(conn, sender, path, iface, member, parameters):
        if path == handle:
            response.append(parameters.unpack())
            loop.quit()

    sub = BUS.signal_subscribe(DEST, "org.freedesktop.portal.Request", "Response", None,
                               None, Gio.DBusSignalFlags.NONE, receive)
    try:
        handle, = BUS.call_sync(DEST, PATH, CAST, name, V(signature, args),
                                None, Gio.DBusCallFlags.NONE, 5000, None).unpack()
        timer = GLib.timeout_source_new_seconds(45)
        timer.set_callback(lambda *_: loop.quit())
        timer.attach(None)
        loop.run()
        timer.destroy()
        if not response:
            raise TimeoutError(name)
        status, data = response[0]
        if status:
            raise RuntimeError(f"{name} returned {status}")
        return data
    finally:
        BUS.signal_unsubscribe(sub)


def main():
    session = request("CreateSession", "(a{sv})", {"session_handle_token": V("s", "starwm_test")})["session_handle"]
    try:
        request("SelectSources", "(oa{sv})", session, {"types": V("u", 1), "cursor_mode": V("u", 2)})
        streams = request("Start", "(osa{sv})", session, "", {})["streams"]
        if len(streams) != 1:
            raise RuntimeError("Expected one monitor")
        node, _ = streams[0]
        reply, fds = BUS.call_with_unix_fd_list_sync(
            DEST, PATH, CAST, "OpenPipeWireRemote", V("(oa{sv})", (session, {})),
            None, Gio.DBusCallFlags.NONE, 5000, None, None)
        fd = fds.get(reply.unpack()[0])
        Gst.init(None)
        pipeline = Gst.parse_launch(
            f"pipewiresrc fd={fd} path={node} num-buffers=3 ! video/x-raw ! fakesink")
        try:
            pipeline.set_state(Gst.State.PLAYING)
            event = pipeline.get_bus().timed_pop_filtered(10 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
            if not event:
                raise TimeoutError("No frames")
            if event.type == Gst.MessageType.ERROR:
                raise RuntimeError(event.parse_error())
            print("PASS: received three frames through the portal remote")
        finally:
            pipeline.set_state(Gst.State.NULL)
    finally:
        BUS.call_sync(DEST, session, "org.freedesktop.portal.Session", "Close", None,
                      None, Gio.DBusCallFlags.NONE, 5000, None)


if __name__ == "__main__":
    main()
