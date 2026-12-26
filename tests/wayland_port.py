"""Check the STAR/PORT profile on a private display larger than full HD."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from wayland_outputs import BUILD, DOCK_HEIGHT, STAR, until


def run(root):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("STARWM_", "WAYLAND_", "SWAY", "NIRI", "HYPR"))
           and k != "DISPLAY"}
    env.update(XDG_RUNTIME_DIR=str(root), HOME=str(root), XDG_CONFIG_HOME=str(root/"config"),
               XDG_STATE_HOME=str(root/"state"), XDG_DATA_HOME=str(root/"data"),
               XDG_CACHE_HOME=str(root/"cache"), DBUS_SESSION_BUS_ADDRESS=f"unix:path={root}/none",
               WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_HEADLESS_OUTPUTS="1",
               LIBGL_ALWAYS_SOFTWARE="1",
               LD_LIBRARY_PATH=os.pathsep.join(filter(None, (
                   str(BUILD), str(BUILD/'deps'), env.get("LD_LIBRARY_PATH")))))
    env["STARWM_SCREENSHOT_DIR"] = str(root/"shots")
    config = root/"sway.conf"
    # Keep Sway's resize command in client pixels, independent of its font and frame.
    config.write_text("xwayland disable\ndefault_border none\ndefault_floating_border none\n"
                      "output HEADLESS-1 mode 3200x1900\n")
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
        sway_display = env["WAYLAND_DISPLAY"]
        if "--named" in sys.argv:
            env.setdefault("CARGO_TARGET_DIR", str(BUILD.parent))
            launcher = [sys.executable, "-B", Path(__file__).with_name("named_port.py")]
            # Stand in only for the external session broker. Exec a real client
            # so a parent or sibling display leak also fails the window check.
            broker = root / "starport"
            broker.write_text(f"""#!{sys.executable}
