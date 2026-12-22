"""Run with nix shell nixpkgs#transmission_4 -c unshare -Urn bash -c 'ip link set lo up && python3 tests/starvpn.py'."""

import runpy, subprocess, time, tempfile, os
from pathlib import Path

if set(os.listdir("/sys/class/net")) != {"lo"} and any(
    "lo:" not in l for l in Path("/proc/net/dev").read_text().splitlines()[2:]
):
    raise SystemExit("Use an isolated network namespace")
with tempfile.TemporaryDirectory() as root:
    os.environ["HOME"] = root
    m = runpy.run_path(str(Path(__file__).resolve().parents[1] / "bin/starvpn"))
    src = Path(root) / "sample"
    src.mkdir()
    for name in ("one", "two"):
        (src / name).write_bytes(os.urandom(50000))
    f = str(src) + ".torrent"
    subprocess.run(
        [
            "transmission-create",
            "-o",
            f,
            "-t",
            "http://127.0.0.1:12345/announce",
            str(src),
        ],
        check=True,
    )
    d = m["launch"]()
    try:
        time.sleep(1)
        c = m["Client"]()
        c.apply(["add", f])
        time.sleep(1)
        t = c.snapshot()[0]
        k = t["hashString"]
        print(t["name"], len(t["files"]))
        for op, n in [("high", 1), ("low", -1), ("skip", -2), ("normal", 0)]:
            c.apply([op, k, 0])
            assert c.snapshot()[0]["files"][0]["priority"] == n
        for op in ("pause", "resume", "verify"):
            c.apply([op, k])
        print("Controls passed")
    finally:
        d.terminate()
        d.wait()
