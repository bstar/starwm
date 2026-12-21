"""STAR/SOUND. The PipeWire client owns DSP and stays alive without the editor."""

import cmath
import json
import math
import os
import subprocess
import time
from pathlib import Path

SINK = "star.sound.eq"
UNIT = "star-sound-eq"
ROOT = Path(os.getenv("XDG_STATE_HOME", Path.home() / ".local/state")) / "starwm/sound"
STUDIO = (
    Path(os.getenv("XDG_CONFIG_HOME", Path.home() / ".config"))
    / "aquafire-studio/headphones.json"
)
KINDS = {
    "bell": "Bell",
    "low_shelf": "Low shelf",
    "high_shelf": "High shelf",
    "low_cut": "High pass",
    "high_cut": "Low pass",
    "notch": "Notch",
}
RATE = 48000
MAX = 20
KEYS = ("b0", "b1", "b2", "a0", "a1", "a2")
FLAT = (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)


def write(path, value):
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    tmp = path.with_suffix(f".{os.getpid()}.tmp")
    tmp.write_text(value)
    tmp.replace(path)


def band(hz=1000, db=0, q=1.4, kind="bell", on=True):
    if kind not in KINDS or not all(map(math.isfinite, (hz, db, q))):
        raise ValueError("Invalid filter")
    return {
        "hz": min(20000, max(20, hz)),
        "db": min(24, max(-24, db)),
        "q": min(20, max(0.1, q)),
        "kind": kind,
        "on": bool(on),
    }


def profiles():
    file = ROOT / "profiles.json"
    if file.exists():
        return json.loads(file.read_text())
    items = []
    if STUDIO.exists():
        for item in json.loads(STUDIO.read_text())["list"][:40]:
            eq = item["eq"]
            items.append(
                {
                    "name": item["name"],
                    "gain": min(0, max(-30, eq.get("gain_db", 0))),
                    "bands": [band(**b) for b in eq["bands"][:MAX]],
                }
            )
    items.append(
        {
            "name": "Flat",
            "gain": 0,
            "bands": [band(h) for h in (32, 80, 250, 1000, 3000, 8000, 16000)],
        }
    )
    return {"items": items, "index": 0}


def coeff(b):
    if not b["on"]:
        return FLAT
    w = math.tau * b["hz"] / RATE
    c = math.cos(w)
    a = math.sin(w) / (2 * b["q"])
    g = 10 ** (b["db"] / 40)
    k = b["kind"]
    if k == "bell":
        values = (1 + a * g, -2 * c, 1 - a * g, 1 + a / g, -2 * c, 1 - a / g)
    elif k in ("low_shelf", "high_shelf"):
        sign = 1 if k == "low_shelf" else -1
        t, u, v = g + 1, g - 1, 2 * math.sqrt(g) * a
        m, n = t - sign * u * c, t + sign * u * c
        values = (
            g * (m + v),
            2 * g * (sign * u - t * c),
            g * (m - v),
            n + v,
            -2 * (sign * u + t * c),
            n - v,
        )
    else:
        num = {
            "low_cut": ((1 + c) / 2, -1 - c, (1 + c) / 2),
            "high_cut": ((1 - c) / 2, 1 - c, (1 - c) / 2),
            "notch": (1, -2 * c, 1),
        }[k]
        values = (*num, 1 + a, -2 * c, 1 - a)
    return tuple(x / values[3] for x in values)


def response(filters, hz):
    z = cmath.exp(-1j * math.tau * hz / RATE)
    return sum(
        20
        * math.log10(max(1e-8, abs((a + b * z + c * z * z) / (1 + e * z + f * z * z))))
        for a, b, c, _, e, f in filters
    )


def controls(profile):
    filters = [coeff(b) for b in profile["bands"]]
    # Reserve headroom for overlapping boosts, including narrow resonances.
    freqs = [20 * 1000 ** (i / 768) for i in range(769)] + [
        b["hz"] for b in profile["bands"]
    ]
    peak = max(response(filters, f) for f in freqs)
    gain = min(profile["gain"], -math.ceil(max(0, peak) * 10) / 10)
    params = {"trim:Mult": 10 ** (gain / 20)}
    for i in range(MAX):
        for key, val in zip(KEYS, filters[i] if i < len(filters) else FLAT):
            params[f"eq{i}:{key}"] = val
    return params, gain