import json, os, sys
from pathlib import Path
runtime = Path(os.environ["XDG_RUNTIME_DIR"])
keys = ("XDG_RUNTIME_DIR", "WAYLAND_DISPLAY", "STARWM_SOCKET", "DISPLAY", "WAYLAND_SOCKET")
record = [sys.argv[1:], {{k: os.environ[k] for k in keys if k in os.environ}}]
(runtime / "argv.tmp").write_text(json.dumps(record))
(runtime / "argv.tmp").rename(runtime / "argv.json")
os.execlp("foot", "foot", "-o", "resize-by-cells=no", "--app-id=probe-" + sys.argv[2], "sleep", "90")
""")
            broker.chmod(0o700)
            env["STARPORT_BIN"] = str(broker)

            def has_viewer(node, title):
                # Sway may escape the slash in STAR/PORT when serializing JSON.
                return ((node.get("app_id") == "starport.desktop" and node.get("name") == title)
                        or any(has_viewer(child, title) for key in ("nodes", "floating_nodes")
                               for child in node.get(key, [])))

            viewers = []
            for name in ("alpha", "beta"):
                args = ["--start-starflux-session", name]
                if name == "beta":
                    args.extend(["--scheme", "two words", "", "--", "--port"])
                viewers.append(start(*launcher, "start", name, "--", "starport", *args))
                folder = root / f"starwm-{name}"
                sock = until(lambda: next(folder.glob("starport-wayland-*.sock"), None))
                display = sock.stem.removeprefix("starport-")
                until(lambda: (folder / "argv.json").exists())
                assert json.loads((folder / "argv.json").read_text()) == [args, {
                    "XDG_RUNTIME_DIR": str(folder), "WAYLAND_DISPLAY": display, "STARWM_SOCKET": str(sock),
                }]
                assert (folder / display).is_socket()
                until(lambda: has_viewer(json.loads(call("swaymsg", "-rt", "get_tree")), f"STAR/PORT · {name}"))
            del env["STARPORT_BIN"]

            def named(name):
                return json.loads(call(*launcher, "status", name))

            for name in ("alpha", "beta"):
                until(lambda: [w["app"] for w in named(name)["windows"]] == ["probe-" + name])
                until(lambda: named(name)["windows"][0]["w"] > 0)
                assert named(name)["outputs"][0]["rect"] == [0, 0, 1920, 1080]
            alpha_socket = next((root / "starwm-alpha").glob("starport-wayland-*.sock"))

            def control(*args):
                subprocess.check_output([STAR, *args], env=dict(env, STARWM_SOCKET=str(alpha_socket)), timeout=5)

            def fits(width, height):
                state = named("alpha")
                output, = state["outputs"]
                client, = state["windows"]
                # Maximized windows stop at the bottom of the work area.
                title = 36 if client["header"] else 0
                expected = (0, 36 + title, width, height - 36 - DOCK_HEIGHT - title)
                return (output["rect"] == [0, 0, width, height]
                        and output["work"] == [0, 36, width, height - 36 - DOCK_HEIGHT]
                        and client["visible"]
                        and tuple(client[k] for k in ("x", "y", "w", "h")) == expected)

            target = '[app_id="^starport[.]desktop$" title="^STAR/PORT · alpha$"]'
            slot = named("alpha")["windows"][0]["slot"]

            def floating(width, height, w, h):
                state = named("alpha")
                client, = state["windows"]
                x, y = client["x"], client["y"]
                top, bottom = (37, 6) if client["header"] else (1, 1)
                return (state["outputs"][0]["rect"] == [0, 0, width, height]
                        and (client["w"], client["h"]) == (w, h)
                        and 1 <= x <= width - w - 1
                        and 36 + top <= y <= height - DOCK_HEIGHT - bottom - h)

            # Keep the viewer under test visible so its client receives frame callbacks.
            call("swaymsg", f"{target} focus")
            beta = named("beta")["windows"]
            control("win", "move", slot, "700,450", "--size", "1104x461")
            until(lambda: floating(1920, 1080, 1104, 461))
            for user_resize in (False, True):
                call("swaymsg", f"{target} resize set 1202 648")
                until(lambda: floating(1202, 648, 1104, 461))
                call("swaymsg", f"{target} resize set 600 650")
                until(lambda: floating(600, 650, 598, 461))
                if user_resize:
                    control("win", "move", slot, "20,90", "--size", "480x330")
                    until(lambda: floating(600, 650, 480, 330))
                call("swaymsg", f"{target} resize set 1920 1080")
                size = (480, 330) if user_resize else (1104, 461)
                until(lambda: floating(1920, 1080, *size))
                assert named("beta")["windows"] == beta

            control("win", "maximize", slot, "on")
            until(lambda: fits(1920, 1080))
            for width, height in ((1280, 720), (1920, 1080), (1279, 721), (1920, 1080)):
                call("swaymsg", f"{target} resize set {width} {height}")
                until(lambda: fits(width, height))
                assert named("beta")["outputs"][0]["rect"] == [0, 0, 1920, 1080]
            # No status barriers between these requests. Sway may coalesce.
            for width, height in ((800, 600), (1600, 900), (1278, 720)):
                call("swaymsg", f"{target} resize set {width} {height}")
            until(lambda: fits(1278, 720))
            call("swaymsg", f"{target} resize set 1920 1080")
            until(lambda: fits(1920, 1080))
            for name, viewer in zip(("alpha", "beta"), viewers):
                call("swaymsg", f'[title="^STAR/PORT · {name}$"] kill')
                assert viewer.wait(timeout=5) == 0
                if name == "alpha":
                    assert [w["app"] for w in named("beta")["windows"]] == ["probe-beta"]
            print("Independent named viewer resize and shutdown passed.")
        # Host preferences and existing workspaces must be ignored and preserved.
        saved = root/"state/starwm/playtronics/workspace-themes"
        saved.parent.mkdir(parents=True)
        original = "0\nwin7 - floating Survey\n"
        saved.write_text(original)
        # Simulate a host browser with an explicit profile override. Both
        # launch paths must select the same viewer profile, even in a PTY.
        env.update(CHROME_CONFIG_HOME=str(root/"host-config"), CHROME_USER_DATA_DIR=str(root/"host-profile"))
        probe = 'printf "%s\\n" "$WAYLAND_DISPLAY" "$CHROME_CONFIG_HOME" "${CHROME_USER_DATA_DIR-unset}"'
        viewer = start(STAR, "wayland", "--port", "--", "foot", "sh", "-c",
                       probe + ' > "$XDG_RUNTIME_DIR/startup"; exec sleep 90')
        sock = until(lambda: next(root.glob("starport-wayland-*.sock"), None))
        env["STARWM_SOCKET"] = str(sock)
        until(lambda: status()["windows"])
        display = sock.stem.removeprefix("starport-")
        expected = [display, str(root/"config/starport"/display), "unset"]
        call(STAR, "msg", "run", probe + ' > "$XDG_RUNTIME_DIR/launcher"')
        for source in ("startup", "launcher"):
            path = root/source
            until(lambda: path.exists() and path.read_text().splitlines() == expected)
        screen, = status()["outputs"]
        assert screen["rect"] == [0, 0, 1920, 1080], screen
        assert screen["desktop"] == "playtronics", screen
        client = status()["windows"][0]
        call(STAR, "dock", client["slot"], "left", "--size", "720")

        def panel():
            return json.loads(call(STAR, "dock", "list", "--json"))[0]

        assert panel()["pinned"]
        call(STAR, "dock", "pin", "left", "here")
        assert panel()["pinned_workspace"] == 1
        call(STAR, "ws", "2")
        until(lambda: not panel()["shown"] and not status()["windows"][0]["visible"])
        result = subprocess.run([STAR, "dock", "toggle", panel()["app"]], env=env, capture_output=True)
        assert result.returncode and b"another workspace" in result.stderr
        call(STAR, "restart")
        assert not panel()["shown"] and panel()["pinned_workspace"] == 1
        call(STAR, "ws", "1")
        until(lambda: panel()["shown"] and status()["windows"][0]["visible"])
        call(STAR, "dock", "pin", "left", "off")
        assert not panel()["pinned"] and panel()["shown"]
        call(STAR, "ws", "2")
        until(lambda: not panel()["shown"] and not status()["windows"][0]["visible"])
        call(STAR, "ws", "1")
        until(lambda: panel()["shown"] and status()["windows"][0]["visible"])
        assert status()["windows"][0]["pid"] == client["pid"]
        call(STAR, "dock", "pin", "left", "on")
        call(STAR, "ws", "2")
        assert panel()["pinned"] and panel()["shown"]
        call(STAR, "ws", "1")
        print("Panel pinning, workspace isolation and client retention passed.")
        if shutil.which("wtype"):

            def panel_key(key, modifier, expected):
                extra = ["-M", modifier] if modifier else []
                release = ["-m", modifier] if modifier else []
                subprocess.run(["wtype", "-s", "100", "-M", "logo", *extra, "-k", key,
                                *release, "-m", "logo", "-s", "100"],
                               env=dict(env, WAYLAND_DISPLAY=sway_display), check=True, timeout=5)
                until(lambda: any(row.endswith(expected)
                                  for row in call(STAR, "dock", "list").decode().splitlines()))

            panel_key("bracketleft", None, "hidden")
            panel_key("backslash", "ctrl", "shown")
            panel_key("bracketleft", "ctrl", "shown")
            panel_key("backslash", "shift", "hidden")
            panel_key("bracketleft", "shift", "hidden")
            panel_key("backslash", None, "shown")
            print("Viewer handles panel toggles and explicit reveal/hide.")
            if shutil.which("magick"):
                # Picking dismisses RUN. Its header must still be in the
                # saved image, exactly as presented before the picker opened.
                call("wtype", "-s", "100", "-M", "logo", "-k", "space", "-m", "logo", "-s", "250")
                header = call("grim", "-g", "1360,626 480x52", "-t", "ppm", "-")
                call(STAR, "msg", "screenshot", "pick", "save")
                call("wtype", "-s", "150", "-k", "m", "-s", "100", "-k", "Return")
                shot = until(lambda: next((root/"shots").glob("*.png"), None))
                expected_pixels = subprocess.check_output(["magick", "ppm:-", "-depth", "8", "rgb:-"], input=header, env=env)
                pixels = call("magick", shot, "-crop", "480x52+720+216", "-depth", "8", "rgb:-")
                assert pixels == expected_pixels, "screenshot lost the visible launcher"
                print("Screenshot picker preserves the visible launcher.")
        call("swaymsg", '[app_id="starport.desktop"] resize set 1600 900')
        until(lambda: status()["outputs"][0]["rect"] == [0, 0, 1600, 900])
        call(STAR, "ws", "2")
        until(lambda: status()["outputs"][0]["workspace"] == 2)
        call("swaymsg", '[app_id="starport.desktop"] kill')
        assert viewer.wait(timeout=5) == 0
        assert not sock.exists() and saved.read_text() == original
        print("Playtronics full HD, resize, workspace isolation and shutdown passed.")

        # A bare client can still be resized by Sway. Exercise the actual
        # STAR/WM host too, where only decorated clients get a title bar.
        del env["STARWM_SOCKET"]
        env["XDG_STATE_HOME"] = str(root/"host-state")
        call(STAR, "scheme", "playtronics")
        start(STAR, "wayland", "--all-outputs")
        host = until(lambda: next(root.glob("starwm-wayland-*.sock"), None))
        env["WAYLAND_DISPLAY"] = host.stem.removeprefix("starwm-")
        framed = start(STAR, "wayland", "--port")
        env["STARWM_SOCKET"] = str(host)

        def window():
            return next((w for w in status()["windows"] if w["app"] == "starport.desktop"), {})

        until(lambda: window().get("w") == 1920)
        call(STAR, "msg", "run", probe + ' > "$XDG_RUNTIME_DIR/host"')
        until(lambda: (root/"host").exists() and (root/"host").read_text().splitlines() == [
            env["WAYLAND_DISPLAY"], env["CHROME_CONFIG_HOME"], env["CHROME_USER_DATA_DIR"]])
        slot = window()["slot"]
        call(STAR, "win", "maximize", slot, "on")
        until(lambda: window().get("w") == 3200)
        maximized = window()
        # Reserve 36 each for panel and caption, plus the dock.
        assert (maximized["y"], maximized["h"]) == (72, 1900 - 72 - DOCK_HEIGHT), maximized
        call(STAR, "win", "maximize", slot, "off")
        until(lambda: window().get("w") == 1920)
        assert window()["h"] == 1080
        # Manual moves may crop the body. A viewer resize must refit it.
        inner = until(lambda: next(root.glob("starport-wayland-*.sock"), None))

        def inside(*args):
            return subprocess.check_output([STAR, *args], env=dict(env, STARWM_SOCKET=str(inner)), timeout=5)

        def terminal(app="port-test"):
            return next((w for w in json.loads(inside("win", "list", "--json"))
                         if w["app"] == app and w["w"] > 0), {})

        def launch(app, color):
            # This test asserts pixel-exact sizes, including partial terminal cells.
            inside("run", "foot", f"--app-id={app}", "-o", "resize-by-cells=no", "-o", f"colors-dark.background={color}",
                   "--window-size-pixels=700x480", "sleep", "60")
            return until(lambda: terminal(app))

        # Sample the final framebuffer. Focus can change correctly inside
        # the viewer even when the outer compositor still shows the old stack.
        def overlap():
            view = window()
            region = f'{view["x"] + 500},{view["y"] + 440} 1x1'
            return subprocess.check_output(["grim", "-g", region, "-t", "ppm", "-"],
                                           env=dict(env, WAYLAND_DISPLAY=sway_display), timeout=5)[-3:].hex()

        initial = launch("port-test", "bb2222")
        child = initial["slot"]
        assert initial["pid"] > 0 and initial["header"], initial
        inside("dock", child, "left", "--size", "720")
        until(lambda: (w := terminal()) and w["docked"] == "port-test" and not w["header"])
        inside("undock", "port-test")
        until(lambda: (w := terminal()) and w["header"] and w["pid"] == initial["pid"])
        inside("win", "move", child, "140,170", "--size", f'{initial["w"]}x{initial["h"]}')
        until(lambda: (w := terminal()) and (w["w"], w["h"]) == (initial["w"], initial["h"]))
        until(lambda: overlap() == "bb2222")
        other = launch("port-stack", "1166cc")["slot"]
        inside("win", "move", other, "360,290")
        until(lambda: overlap() == "1166cc")
        inside("win", "focus", child)
        until(lambda: overlap() == "bb2222")
        inside("win", "focus", other)
        until(lambda: overlap() == "1166cc")
        inside("win", "close", other)
        until(lambda: not terminal("port-stack"))
        print("Nested window stacking follows focus in both directions.")
        for x, y in [(1650, 850), (-300, -200), (100, 100), (100, 1300)]:
            inside("win", "move", child, f"{x},{y}")
            until(lambda: (w := terminal()) and (w["x"], w["y"]) == (x, min(1080, max(73, y + 36))))
            assert (terminal()["w"], terminal()["h"]) == (initial["w"], initial["h"])
        call(STAR, "win", "move", slot, "500,400", "--size", "600x420")
        until(lambda: json.loads(inside("status", "--json"))["outputs"][0]["rect"] == [0, 0, 600, 420])
        fitted = (min(initial["w"], 598), min(initial["h"], 420 - 73 - DOCK_HEIGHT - 6))
        until(lambda: (w := terminal()) and (w["w"], w["h"]) == fitted
              and 1 <= w["x"] <= 599 - w["w"] and 73 <= w["y"] <= 420 - DOCK_HEIGHT - 6 - w["h"])
        inside("win", "move", child, "100,800")
        until(lambda: terminal().get("y") == 420)
        w = terminal()
        assert (w["w"], w["h"]) == fitted, w
        # A new window must fit the smaller viewer, even when its saved
        # geometry is larger. The existing, manually moved window stays put.
        inside("run", "foot", "--app-id=oversize", "--window-size-pixels=1337x2080", "sleep", "60")
        until(lambda: (w := terminal("oversize")) and w["x"] >= 1 and w["x"] + w["w"] <= 599
              and w["y"] >= 73 and w["y"] + w["h"] <= 420 - DOCK_HEIGHT - 6)
        assert terminal()["y"] == 420
        assert len(status()["windows"]) == 1
        call(STAR, "win", "close", slot)
        assert framed.wait(timeout=5) == 0
        print("STAR/WM viewer frame, maximize, restore, inner window containment and close passed.")
    finally:
        for child in reversed(children):
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="port-display-") as directory:
        run(Path(directory))
