"""Exercise routing and real file locks without a compositor or socket access."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import named_port as port


class NamedPort(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.enterContext(patch.dict(os.environ, {
            "PATH": os.environ["PATH"],
            "XDG_RUNTIME_DIR": tmp.name, "WAYLAND_DISPLAY": "wayland-0",
            "DISPLAY": ":42", "STARWM_SOCKET": "/host", "WAYLAND_SOCKET": "4",
            "DBUS_SESSION_BUS_ADDRESS": "unix:path=/host", "HYPRLAND_INSTANCE_SIGNATURE": "host",
        }, clear=True))

    def test_routing(self):
        self.enterContext(patch.object(Path, "is_socket", Path.is_file))
        (self.base / "wayland-0").touch()
        for name in ("one", "two"):
            root = port.workspace(name)
            self.enterContext(port.claim(root))
            env = port.environment(root)
            self.assertEqual(env["WAYLAND_DISPLAY"], str(self.base / "wayland-0"))
            self.assertEqual(env["HOME"], str(root))
            self.assertEqual(env["XDG_RUNTIME_DIR"], str(root))
            self.assertFalse({"DISPLAY", "WAYLAND_SOCKET", "STARWM_SOCKET",
                              "HYPRLAND_INSTANCE_SIGNATURE"} & env.keys())
            self.assertNotEqual(env["DBUS_SESSION_BUS_ADDRESS"], "unix:path=/host")
            duplicate = subprocess.run(
                [sys.executable, "-B", "-c",
                 "import named_port as p, sys; p.claim(p.workspace(sys.argv[1]))", name],
                cwd=Path(__file__).parent, capture_output=True, text=True, timeout=5)
            self.assertIn("workspace already running", duplicate.stderr)
            with self.assertRaises(ValueError):
                port.control(root)
            sock = root / "starport-wayland-1.sock"
            sock.touch()
            self.assertEqual(port.control(root), str(sock))
            (root / "starport-wayland-2.sock").touch()
            with self.assertRaises(ValueError):
                port.control(root)

    def test_launch(self):
        with patch.dict(os.environ, CARGO_TARGET_DIR=str(self.base), LD_LIBRARY_PATH="/nix/store/test"), \
             patch.object(Path, "is_socket", return_value=True), patch.object(os, "execve") as execute:
            command = ["starport", "--start-starflux-session", "work", "--scheme", "two words", "", "--", "--port"]
            port.main(["start", "work", "--", *command])
            binary, argv, env = execute.call_args.args
            self.assertEqual(binary, self.base / "debug/starwm")
            self.assertEqual(argv, [binary, "wayland", "--port", "--", *command])
            self.assertEqual(env["STARWM_PORT_NAME"], "work")

    def test_companion_pins(self):
        stale = self.base / "starport"
        stale.symlink_to(sys.executable)
        pins = {}
        for name in ("starport", "starflux", "starscreen", "starwm"):
            binary = self.base / ("approved " + name)
            binary.symlink_to(sys.executable)
            pins[name.upper() + "_BIN"] = str(binary)
        parent = self.base / "outer" / "wayland-3"
        with patch.dict(os.environ, **pins, PATH=str(self.base), WAYLAND_DISPLAY=str(parent),
                        SWAYSOCK="/host", STARPORT_DRAG_SOCKET="/host", STAROTHER_BIN="/host",
                        CARGO_TARGET_DIR=str(self.base), LD_LIBRARY_PATH="/nix/store/test"), \
             patch.object(Path, "is_socket", return_value=True), patch.object(os, "execve") as execute:
            port.main(["start", "work", "--", "starport", "--start-starflux-session", "work"])
            execute.assert_called_once()
            _, argv, env = execute.call_args.args
            self.assertEqual(argv[4:], ["starport", "--start-starflux-session", "work"])
            self.assertEqual({k: env[k] for k in pins}, pins)
            self.assertEqual(env["WAYLAND_DISPLAY"], str(parent))
            self.assertEqual(env["XDG_RUNTIME_DIR"], str(self.base / "starwm-work"))
            self.assertFalse({"SWAYSOCK", "STARPORT_DRAG_SOCKET", "STAROTHER_BIN"} & env.keys())
            for bad in ("starport", str(self.base / "missing")):
                with patch.dict(os.environ, STARPORT_BIN=bad), self.assertRaises(ValueError):
                    port.environment(port.workspace("work"))

    def test_once_only_child(self):
        probe = self.base / "probe"
        subprocess.run(["rustc", "--edition=2021", Path(__file__).parent / "fixtures/port_child.rs",
                        "-o", probe], check=True)
        root = port.workspace("work")
        with port.claim(root), patch.object(Path, "is_socket", return_value=True):
            for name in ("starport", "approved broker"):
                binary = self.base / name
                binary.write_text(f"""#!{sys.executable}
import json, os, sys
with open(os.environ["HOME"] + "/record", "a") as out:
    print(json.dumps([sys.argv, dict(os.environ)]), file=out)
