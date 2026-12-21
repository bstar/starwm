"""A single short-lived, serialized panel request. Never runs on the WM thread."""

import json
import subprocess
import sys

import audio


def snapshot(action="read", value=None):
    devices = audio.sinks()
    default = audio.default()
    inputs = {
        s["name"]: s
        for s in json.loads(audio.run("pactl", "-f", "json", "list", "sources"))
        if not s["name"].endswith(".monitor")
    }
    source = audio.run("pactl", "get-default-source") if inputs else None
    mic = inputs.get(source, {})
    data = audio.profiles()
    eq = devices.pop(audio.SINK, None)
    target = data.get("target") if eq else default
    active = eq is not None and default == audio.SINK and target in devices
    bypass = audio.bypassed(eq)
    device = target if active else default
    if action == "source":
        if value not in inputs:
            raise ValueError("Input disconnected")
        audio.run("pactl", "set-default-source", value)
    elif action in ("mic_mute", "mic_volume"):
        if source not in inputs:
            raise ValueError("Select a microphone first")
        if action == "mic_mute":
            audio.run("pactl", "set-source-mute", source, "toggle")
        else:
            audio.run(
                "pactl", "set-source-volume", source, f"{min(100, max(0, int(value)))}%"
            )
    elif action == "route":
        if value not in devices:
            raise ValueError("Output disconnected")
        if eq:
            audio.disable(value)
        audio.run("pactl", "set-default-sink", value)
    elif action == "power":
        if eq:
            audio.disable(target)
        else:
            data["target"] = default
            audio.write(audio.ROOT / "profiles.json", json.dumps(data, indent=2))
            audio.enable(default, audio.controls(data["items"][data["index"]])[0])
    elif action in ("mute", "volume"):
        if device not in devices:
            raise ValueError("Choose an available output")
        if action == "mute":
            audio.run("pactl", "set-sink-mute", device, "toggle")
        else:
            audio.run(
                "pactl", "set-sink-volume", device, f"{min(100, max(0, int(value)))}%"
            )
    elif action in ("profile", "band"):
        if action == "profile":
            data["index"] = next(
                i for i, p in enumerate(data["items"]) if p["name"] == value
            )
        profile = data["items"][data["index"]]
        if action == "band":
            if profile["name"] != value["profile"]:
                raise ValueError("Profile changed")
            i = value["index"]
            b = profile["bands"][i]
            profile["bands"][i] = audio.band(**(b | value["edit"]))
        audio.write(audio.ROOT / "profiles.json", json.dumps(data, indent=2))
        if active and not bypass:
            audio.update(eq["properties"]["object.id"], audio.controls(profile)[0])
    elif action != "read":
        raise ValueError("Unknown control")
    if action != "read":
        return snapshot()

    dev = devices.get(device, {})
    profile = data["items"][data["index"]]
    filters = [audio.coeff(b) for b in profile["bands"]]
    return {
        "inputs": [[n, d["description"]] for n, d in inputs.items()],
        "input": mic.get("description", "Select input" if inputs else "No microphone"),
        "mic_volume": round(
            max((c["value"] for c in mic.get("volume", {}).values()), default=0)
            * 100
            / 65536
        ),
        "mic_mute": mic.get("mute", False),
        "outputs": [[n, d["description"]] for n, d in devices.items()],
        "output": dev.get("description", "Select output"),
        "volume": round(
            max((c["value"] for c in dev.get("volume", {}).values()), default=0)
            * 100
            / 65536
        ),
        "mute": dev.get("mute", False),
        "enabled": eq is not None,
        "bypassed": bypass,
        "active": active,
        "names": [p["name"] for p in data["items"]],
        "name": profile["name"],
        "bands": profile["bands"],
        "trim": audio.controls(profile)[1],
        "curve": [
            round(audio.response(filters, 20 * 1000 ** (i / 216)), 2)
            for i in range(217)
        ],
    }


if __name__ == "__main__":
    try:
        print(json.dumps(snapshot(*json.loads(sys.argv[1]))))
    except (
        OSError,
        RuntimeError,
        ValueError,
        KeyError,
        IndexError,
        StopIteration,
        subprocess.SubprocessError,
    ) as exc:
        print(json.dumps({"error": str(exc)[:160] or "Audio state changed"}))
