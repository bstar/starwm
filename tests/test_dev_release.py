"""Exercise the Creator release gate with fake Cargo artifacts in a disposable HOME."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


LAUNCHER = Path(__file__).resolve().parents[1] / "bin/starwm-dev"


class ReleaseGate(unittest.TestCase):
    def setUp(self):
        self.repo = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.release = self.repo / "target/nix/release"
        self.release.mkdir(parents=True)
        (self.repo / "desk/src").mkdir(parents=True)
        (self.repo / "desk/src/lib.rs").touch()
        (self.repo / "shell.nix").touch()
        self.script(self.repo / "nix-shell", 'exec bash -c "$2"')
        self.script(self.repo / "cargo", 'cat "$HOME/messages"')
        self.script(self.release / "starwm", 'test "$1" = --help')
        for name in ("libstarwm.so", "libstarwm_desk.so"):
            (self.release / name).write_text(name)
        self.artifacts = {}
        for file in ("starwm", "libstarwm.so", "libstarwm_desk.so", "smithay"):
            self.artifacts[file] = dict(reason="compiler-artifact",
                target=dict(name=file, kind=["lib"]), profile=dict(opt_level="2", debug_assertions=False),
                filenames=[] if file == "smithay" else [str(self.release / file)])
        self.root = self.repo / ".local/share/playtronics/starwm-dev"
        self.root.mkdir(parents=True)
        (self.root / "enabled").touch()

    def script(self, path, body):
        path.write_text("#!/usr/bin/env bash\n" + body + "\n")
        path.chmod(0o755)

    def command(self, action):
        (self.repo / "messages").write_text("".join(json.dumps(v) + "\n" for v in self.artifacts.values()))
        env = dict(HOME=str(self.repo), PATH=str(self.repo) + ":" + os.environ["PATH"])
        return subprocess.run(["bash", LAUNCHER, action], env=env, cwd=self.repo,
                              text=True, capture_output=True, timeout=10)

    def test_invalid_profile_cannot_stage(self):
        for file, profile in [("libstarwm.so", {"debug_assertions": True}),
                              ("smithay", {"opt_level": "0"}),
                              ("libstarwm_desk.so", {"opt_level": "0"})]:
            with self.subTest(file=file):
                old = self.artifacts[file]["profile"].copy()
                self.artifacts[file]["profile"].update(profile)
                result = self.command("update")
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("unoptimized STAR/WM artifacts: " + file, result.stderr)
                self.assertFalse((self.root / "current").is_symlink())
                self.artifacts[file]["profile"] = old

    def test_missing_metadata_stops_build(self):
        del self.artifacts["smithay"]
        self.assertNotEqual(self.command("build").returncode, 0)
        self.assertFalse((self.release / "release.sha256").exists())

    def test_prebuild_and_modified_refresh(self):
        result = self.command("build")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((self.root / "current").is_symlink())
        self.assertTrue((self.release / "release.sha256").is_file())
        (self.release / "libstarwm_desk.so").write_text("replaced")
        result = self.command("refresh")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("changed release artifacts", result.stderr)


if __name__ == "__main__":
    unittest.main()
