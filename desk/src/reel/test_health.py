from pathlib import Path
import os
import tempfile
import unittest
from health import Health


class HealthTests(unittest.TestCase):
    def test_bursts_idle_reset_and_errors(self):
        monitor = Health()
        movie = dict(id='one', bytes=0)
        server = dict(epoch='a', metrics=dict(errors=3))
        first = monitor.update(server, [movie], 10)
        self.assertEqual(first['recent_errors'], 0)
        self.assertNotIn('mbps', movie)
        server['metrics']['errors'] += 1
        movie = dict(id='one', bytes=2_000_000)
        self.assertEqual(monitor.update(server, [movie], 12)['recent_errors'], 1)
        self.assertEqual(movie['mbps'], 8.0)
        monitor.update(server, [movie], 14)
        self.assertEqual(movie['mbps'], 4.0)
        self.assertEqual(movie['rates'], [8.0, 0.0])
        server['epoch'] = 'b'
        movie = dict(id='one', bytes=900)
        self.assertEqual(monitor.update(server, [movie], 16)['recent_errors'], 0)
        self.assertNotIn('mbps', movie)

    def test_worker_cpu_and_cache(self):
        with tempfile.TemporaryDirectory() as root:
            proc = Path(root)
            task = proc/'1/task/2'
            task.mkdir(parents=True)
            (task/'children').write_text('3 ')
            job = proc/'3'
            job.mkdir()
            (job/'comm').write_text('ffmpeg\n')
            (job/'cmdline').write_bytes(b'ffmpeg\0-i\0/private/movie.mkv\0')
            server = dict(pid=1, application=dict(hls=dict(movies=[
                dict(id='one', movie='movie.mkv', cached_segments=10, cache_bytes=1024)])))
            monitor = Health()
            for t, state in enumerate(['R', 'T']):
                fields = [state, '1'] + ['0']*18
                fields[11] = str(t*os.sysconf('SC_CLK_TCK')*3)
                (job/'stat').write_text('3 (ffmpeg) '+' '.join(fields))
                movie = dict(id='one', mode='HLS')
                monitor.update(server, [movie], t, proc)
                self.assertEqual(movie['held'], t == 1)
            self.assertEqual(movie['cores'], 3)
            self.assertEqual(movie['segments'], 10)
            self.assertNotIn('/private', str(movie))
