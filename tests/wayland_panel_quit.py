"""Force quit a frozen panel in an isolated Wayland session."""
import json
import os
from pathlib import Path
import subprocess as sp
import signal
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

    def windows():
        return json.loads(call("status", "--json"))["windows"]

    try:
        start("sway", "-c", root / "host")
        env["WAYLAND_DISPLAY"] = until(lambda: next((p.name for p in root.glob("wayland-*") if p.is_socket()), None))
        call("scheme", "playtronics")
        start(STAR, "wayland", "--all-outputs")
        sock = until(lambda: next(root.glob("starwm-*.sock"), None))
        env["STARWM_SOCKET"] = str(sock)
        env["WAYLAND_DISPLAY"] = sock.name.removeprefix("starwm-").removesuffix(".sock")
        start("foot", "--app-id=unrelated", "sleep", "45")
        sibling = children[-1]
        until(lambda: any(w["app"] == "unrelated" for w in windows()))
        call("msg", "dock", "probe", "right", "--size", "350", "--run",
             "foot --app-id=starwm.dock.probe sleep 30")
        def panel():
            return next((w for w in windows() if w["docked"] == "probe"), None)
        first = until(panel)
        assert first["pid"] > 1 and first["pid"] != sibling.pid
        os.kill(first["pid"], signal.SIGSTOP)
        try:
            call("msg", "dock", "kill", "R")
            until(lambda: not panel())
        finally:
            if (remaining := panel()) and remaining["pid"] == first["pid"]:
                os.kill(first["pid"], signal.SIGCONT)
        assert "not running" in call("msg", "dock", "list")
        call("msg", "dock", "toggle", "probe")
        second = until(panel)
        assert second["pid"] != first["pid"]
        os.kill(second["pid"], signal.SIGKILL)
        until(lambda: not panel())
        call("msg", "dock", "toggle", "probe")
        assert until(panel)["pid"] != second["pid"]
        call("msg", "dock", "kill", "probe")
        until(lambda: not panel())
        assert sibling.poll() is None
        print("Frozen panel removed, pin relaunched and sibling unaffected")
    finally:
        for child in reversed(children):
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
