"""Check the STAR/PORT profile on a private display larger than full HD."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

from wayland_outputs import BUILD, STAR, until


def run(root):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("STARWM_", "WAYLAND_", "SWAY", "NIRI", "HYPR"))
           and k != "DISPLAY"}
    env.update(XDG_RUNTIME_DIR=str(root), HOME=str(root), XDG_CONFIG_HOME=str(root/"config"),
               XDG_STATE_HOME=str(root/"state"), XDG_DATA_HOME=str(root/"data"),
               XDG_CACHE_HOME=str(root/"cache"), DBUS_SESSION_BUS_ADDRESS=f"unix:path={root}/none",
               WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_HEADLESS_OUTPUTS="1",
               LD_LIBRARY_PATH=f"{BUILD}:{BUILD/'deps'}")
    config = root/"sway.conf"
    config.write_text("xwayland disable\ndefault_border none\noutput HEADLESS-1 mode 3200x1900\n")
    children = []

    def start(*args):
        child = subprocess.Popen(args, env=env)
        children.append(child)
        return child

    def call(*args):
        return subprocess.check_output(args, env=env, timeout=5)

    def status():
        return json.loads(call(STAR, "status", "--json"))

    try:
        start("sway", "-c", config)
        env["SWAYSOCK"] = str(until(lambda: next(root.glob("sway-ipc*.sock"), None)))
        env["WAYLAND_DISPLAY"] = until(lambda: next(
            (p.name for p in root.glob("wayland-*") if p.is_socket()), None))
        # Host preferences and existing workspaces must be ignored and preserved.
        saved = root/"state/starwm/playtronics/workspace-themes"
        saved.parent.mkdir(parents=True)
        original = "0\nwin7 - floating Survey\n"
        saved.write_text(original)
        viewer = start(STAR, "wayland", "--port", "--", "foot", "sleep", "90")
        sock = until(lambda: next(root.glob("starport-wayland-*.sock"), None))
        env["STARWM_SOCKET"] = str(sock)
        until(lambda: status()["windows"])
        screen, = status()["outputs"]
        assert screen["rect"] == [0, 0, 1920, 1080], screen
        assert screen["desktop"] == "playtronics", screen
        call("swaymsg", '[app_id="starport.desktop"] resize set 1600 900')
        until(lambda: status()["outputs"][0]["rect"] == [0, 0, 1600, 900])
        call(STAR, "ws", "2")
        until(lambda: status()["outputs"][0]["workspace"] == 2)
        call("swaymsg", '[app_id="starport.desktop"] kill')
        assert viewer.wait(timeout=5) == 0
        assert not sock.exists() and saved.read_text() == original
        print("Playtronics full HD, resize, workspace isolation and shutdown passed.")
    finally:
        for child in reversed(children):
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="port-display-") as directory:
        run(Path(directory))
