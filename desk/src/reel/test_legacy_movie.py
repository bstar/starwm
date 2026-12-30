import json
import tempfile
import unittest
from pathlib import Path
from legacy_movie import Observer, encode_details


class PassiveMovieTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.library = self.root/'movies'; self.library.mkdir()
        self.source = self.library/'Movie 1994.mp4'; self.source.touch()
        self.proc = self.root/'proc'; self.proc.mkdir()
        self.server = self.proc/'123'; (self.server/'task/123').mkdir(parents=True)
        (self.server/'stat').write_text('123 (server) '+' '.join(['S']+['0']*18+['100']))
        (self.server/'cmdline').write_bytes(b'starscreen\0--tv-serve\0--movies\0'+bytes(self.library)+b'\0')
        (self.server/'task/123/children').write_text('456')
        self.child = self.proc/'456'; self.child.mkdir()
        (self.child/'exe').symlink_to('/usr/bin/ffmpeg')
        self.arguments = ['ffmpeg','-ss','12','-i',str(self.source),'-t','6','-vf','scale=1280:696,setsar=1','-r','23.976','-c:v','libx265','-b:v','2800k','-f','mp4','/tmp/output']
        self.write_args()
        self.now = 100.
        self.probes = []
        self.observer = Observer(self.proc, lambda:self.now, self.metadata)

    def tearDown(self): self.temp.cleanup()

    def metadata(self, path):
        self.probes.append(path)
        return {'title':'Movie','width':1280,'height':696}

    def write_args(self): (self.child/'cmdline').write_bytes(b'\0'.join(s.encode() for s in self.arguments)+b'\0')

    def snapshot(self): return self.observer.enrich({'pid':123})['application']

    def test_real_encoder_fields_are_shown_without_invented_transfer_totals(self):
        app = self.snapshot(); movie = app['movies'][0]
        self.assertEqual(movie['segment_start_seconds'],12)
        self.assertEqual(movie['encoding_jobs'],1)
        self.assertEqual(app['hls']['movies'][0]['qualities'][0]['bitrate_bps'],2800000)
        self.assertIsNone(movie['bytes']); self.assertIsNone(movie['active_transfers'])
        self.assertNotIn(str(self.library),json.dumps(app))
        self.assertFalse(app['controls_supported'])
        self.snapshot(); self.assertEqual(self.probes,[self.source])

    def test_movie_survives_between_chunks_then_expires(self):
        self.snapshot()
        (self.server/'task/123/children').write_text('')
        self.now += 6
        movie = self.snapshot()['movies'][0]
        self.assertEqual(movie['encoding_jobs'],0)
        self.assertEqual(movie['last_activity_seconds'],6)
        self.now += 91
        self.assertEqual(self.snapshot()['movies'],[])

    def test_sources_outside_the_servers_library_are_never_probed(self):
        other = self.root/'private.mp4'; other.touch()
        self.arguments[self.arguments.index('-i')+1] = str(other); self.write_args()
        self.assertEqual(self.snapshot()['movies'],[])
        self.assertEqual(self.probes,[])

    def test_unrelated_process_and_unsupported_encoder_are_ignored(self):
        (self.child/'exe').unlink(); (self.child/'exe').symlink_to('/usr/bin/bash')
        self.assertEqual(self.snapshot()['movies'],[])
        self.arguments[self.arguments.index('-c:v')+1]='arbitrary-command'
        self.assertIsNone(encode_details(self.arguments))

if __name__=='__main__': unittest.main()
