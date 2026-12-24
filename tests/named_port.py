"""Launch a named nested desktop or query its exact control socket."""
import fcntl
import os
from pathlib import Path
import re
import sys


def workspace(name):
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]{0,31}", name):
        raise ValueError("invalid workspace name")
    base = Path(os.environ["XDG_RUNTIME_DIR"])
    if not base.is_absolute() or base.stat().st_uid != os.getuid() or base.stat().st_mode & 0o077:
        raise ValueError("expected a private XDG_RUNTIME_DIR")
    return base / ("starwm-" + name)


def claim(root):
    root.mkdir(mode=0o700, exist_ok=True)
    if root.is_symlink() or root.stat().st_mode & 0o077:
        raise ValueError("unsafe workspace directory")
    lock = (root / "viewer.lock").open("a")
    try:
        # Process locks survive exec but cannot be kept alive by a client.
        fcntl.lockf(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        lock.close()
        raise ValueError("workspace already running") from None
    return lock


def environment(root):
    display = os.environ.get("WAYLAND_DISPLAY")
    if not display or not (root.parent / display).is_socket():
        raise ValueError("a parent Wayland socket is required")
    env = {k: os.environ[k] for k in (
        "PATH", "STARSCREEN_PORT_PATH", "SHELL", "LANG", "LD_LIBRARY_PATH", "XKB_CONFIG_ROOT",
        "FONTCONFIG_FILE", "__EGL_VENDOR_LIBRARY_FILENAMES", "LIBGL_ALWAYS_SOFTWARE",
    ) if k in os.environ}
    # Keep only explicit executable pins, never the host's session endpoints.
    for key in ("STARPORT_BIN", "STARFLUX_BIN", "STARFLUX_DESKTOP_START_BIN",
                "STARSCREEN_BIN", "STARWM_BIN"):
        if key in os.environ:
            path = Path(os.environ[key])
            if not path.is_absolute() or not path.is_file() or not os.access(path, os.X_OK):
                raise ValueError(f"{key} must name an absolute executable")
            env[key] = os.environ[key]
    helper = env.get("STARFLUX_DESKTOP_START_BIN")
    if helper and "STARFLUX_BIN" in env and os.path.samefile(helper, env["STARFLUX_BIN"]):
        raise ValueError("STARFLUX_DESKTOP_START_BIN must differ from STARFLUX_BIN")
    env.update(WAYLAND_DISPLAY=str(root.parent / display), XDG_RUNTIME_DIR=str(root),
               HOME=str(root), XDG_CONFIG_HOME=str(root / "config"),
               XDG_STATE_HOME=str(root / "state"), XDG_DATA_HOME=str(root / "data"),
               XDG_CACHE_HOME=str(root / "cache"), DBUS_SESSION_BUS_ADDRESS=f"unix:path={root}/none")
    return env


def control(root):
    sockets = [p for p in root.glob("starport-wayland-*.sock") if p.is_socket()]
    if len(sockets) != 1:
        raise ValueError("expected exactly one viewer socket")
    return str(sockets[0])


def main(args):
    if len(args) < 2 or args[0] not in ("start", "status") or (
        len(args) > 2 and (args[0] != "start" or args[2] != "--" or len(args) == 3)
    ):
        raise ValueError("usage: named_port.py start NAME [-- COMMAND ...] | status NAME")
    root = workspace(args[1])
    build = Path(os.environ["CARGO_TARGET_DIR"]) / "debug"
    star = build / "starwm"
    env = environment(root)
    env["LD_LIBRARY_PATH"] = f"{build}:{build / 'deps'}:{env['LD_LIBRARY_PATH']}"
    if args[0] == "status":
        env["STARWM_SOCKET"] = control(root)
        os.execve(star, [star, "status", "--json"], env)
    env["STARWM_PORT_NAME"] = args[1]
    with claim(root) as lock:
        os.set_inheritable(lock.fileno(), True)
        os.execve(star, [star, "wayland", "--port", *args[2:]], env)


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (KeyError, OSError, ValueError) as error:
        sys.exit(f"named port: {error}")
