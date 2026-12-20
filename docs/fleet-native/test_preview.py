"""Run with python3 -B -m unittest discover -s docs/fleet-native."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import preview


class PreviewTests(unittest.TestCase):
    def test_exact_local_checkout_and_session(self):
        with tempfile.TemporaryDirectory() as tmp:
            parent = Path(tmp).resolve()
            root = parent / "project"
            root.mkdir()
            alias = parent / "alias"
            alias.symlink_to(root)
            row = dict(directory=str(root), host=None, session="fleet", id="app")
            rows = [row, dict(row, session="other", directory=str(alias)),
                    dict(row, directory=str(parent)), dict(row, directory=None),
                    dict(row, host="remote")]
            self.assertEqual(preview.match(rows, root, "fleet"), [("fleet", "app")])
            self.assertEqual(len(preview.match(rows, root, None)), 2)
            self.assertFalse(preview.match(rows[2:], root, None))

    def test_catalog_only_reads_projects(self):
        with patch("preview.subprocess.check_output") as call:
            call.return_value = '{"ok":true,"result":{"projects":[]}}'
            self.assertEqual(preview.catalog(), [])
            call.assert_called_once()
            command = call.call_args.args[0]
            self.assertEqual(command[:2], ["starflux", "--api"])
            self.assertEqual(json.loads(command[2])["method"], "projects.list")

    def test_prompts_stop_at_discovery(self):
        for task in preview.TASKS:
            text = preview.prompt(task)
            self.assertIn("First assignment", text)
            self.assertIn("native-only application UI", text)
            self.assertIn("Retire Kitty and text-cell presenters", text)
            self.assertIn("real shell and agent PTYs", text)
            self.assertIn("Stop after reporting", text)
            self.assertNotIn("First implementation", text)
            self.assertLess(len(text.encode()), 32768)
            if task != "handoffs":
                self.assertIn("Design review", text)


if __name__ == "__main__":
    unittest.main()