""")
                binary.chmod(0o700)
            approved = str(self.base / "approved broker")
            with patch.dict(os.environ, PATH=str(self.base), STARPORT_BIN=approved, STARFLUX_BIN=sys.executable):
                env = port.environment(root)
            # Also exercise the direct WM boundary with hostile parent routing.
            env.update(DISPLAY=":42", WAYLAND_SOCKET="4", STARWM_SOCKET="/host", SWAYSOCK="/host",
                       DBUS_SESSION_BUS_ADDRESS="unix:path=/host", STARPORT_DRAG_SOCKET="/host")
            args = ["--start-starflux-session", "work", "--scheme", "two words", "", "--", "--port"]
            subprocess.run([probe, "starport", *args], env=env, check=True, timeout=5)
            for bad in ("starport", str(self.base / "missing")):
                failed = subprocess.run([probe, "starport", *args], env=dict(env, STARPORT_BIN=bad),
                                        capture_output=True, timeout=5)
                self.assertNotEqual(failed.returncode, 0)
            line, = (root / "record").read_text().splitlines()
            argv, child = json.loads(line)
            self.assertEqual(argv, [approved, *args])
            self.assertEqual(child["STARFLUX_BIN"], sys.executable)
            self.assertEqual(child["XDG_RUNTIME_DIR"], str(root))
            self.assertEqual(child["WAYLAND_DISPLAY"], "wayland-7")
            self.assertEqual(child["STARWM_SOCKET"], str(root / "starport-wayland-7.sock"))
            self.assertFalse({"DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK", "STARPORT_DRAG_SOCKET"} & child.keys())
            self.assertNotEqual(child["DBUS_SESSION_BUS_ADDRESS"], "unix:path=/host")

    def test_desktop_start_pin(self):
        probe = self.base / "probe"
        subprocess.run(["rustc", "--edition=2021", Path(__file__).parent / "fixtures/port_child.rs",
                        "-o", probe], check=True)
        self.enterContext(patch.object(Path, "is_socket", return_value=True))
        root = port.workspace("flux-a")
        self.enterContext(port.claim(root))
        approved = self.base / "approved tools"
        approved.mkdir()
        helper = approved / "starflux-desktop-start"
        stale = self.base / helper.name
        broker = self.base / "starport"
        flux = self.base / "starflux"
        for binary in (helper, stale, flux):
            binary.write_text('#!/bin/sh\necho "$0 $1 $2" >> "$HOME/started"\n')
            binary.chmod(0o700)
        broker.write_text(f"""#!{sys.executable}
import os, sys
assert sys.argv[1:] == ["--start-starflux-session", "flux-a"]
env = os.environ
with open(env["HOME"] + "/broker", "a") as out:
    print(env.get("STARSCREEN_PORT_PATH", "unset"), file=out)
env["PATH"] = env.get("STARSCREEN_PORT_PATH", env["PATH"])
helper = env.get("STARFLUX_DESKTOP_START_BIN", "starflux-desktop-start")
os.execlp(helper, helper, "--session", sys.argv[2])
""")
        broker.chmod(0o700)
        os.environ.update(PATH=str(self.base), STARPORT_BIN=str(broker), STARFLUX_BIN=str(flux),
                          STARFLUX_DESKTOP_START_BIN=str(helper))
        command = [probe, "starport", "--start-starflux-session", "flux-a"]
        for search in (None, f"{self.base}:{approved}"):
            if search:
                os.environ["STARSCREEN_PORT_PATH"] = search
            env = port.environment(root)
            self.assertEqual(env["STARFLUX_DESKTOP_START_BIN"], str(helper))
            subprocess.run(command, env=env, check=True, timeout=5)
        disabled = approved / "disabled"
        disabled.touch()
        for bad in ("", stale.name, str(approved / "missing"), str(disabled), str(flux)):
            with patch.dict(os.environ, STARFLUX_DESKTOP_START_BIN=bad), \
                 self.assertRaisesRegex(ValueError, "STARFLUX_DESKTOP_START_BIN"):
                port.environment(root)
            failed = subprocess.run(command, env=dict(env, STARFLUX_DESKTOP_START_BIN=bad),
                                    capture_output=True, timeout=5)
            self.assertNotEqual(failed.returncode, 0)
            self.assertIn(b"STARFLUX_DESKTOP_START_BIN", failed.stderr)
        self.assertEqual((root / "broker").read_text().splitlines(), ["unset", search])
        self.assertEqual((root / "started").read_text().splitlines(), [f"{helper} --session flux-a"] * 2)

    def test_invalid(self):
        for name in ("", "..", "../escape", "a/b", "x" * 33):
            with self.assertRaises(ValueError):
                port.workspace(name)
        with self.assertRaises(ValueError):
            port.environment(port.workspace("missing"))


if __name__ == "__main__":
    unittest.main()
