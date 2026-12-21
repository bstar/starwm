import unittest

import audio


class AudioTests(unittest.TestCase):
    def test_bell_center_and_auto_trim(self):
        bands = [audio.band(1000, 6), audio.band(1000, 3)]
        self.assertAlmostEqual(audio.response(list(map(audio.coeff, bands)), 1000), 9)
        params, gain = audio.controls({"bands": bands, "gain": 0})
        self.assertLessEqual(gain, -9)
        self.assertGreater(gain, -9.2)
        self.assertEqual(params["eq19:b0"], 1)
        self.assertEqual(params["eq19:a1"], 0)

    def test_bypass_and_shelves(self):
        self.assertEqual(audio.coeff(audio.band(db=12, on=False)), audio.FLAT)
        for kind, f in (("low_shelf", 20), ("high_shelf", 20000)):
            filt = audio.coeff(audio.band(1000, -6, 0.707, kind))
            self.assertAlmostEqual(audio.response([filt], f), -6, places=2)

    def test_cut_and_notch(self):
        for kind, hz in (("low_cut", 20), ("high_cut", 20000), ("notch", 1000)):
            b = audio.band(1000, 0, 0.707, kind)
            self.assertLess(audio.response([audio.coeff(b)], hz), -40)


class RestoreTests(unittest.TestCase):
    def setUp(self):
        import tempfile
        from pathlib import Path
        from unittest.mock import patch

        self.root = self.enterContext(tempfile.TemporaryDirectory())
        self.enterContext(patch.object(audio, "ROOT", Path(self.root)))
        self.enterContext(patch.dict(audio.os.environ, XDG_RUNTIME_DIR=self.root))
        self.enterContext(patch.object(audio.time, "sleep"))
        self.sinks = self.enterContext(patch.object(audio, "sinks"))
        self.enable = self.enterContext(patch.object(audio, "enable"))
        self.profile = {"bands": [audio.band(440, 2)], "gain": -4}
        self.enterContext(patch.object(audio, "profiles", return_value={
            "target": "dac", "items": [{}, self.profile], "index": 1,
        }))

    def test_waits_for_matching_device_and_uses_selected_profile(self):
        audio.remember("dac")
        self.sinks.side_effect = [RuntimeError(), {"speakers": {}}, {"dac": {}}]
        audio.restore(3)
        self.enable.assert_called_once_with("dac", audio.controls(self.profile)[0])

    def test_off_missing_and_already_running_do_not_reroute(self):
        audio.remember("dac")
        self.sinks.return_value = {"speakers": {}}
        audio.restore(1)
        self.sinks.return_value = {"dac": {}, audio.SINK: {}}
        audio.restore(1)
        audio.remember(None)
        self.sinks.return_value = {"dac": {}}
        audio.restore(1)
        self.enable.assert_not_called()

    def test_temporary_bypass_belongs_to_one_filter(self):
        audio.write(audio.bypass_mark(), "12")
        self.assertTrue(audio.bypassed({"properties": {"object.serial": 12}}))
        self.assertFalse(audio.bypassed({"properties": {"object.serial": 13}}))
