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
