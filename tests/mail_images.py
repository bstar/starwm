"""Real WebKit image rendering against a loopback-only HTTPS fixture.

Run on an isolated Wayland display. Does not access a mailbox or send requests
to third-party servers. The generated certificate is scoped to this test view.
"""
import base64
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
from pathlib import Path
import ssl
import subprocess
import tempfile
import threading

import cairo
from mail_panel import Fixture, MockWorker, panel
from panel import Gio, GLib, Gtk, WebKit


def square(color):
    surface = cairo.ImageSurface(cairo.FORMAT_RGB24, 36, 36)
    ctx = cairo.Context(surface)
    ctx.set_source_rgb(*(c / 255 for c in color))
    ctx.paint()
    buf = BytesIO()
    surface.write_to_png(buf)
    return buf.getvalue()


COLORS = {"inline": (193, 61, 157), "remote": (10, 227, 123), "responsive": (229, 94, 4),
          "lazy": (32, 75, 210), "background": (142, 57, 232)}
requests = []


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        key = self.path[1:]
        requests.append((key, self.headers.get("Referer")))
        if key not in COLORS:
            self.send_error(404)
            return
        data = square(COLORS[key])
        self.send_response(200)
        self.send_header("Content-Type", "image/png")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def check(root, port, certificate):
    host = f"127.0.0.1:{port}"
    html = f"""
        <img src="cid:demo%40local">
        <img src="https://{host}/remote">
        <picture><source srcset="//{host}/responsive 1x"><img alt="responsive"></picture>
        <img data-src="http://{host}/lazy">
        <div style="width:36px;height:36px;background-image:url(https://{host}/background)"></div>
        <img width="1" height="1" src="https://{host}/pixel">
        <script src="https://{host}/script"></script>
    """
    image = "data:image/png;base64," + base64.b64encode(square(COLORS["inline"])).decode()

    class Images(Fixture):
        def read(self, mid):
            message = super().read(mid)
            message["body"].update(html=html, images={"demo@local": image})
            return message

    worker = MockWorker()
    worker.account = Images(root)
    app = panel.Panel(worker)
    app.view.get_context().allow_tls_certificate_for_host(
        Gio.TlsCertificate.new_from_file(str(certificate)), "127.0.0.1")
    state = []

    def snapshot():
        app.view.get_snapshot(WebKit.SnapshotRegion.VISIBLE, WebKit.SnapshotOptions.NONE,
                              None, inspect)
        return False

    def inspect(view, task):
        surface = view.get_snapshot_finish(task)
        pixels = bytes(surface.get_data())
        visible = {k for k, rgb in COLORS.items() if pixels.count(bytes(reversed(rgb)) + b'\xff') > 600}
        state.append(visible)
        if len(state) == 1:
            app.view.evaluate_javascript("document.querySelector('[data-action=images]').click()",
                                         -1, panel.WORLD, None, None, None)
            GLib.timeout_add(500, snapshot)
        else:
            Gtk.main_quit()

    def open_message():
        app.view.evaluate_javascript("document.querySelector('.letter').click()",
                                     -1, panel.WORLD, None, None, None)
        GLib.timeout_add(1300, snapshot)
        return False

    GLib.timeout_add(800, open_message)
    GLib.timeout_add_seconds(8, Gtk.main_quit)
    Gtk.main()
    assert state == [set(COLORS), {"inline"}], (state, requests)
    assert {key for key, _ in requests} == set(COLORS) - {"inline"}, requests
    assert all(ref is None for _, ref in requests)
    print("WebKit rendered inline, HTTPS, responsive, lazy and background images. Hide images kept only inline artwork.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        cert, key = root / "cert.pem", root / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-noenc",
                        "-keyout", key, "-out", cert, "-days", "1", "-subj", "/CN=127.0.0.1",
                        "-addext", "subjectAltName=IP:127.0.0.1"], check=True, stderr=subprocess.DEVNULL)
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(cert, key)
        with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
            server.socket = ctx.wrap_socket(server.socket, server_side=True)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                check(root, server.server_port, cert)
            finally:
                server.shutdown()
