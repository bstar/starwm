"""Drag a real window in a private Sway seat. No physical input devices."""
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from wayland_session import BUILD, STAR, until


def run(root):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith("STARWM_") and k not in {"DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK"}}
    env.update(XDG_RUNTIME_DIR=str(root), XDG_CONFIG_HOME=str(root / "config"),
               XDG_CACHE_HOME=str(root / "cache"), XDG_DATA_HOME=str(root / "data"),
               XDG_STATE_HOME=str(root / "state"), STARWM_PLAYTRONICS_CONFIG=str(root / "play.conf"),
               WLR_BACKENDS="headless", WLR_HEADLESS_OUTPUTS="1", WLR_RENDERER="pixman",
               STARWM_NOTIFICATIONS="0", LIBGL_ALWAYS_SOFTWARE="1", LD_LIBRARY_PATH=str(BUILD))
    (root / "host").write_text("xwayland disable\nseat seat0 fallback true\ndefault_border none\noutput HEADLESS-1 mode 1280x800\n")
    (root / "play.conf").write_text("palette = midnight\n")
    children = []

    def start(*args):
        children.append(sp.Popen(args, env=env))

    def call(*args):
        return sp.check_output([STAR, *args], env=env, timeout=5, text=True)

    def window():
        return next(iter(json.loads(call("win", "list", "--json"))), {})

    def pointer(action, *args):
        result = sp.check_output(["swaymsg", "-s", str(host_socket), "-r", "seat", "seat0",
                                  "cursor", action, *map(str, args)], env=env, timeout=5)
        assert json.loads(result)[0]["success"]
        time.sleep(.14)

    try:
        start("sway", "-c", root / "host")
        env["WAYLAND_DISPLAY"] = until(lambda: next((p.name for p in root.glob("wayland-*") if p.is_socket()), None))
        host_socket = until(lambda: next(root.glob("sway-ipc*.sock"), None))
        call("scheme", "playtronics")
        start(STAR, "wayland", "--all-outputs")
        sock = until(lambda: next(root.glob("starwm-*.sock"), None))
        env["STARWM_SOCKET"] = str(sock)
        env["WAYLAND_DISPLAY"] = sock.name.removeprefix("starwm-").removesuffix(".sock")
        start("foot", "--app-id=test-edges", "--window-size-pixels=400x300", "sleep", "30")
        until(lambda: window().get("w", 0) > 0)
        call("win", "move", "A", "180,180")
        until(lambda: window()["x"] == 180)
        time.sleep(.35)
        before = window()
        bottom = before["y"] + before["h"]
        pointer("set", 340, 176)
        pointer("press", "button1")
        pointer("set", 340, 2)
        during = window()
        pointer("release", "button1")
        after = window()
        print("top resize", [(w["x"], w["y"], w["w"], w["h"]) for w in (before, during, after)], flush=True)
        if before["h"] == during["h"] == after["h"]:
            seats = json.loads(sp.check_output(
                ["swaymsg", "-s", str(host_socket), "-rt", "get_seats"], env=env, timeout=5))
            # wl_seat.capability.pointer is bit 0. Sway can accept cursor
            # commands even when it has no pointer to deliver them through.
            if any(seat["name"] == "seat0" and not (seat["capabilities"] & 1) for seat in seats):
                print("SKIP: private Sway seat has no pointer for the resize drag", file=sys.stderr)
                raise SystemExit(77)
        assert after["y"] == 73 and after["h"] > before["h"]
        assert after["y"] + after["h"] == bottom
    finally:
        for child in reversed(children):
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
