"""Exercise recovery on a private Sway host. Requires sway, foot and gtk-launch."""
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

BUILD = Path(os.environ.get("CARGO_TARGET_DIR", Path(__file__).resolve().parents[1] / "target")) / "release"
STAR = BUILD / "starwm"


def until(check):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(.08)
    raise AssertionError(f"timed out at line {check.__code__.co_firstlineno}")


def run(root):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith("STARWM_") and k not in {"DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK"}}
    env.update(XDG_RUNTIME_DIR=str(root), XDG_CONFIG_HOME=str(root / "config"),
               XDG_CACHE_HOME=str(root / "cache"), XDG_DATA_HOME=str(root / "data"),
               XDG_STATE_HOME=str(root / "state"), STARWM_PLAYTRONICS_CONFIG=str(root / "play.conf"),
               WLR_BACKENDS="headless", WLR_HEADLESS_OUTPUTS="2", WLR_RENDERER="pixman",
               STARWM_NOTIFICATIONS="0", LIBGL_ALWAYS_SOFTWARE="1", LD_LIBRARY_PATH=str(BUILD))
    (root / "host").write_text("xwayland disable\nseat seat0 fallback true\n")
    (root / "play.conf").write_text("session_apps = test-recovery:test-recovery\n")
    apps = root / "data/applications"
    apps.mkdir(parents=True)
    (apps / "test-recovery.desktop").write_text(
        "[Desktop Entry]\nName=Test\nType=Application\n"
        "Exec=foot --app-id=test-recovery --window-size-pixels=400x300 sleep 30\n")
    children = []

    def start(*args):
        child = sp.Popen(args, env=env)
        children.append(child)
        return child

    def call(*args):
        return sp.check_output([STAR, *args], env=env, timeout=10, text=True)

    def windows():
        return json.loads(call("win", "list", "--json"))

    try:
        start("sway", "-c", root / "host")
        env["WAYLAND_DISPLAY"] = until(lambda: next((p.name for p in root.glob("wayland-*") if p.is_socket()), None))
        call("scheme", "playtronics")
        wm = start(STAR, "wayland", "--all-outputs")
        sock = until(lambda: next(root.glob("starwm-*.sock"), None))
        env["STARWM_SOCKET"] = str(sock)
        env["WAYLAND_DISPLAY"] = sock.name.removeprefix("starwm-").removesuffix(".sock")
        for action in ("end", "suspend"):
            assert sp.run([STAR, "session", action], env=env, timeout=5).returncode != 0
        start("foot", "--app-id=test-recovery", "--window-size-pixels=400x300", "sleep", "30")
        until(lambda: windows() and windows()[0]["w"] > 0)
        call("win", "move", "A", "150,120")
        until(lambda: windows()[0]["x"] == 150)
        before = windows()[0]
        call("session", "save")
        checkpoint = root / "state/starwm/playtronics/session-saved"
        assert checkpoint.stat().st_mode & 0o777 == 0o600
        assert "sleep" not in checkpoint.read_text()
        call("win", "close", "A")
        until(lambda: not windows())
        call("session", "restore")
        keys = ("app", "workspace", "x", "y", "w", "h")
        until(lambda: len(ws := windows()) == 1 and all(ws[0][k] == before[k] for k in keys))
        for _ in range(5):
            call("restart")
        assert len(windows()) == 1
        maps = Path(f"/proc/{wm.pid}/maps").read_text().splitlines()
        assert len({line.split()[5] for line in maps if "/starwm-desk-" in line}) == 1
        print("PASS session recovery, private checkpoint, safe commands and library reuse")
    finally:
        for child in reversed(children):
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
