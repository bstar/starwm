"""Exercise the built desktop under a private headless Sway display.

Run after cargo build --workspace. Requires sway, swaymsg, foot, Mesa, cc, pkg-config, wayland-scanner,
wayland-client headers and wayland-protocols.
"""
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
BUILD = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / os.environ.get("STARWM_TEST_PROFILE", "debug")
STAR = BUILD / "starwm"
DOCK_HEIGHT = 42  # Floating dock plus its two 4px gaps, or the full footer.


def until(check, timeout=10):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = check()
        if result:
            return result
        time.sleep(0.08)
    raise AssertionError(f"timed out on {check.__code__.co_firstlineno}")


def host_windows(tree):
    return int(tree.get("app_id") == "starwm") + sum(
        host_windows(child) for key in ("nodes", "floating_nodes") for child in tree.get(key, [])
    )


def run(directory):
    env = dict(os.environ)
    for key in list(env):
        if key in ("SWAYSOCK", "DISPLAY", "WAYLAND_SOCKET", "WAYLAND_DISPLAY", "NIRI_SOCKET") or key.startswith("STARWM_"):
            del env[key]
    env.update(
        HOME=str(directory), DBUS_SESSION_BUS_ADDRESS=f"unix:path={directory}/none",
        STARWM_SCREENSHOT_DIR=str(directory / "shots"),
        XDG_RUNTIME_DIR=str(directory), XDG_CONFIG_HOME=str(directory / "config"),
        XDG_STATE_HOME=str(directory / "state"), XDG_DATA_HOME=str(directory / "data"),
        XDG_CACHE_HOME=str(directory / "cache"), LIBGL_ALWAYS_SOFTWARE="1",
        LD_LIBRARY_PATH=os.pathsep.join(filter(None, (
            str(BUILD), str(BUILD / "deps"), env.get("LD_LIBRARY_PATH")))), WLR_BACKENDS="headless",
        WLR_HEADLESS_OUTPUTS="2", WLR_RENDERER="pixman", STARWM_WL_EXIT_WITH_CHILD="1",
    )
    config = directory / "sway.conf"
    config.write_text("xwayland disable\noutput HEADLESS-1 mode 1024x768 pos 0 0\n"
                      "output HEADLESS-2 mode 1280x720 pos 1024 0\n"
                      "seat seat0 fallback true\n")
    children = []

    def start(*args):
        child = subprocess.Popen(args, env=env)
        children.append(child)
        return child

    def call(*args):
        return subprocess.check_output(args, env=env, text=True, timeout=4)

    def status():
        return json.loads(call(STAR, "status", "--json"))

    def screenshot(mode):
        path = Path(call(STAR, "msg", "screenshot", mode, "save").strip())
        assert path.parent == directory / "shots" and path.stat().st_mode & 0o777 == 0o600
        data = path.read_bytes()
        assert data.startswith(b"\x89PNG\r\n\x1a\n") and data[-8:-4] == b"IEND"
        return struct.unpack(">II", data[16:24])

    def first():
        return status()["windows"][0]

    def reopen_windows():
        # Keep the first app connected while another reuses its Wayland surfaces.
        protocols = Path(call("pkg-config", "--variable=pkgdatadir", "wayland-protocols").strip())
        xml = protocols / "stable/xdg-shell/xdg-shell.xml"
        call("wayland-scanner", "client-header", xml, directory / "xdg-shell.h")
        call("wayland-scanner", "private-code", xml, directory / "xdg-shell.c")
        client = directory / "reopen"
        call("cc", "-I", directory, ROOT / "tests/wayland_roles.c", directory / "xdg-shell.c",
             "-lwayland-client", "-o", client)
        display = Path(env["STARWM_SOCKET"]).name.removeprefix("starwm-").removesuffix(".sock")
        subprocess.run([client], env=dict(env, WAYLAND_DISPLAY=display), check=True, timeout=5)
        until(lambda: len(status()["windows"]) == 1 and status()["focus"] == "A")

    try:
        # Keep notification tests away from the real session bus.
        notifications = shutil.which("dbus-daemon") and shutil.which("notify-send")
        env["STARWM_NOTIFICATIONS"] = "0"
        if notifications:
            bus = subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address=1"],
                                   env=env, stdout=subprocess.PIPE, text=True)
            children.append(bus)
            address = bus.stdout.readline().strip()
            assert address
            env.update(DBUS_SESSION_BUS_ADDRESS=address, STARWM_NOTIFICATIONS="1")
        host = start("sway", "-c", config)
        env["SWAYSOCK"] = str(until(lambda: next(directory.glob("sway-ipc*.sock"), None)))
        env["WAYLAND_DISPLAY"] = until(lambda: next((f.name for f in directory.glob("wayland-*") if f.is_socket()), None))
        call(STAR, "scheme", "playtronics")
        terminal_config = directory / "config/starwm/playtronics/config"
        terminal_config.parent.mkdir(parents=True, exist_ok=True)
        terminal_config.write_text("terminal = foot --app-id=shortcut-test sleep 120\n")
        for mode in [("wayland",), ("session", "--window")]:
            single = start(STAR, *mode, "--", "foot", "sleep", "120")
            env["STARWM_SOCKET"] = str(until(lambda: next(directory.glob("starwm-wayland-*.sock"), None)))
            until(lambda: status()["windows"])
            assert len(status()["outputs"]) == 1
            if mode == ("wayland",) and shutil.which("wtype"):
                until(lambda: status()["focus"] == "A")
                until(lambda: host_windows(json.loads(call("swaymsg", "-rt", "get_tree"))) == 1)
                call("swaymsg", '[app_id="starwm"] focus')
                call(STAR, "msg", "campfire")
                prefs = directory / "state/starwm/playtronics/campfire.json"
                call("wtype", "-s", "350", "-k", "d", "-s", "150", "-k", "Right", "-s", "150", "-k", "Escape", "-s", "100")
                until(prefs.exists)
                saved = json.loads(prefs.read_text())
                assert not saved["dots"] and saved[saved["last"]] > 0, saved
                assert status()["focus"] == "A"
                for key in ("t", "r", "f", "m"):
                    call("wtype", "-s", "100", "-M", "logo", "-k", key, "-m", "logo", "-s", "100")
                    assert status()["mode"] == "floating", key
                def super_key(key, focus=None):
                    call("wtype", "-s", "100", "-M", "logo", "-k", key, "-m", "logo", "-s", "100")
                    if focus:
                        until(lambda: status()["focus"] == focus)

                call(STAR, "scheme", "macos9")
                until(lambda: status()["desktop"] == "macos9")
                for key in ("t", "r", "m"):
                    super_key(key)
                    assert status()["mode"] == "floating"
                call(STAR, "scheme", "playtronics")
                until(lambda: status()["desktop"] == "playtronics")
                if notifications:
                    def notices():
                        return call(STAR, "msg", "notifications", "status")

                    until(lambda: "ready" in notices())
                    call("notify-send", "-a", "STAR/FLUX", "-t", "500", "Finished")
                    until(lambda: "banners=1" in notices())
                    until(lambda: "banners=0" in notices())
                    assert "history=1" in notices() and status()["focus"] == "A"
                    super_key("n")
                    until(lambda: "center=true" in notices())
                    call("wtype", "-s", "100", "-k", "Escape")
                    until(lambda: "center=false" in notices())
                    call(STAR, "msg", "notifications", "quiet")
                    ident = call("notify-send", "-p", "-a", "STAR/CORD", "-t", "0", "Hello").strip()
                    call("notify-send", "-r", ident, "-a", "STAR/CORD", "-t", "0", "Updated")
                    until(lambda: "history=2" in notices())
                    assert "banners=0" in notices()
                    call("notify-send", "-u", "critical", "-t", "0", "Check output")
                    until(lambda: "banners=1" in notices())
                    assert "history=3" in notices()
                    call(STAR, "msg", "notifications", "clear")
                    assert "history=0" in notices()

                super_key("space")
                assert status()["launcher"]
                super_key("space")
                assert not status()["launcher"]
                super_key("Return", "B")
                until(lambda: any(w["app"] == "shortcut-test" for w in status()["windows"]))
                super_key("h", "A")
                super_key("l", "B")
                super_key("KP_Enter", "C")
                super_key("k", "B")
                super_key("j", "C")
                super_key("0")
                until(lambda: status()["workspace"] == 10)
                super_key("1")
                until(lambda: status()["workspace"] == 1)
                for slot in ("C", "B"):
                    call(STAR, "win", "close", slot)
                until(lambda: len(status()["windows"]) == 1 and status()["focus"] == "A")
                call("wtype", "-s", "100", "-k", "w", "-M", "logo", "-M", "shift", "-k", "w", "-m", "shift", "-m", "logo")
                time.sleep(0.2)
                assert status()["focus"] == "A"
                call("wtype", "-s", "100", "-M", "logo", "-k", "w", "-m", "logo", "-s", "100")
            else:
                call(STAR, "win", "close", "A")
            assert single.wait(timeout=8) == 0
            del env["STARWM_SOCKET"]
        multi = start(STAR, "wayland", "--all-outputs", "--", "foot", "sleep", "120")
        env["STARWM_SOCKET"] = str(until(lambda: next(directory.glob("starwm-wayland-*.sock"), None)))
        until(lambda: status()["windows"])
        until(lambda: first()["w"] > 0)
        outputs = json.loads(call(STAR, "outputs", "--json"))
        assert [o["rect"] for o in outputs] == [[0, 0, 1024, 768], [1024, 0, 1280, 720]], outputs
        assert [o["workspace"] for o in outputs] == [1, 1], outputs
        assert status()["workspaces"] == 10
        for output in ("HEADLESS-2", "HEADLESS-1"):
            call(STAR, "ws", "10", output)
        assert [o["workspace"] for o in status()["outputs"]] == [10, 10]
        call(STAR, "ws", "1", "HEADLESS-2")
        assert [o["workspace"] for o in status()["outputs"]] == [10, 1]
        call(STAR, "ws", "1", "HEADLESS-1")
        until(lambda: first()["visible"])
        reopen_windows()
        # Selectors persist across both workspace changes and desktop reloads.
        assert call(STAR, "cursor").strip() == "system"
        for style in ("chicago", "stipple"):
            assert call(STAR, "cursor", style).strip() == style
            assert status()["cursor"] == style
            icons = directory / "data/starwm/playtronics/cursors/v2" / ("StarWM-" + style.title()) / "cursors"
            assert len([icon for icon in icons.iterdir() if not icon.is_symlink()]) == 36
            assert all(icon.is_file() for icon in icons.iterdir())
            for legacy, role in [("hand2", "pointer"), ("xterm", "text"), ("left_ptr", "default"), ("dnd-copy", "copy")]:
                assert (icons / legacy).samefile(icons / role)
        assert subprocess.run([STAR, "cursor", "unknown"], env=env, capture_output=True, timeout=4).returncode != 0
        assert status()["cursor"] == "stipple"
        # A compact selection saved by the previous release follows the rename.
        (directory / "state/starwm/playtronics/cursor-theme").write_text("stipple-mini\n")
        call(STAR, "restart", "--config")
        assert call(STAR, "cursor").strip() == "stipple"

        # Keep the same clients alive across theme, workspace and library changes.
        inner = Path(env["STARWM_SOCKET"]).name.removeprefix("starwm-").removesuffix(".sock")
        original = first()
        for count in (2, 3):
            children.append(subprocess.Popen(["foot", "sleep", "120"], env=dict(env, WAYLAND_DISPLAY=inner)))
            until(lambda: len(status()["windows"]) == count and all(w["w"] > 0 for w in status()["windows"]))
        for mode in ("tiling", "scrolling", "next"):
            result = subprocess.run([STAR, "mode", mode], env=env, capture_output=True, timeout=4)
            assert result.returncode != 0 and b"floating" in result.stderr, result
        call(STAR, "scheme", "nextstep")
        until(lambda: status()["desktop"] == "nextstep" and status()["mode"] == "floating")
        until(lambda: first()["w"] == original["w"])
        call(STAR, "scheme", "playtronics")
        until(lambda: status()["desktop"] == "playtronics" and status()["mode"] == "floating")
        call(STAR, "ws", "2", "HEADLESS-2")
        call(STAR, "ws", "1", "HEADLESS-1")
        call(STAR, "win", "output", "B", "HEADLESS-2")
        until(lambda: any(w["slot"] == "B" and w["x"] > 1024 for w in status()["windows"]))
        assert next(w for w in status()["windows"] if w["slot"] == "B")["workspace"] == 2
        call(STAR, "ws", "2", "HEADLESS-2")
        call(STAR, "ws", "3")
        until(lambda: {w["slot"] for w in status()["windows"] if w["visible"]} == {"A", "C"})
        assert [o["workspace"] for o in status()["outputs"]] == [1, 3]
        call(STAR, "restart")
        assert call(STAR, "cursor").strip() == "stipple"
        assert call(STAR, "cursor", "system").strip() == "system"
        assert [o["workspace"] for o in status()["outputs"]] == [1, 3]
        call(STAR, "ws", "2", "HEADLESS-2")
        call(STAR, "ws", "1", "HEADLESS-1")
        call(STAR, "mode", "monitor", "right")
        assert status()["focus"] == "B" and status()["workspace"] == 2
        # B stays visible and topmost. Only its keyboard focus changes.
        # Sample the center of its tab below the text, away from the window.
        def right_tab():
            x, y, w, h = outputs[1]["rect"]
            strip = f"{x + w // 2 - 16},{y + h - 10} 32x1"
            return subprocess.check_output(["grim", "-g", strip, "-t", "ppm", "-"], env=env, timeout=4)

        if shutil.which("grim"):
            time.sleep(0.35)
            selected = right_tab()
        call(STAR, "mode", "monitor", "left")
        assert status()["workspace"] == 1 and status()["focus"] in ("A", "C")
        if shutil.which("grim"):
            until(lambda: right_tab() != selected)
        call(STAR, "win", "output", "B", "HEADLESS-1")
        until(lambda: all(w["x"] < 1024 for w in status()["windows"]))
        call(STAR, "ws", "2", "HEADLESS-2")
        call(STAR, "ws", "1", "HEADLESS-1")
        until(lambda: sum(w["visible"] for w in status()["windows"]) == 3)
        call(STAR, "palette", "graphite")
        call(STAR, "ws", "2", "HEADLESS-2")
        assert status()["mode"] == "floating"
        call(STAR, "palette", "midnight")
        call(STAR, "scheme", "warp")
        until(lambda: status()["desktop"] == "warp")
        assert status()["mode"] == "floating"
        assert [(o["workspace"], o["desktop"], o["mode"]) for o in status()["outputs"]] == [
            (1, "playtronics", "floating"), (2, "warp", "floating")]
        for mode in ("tiling", "scrolling", "next"):
            result = subprocess.run([STAR, "mode", mode], env=env, capture_output=True, timeout=4)
            assert result.returncode != 0 and b"floating" in result.stderr, result
        call(STAR, "restart", "--config")
        assert status()["desktop"] == "warp" and status()["mode"] == "floating"
        call(STAR, "ws", "1", "HEADLESS-1")
        until(lambda: status()["desktop"] == "playtronics")
        assert status()["mode"] == "floating" and status()["palette"] == "graphite"
        call(STAR, "ws", "2", "HEADLESS-2")
        until(lambda: status()["desktop"] == "warp")
        call(STAR, "scheme", "playtronics")
        until(lambda: status()["desktop"] == "playtronics")
        assert status()["mode"] == "floating" and status()["palette"] == "midnight"
        call(STAR, "ws", "1", "HEADLESS-1")
        for args in [("restart", "--config"), ("restart",), ("reload",)]:
            call(STAR, *args)
            assert status()["mode"] == "floating" and len(status()["windows"]) == 3
        assert status()["mode"] == "floating"
        call(STAR, "win", "focus", "A")
        until(lambda: any(w["slot"] == "A" and w["visible"] for w in status()["windows"]))
        for w in status()["windows"]:
            if w["slot"] != "A":
                call(STAR, "win", "close", w["slot"])
        until(lambda: len(status()["windows"]) == 1 and all(first()[k] == original[k] for k in ("x", "y", "w", "h")))
        assert screenshot("all") == (2304, 768)
        assert screenshot("HEADLESS-2") == (1280, 720)
        window_width, window_height = screenshot("window")
        assert window_width >= first()["w"] and window_height >= first()["h"]
        before = set((directory / "shots").glob("*.png"))
        call(STAR, "msg", "screenshot", "pick", "save")
        call(STAR, "msg", "screenshot", "cancel")
        assert set((directory / "shots").glob("*.png")) == before
        call(STAR, "win", "output", "A", "HEADLESS-2")
        until(lambda: first()["output"] == "HEADLESS-2")
        call(STAR, "win", "maximize", "A", "on")
        until(lambda: first()["w"] == 1280 and first()["x"] == 1024)
        work = status()["outputs"][1]["work"]
        until(lambda: (w := first())["y"] + w["h"] == work[1] + work[3])
        for line in call(STAR, "scheme").splitlines():
            scheme = line.lstrip("* ").split()[0]
            call(STAR, "scheme", scheme)
            until(lambda: status()["desktop"] == scheme)
            if scheme != "playtronics":
                assert status()["mode"] == "floating"
                assert subprocess.run([STAR, "mode", "tiling"], env=env, capture_output=True).returncode != 0
            assert first()["slot"] == "A" and first()["output"] == "HEADLESS-2"
        call("swaymsg", "output", "HEADLESS-2", "scale", "1.25")
        until(lambda: status()["outputs"][1]["scale"] == 1.25 and first()["w"] == 1024)
        assert screenshot("HEADLESS-2") == (1024, 576)
        call("swaymsg", "output", "HEADLESS-2", "disable")
        until(lambda: len(status()["outputs"]) == 1 and first()["x"] == 0)
        call("swaymsg", "output", "HEADLESS-2", "enable")
        until(lambda: len(status()["outputs"]) == 2)
        until(lambda: host_windows(json.loads(call("swaymsg", "-rt", "get_tree"))) == 2)
        # The app ends above its panel's footer on the configured connector.
        call(STAR, "win", "maximize", "A", "off")
        call(STAR, "ws", "1", "HEADLESS-1")
        call(STAR, "scheme", "playtronics")
        until(lambda: status()["desktop"] == "playtronics")
        call(STAR, "dock", "A", "right", "--size", "240", "--output", "HEADLESS-1")
        until(lambda: first()["output"] == "HEADLESS-1")
        until(lambda: first()["visible"])
        until(lambda: (w := first())["y"] == 36 and w["y"] + w["h"] == 768 - DOCK_HEIGHT)
        # The panel follows its configured output, even when the other
        # workspace is active. Hide the live client without losing its slot.
        call(STAR, "scheme", "winxp")
        until(lambda: status()["desktop"] == "winxp" and not first()["visible"])
        assert status()["outputs"][0]["work"] == [0, 0, 1024, 738]
        result = subprocess.run([STAR, "dock", "toggle", first()["app"]], env=env, capture_output=True)
        assert result.returncode and b"Playtronics" in result.stderr
        call(STAR, "ws", "2", "HEADLESS-2")
        assert not first()["visible"]
        call(STAR, "ws", "1", "HEADLESS-1")
        call(STAR, "scheme", "playtronics")
        until(lambda: first()["visible"] and first()["slot"] == "A")
        call(STAR, "clock", "12")
        call(STAR, "ws", "2", "HEADLESS-2")
        call(STAR, "scheme", "playtronics")
        call(STAR, "clock", "24")
        call(STAR, "dock", first()["docked"], "right", "--output", "HEADLESS-2", "--run", "foot")
        until(lambda: first()["output"] == "HEADLESS-2")
        until(lambda: (w := first())["y"] == 36 and w["y"] + w["h"] == 576 - DOCK_HEIGHT)
        until(lambda: [o["work"][2] for o in status()["outputs"]] == [1024, 784])
        call(STAR, "reload")
        until(lambda: first()["output"] == "HEADLESS-2")
        for output, hours in [("HEADLESS-1", "12"), ("HEADLESS-2", "24")]:
            call(STAR, "ws", "1" if output == "HEADLESS-1" else "2", output)
            assert "clock " + hours in call(STAR, "clock")
        call("swaymsg", "output", "HEADLESS-2", "disable")
        until(lambda: len(status()["outputs"]) == 1 and not first()["visible"])
        assert status()["outputs"][0]["work"][2] == 1024
        call("swaymsg", "output", "HEADLESS-2", "enable")
        until(lambda: first()["visible"] and first()["output"] == "HEADLESS-2")
        call(STAR, "win", "close", "A")
        assert multi.wait(timeout=8) == 0
        # A host can disappear without sending a close event to each window.
        # Avoid flooding test logs if the compositor ever spins on disconnect.
        with open(os.devnull, "w") as sink:
            nested = subprocess.Popen([STAR, "wayland", "--all-outputs"], env=env, stderr=sink)
            children.append(nested)
            until(lambda: host_windows(json.loads(call("swaymsg", "-rt", "get_tree"))) == 2)
            host.terminate()
            host.wait(timeout=5)
            nested.wait(timeout=5)
        print("Wayland output, theme switch, placement, scale, hotplug and disconnect checks passed.")
    finally:
        for child in reversed(children):
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="starwm-test-") as tmp:
        run(Path(tmp))