def config(target, params):
    nodes = [
        {
            "type": "builtin",
            "name": "trim",
            "label": "linear",
            "control": {"Mult": params["trim:Mult"], "Add": 0.0},
        }
    ]
    links = []
    for i in range(MAX):
        name = f"eq{i}"
        links.append({"output": nodes[-1]["name"] + ":Out", "input": name + ":In"})
        values = {k: params[name + ":" + k] for k in KEYS}
        nodes.append(
            {
                "type": "builtin",
                "name": name,
                "label": "bq_raw",
                "config": {"coefficients": [dict(rate=RATE, **values)]},
            }
        )
    args = {
        "node.description": "STAR/SOUND · Headphones",
        "audio.channels": 2,
        "audio.rate": RATE,
        "audio.position": ["FL", "FR"],
        "filter.graph": {"nodes": nodes, "links": links},
        "capture.props": {
            "node.name": SINK,
            "media.class": "Audio/Sink",
            "priority.session": 1,
        },
        "playback.props": {
            "node.name": SINK + ".out",
            "node.passive": True,
            "target.object": target,
            "node.dont-fallback": True,
            "node.dont-reconnect": True,
        },
    }
    modules = [
        {"name": "libpipewire-module-" + m}
        for m in ("protocol-native", "client-node", "adapter")
    ]
    modules.append({"name": "libpipewire-module-filter-chain", "args": args})
    return (
        "context.spa-libs = { audio.convert.* = audioconvert/libspa-audioconvert support.* = support/libspa-support }\ncontext.modules = [\n"
        + "\n".join(
            "{ name = "
            + m["name"]
            + (" args = " + json.dumps(args, ensure_ascii=False) if "args" in m else "")
            + " }"
            for m in modules
        )
        + "\n]\n"
    )


def run(*cmd):
    result = subprocess.run(cmd, capture_output=True, text=True, timeout=4, check=False)
    if result.returncode:
        raise RuntimeError(result.stderr.strip() or cmd[0] + " failed")
    return result.stdout.strip()


def sinks():
    return {
        s["name"]: s for s in json.loads(run("pactl", "-f", "json", "list", "sinks"))
    }


def default():
    return run("pactl", "get-default-sink")


def update(node, params):
    props = " ".join(f'"{k}" {v:.12f}' for k, v in params.items())
    reply = run(
        "pw-cli", "set-param", str(node), "Props", "{ params = [ " + props + " ] }"
    )
    if "Error" in reply:
        raise RuntimeError(reply[:180])


def remember(target):
    # Separate from profiles, which may be open in another editor.
    path = ROOT / "eq-output"
    if target:
        write(path, target)
    else:
        path.unlink(missing_ok=True)


def restore(attempts=40):
    """Wait for the saved device on login. Never apply headphones to another sink."""
    path = ROOT / "eq-output"
    for _ in range(attempts):
        if not path.exists():
            return
        target = path.read_text()
        data = profiles()
        if not target or data.get("target") != target:
            return
        try:
            devices = sinks()
        except (RuntimeError, subprocess.TimeoutExpired):
            devices = {}
        if SINK in devices:
            return
        if target in devices:
            params, _ = controls(data["items"][data["index"]])
            if path.exists() and path.read_text() == target:
                enable(target, params)
            return
        time.sleep(.5)


def bypass_mark():
    return Path(os.environ["XDG_RUNTIME_DIR"]) / "starsound-bypass"


def bypassed(eq):
    try:
        return bool(eq) and bypass_mark().read_text() == str(eq["properties"]["object.serial"])
    except (FileNotFoundError, KeyError):
        return False


def enable(target, params):
    if target == SINK or target not in sinks():
        raise ValueError("Output disconnected")
    path = ROOT / "filter.conf"
    write(path, config(target, params))
    run(
        "systemd-run",
        "--user",
        "--quiet",
        "--collect",
        "--unit=" + UNIT,
        "/usr/bin/pipewire",
        "-c",
        str(path),
    )
    try:
        for _ in range(35):
            if SINK in sinks():
                run("pactl", "set-default-sink", SINK)
                remember(target)
                return
            time.sleep(0.06)
        raise RuntimeError("PipeWire did not publish the headphone sink")
    except Exception:
        run("systemctl", "--user", "stop", UNIT)
        raise


def disable(target):
    if default() == SINK:
        if target not in sinks():
            raise RuntimeError("Select an available output first")
        run("pactl", "set-default-sink", target)
    run("systemctl", "--user", "stop", UNIT)
    remember(None)
