import importlib.util
import json
import os
from pathlib import Path
import socket
import tempfile
import threading
import unittest

spec = importlib.util.spec_from_file_location('bridge', Path(__file__).with_name('bridge.py'))
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)


class BridgeTests(unittest.TestCase):
    def test_movie_activity_window(self):
        movies = [{'active_transfers': 3, 'last_activity_seconds': 100},
                  {'active_transfers': 0, 'last_activity_seconds': 90},
                  {'active_transfers': 0, 'last_activity_seconds': 91}]
        self.assertEqual(bridge.recent_movies({'movies': movies}), movies[:2])
        self.assertEqual(bridge.recent_movies({}), [])

    def setUp(self):
        self.root = tempfile.TemporaryDirectory(prefix='star-ctl-test-', dir='/tmp')
        self.runtime = Path(self.root.name)
        self.folder = self.runtime / 'starcore-starscreen'
        self.folder.mkdir(mode=0o700)
        self.path = self.folder / 'fixture.ctl'
        self.server = socket.socket(socket.AF_UNIX)
        self.server.bind(str(self.path))
        self.path.chmod(0o600)
        self.server.listen(1)

    def tearDown(self):
        self.server.close()
        self.root.cleanup()

    def serve(self, response):
        def worker():
            stream, _ = self.server.accept()
            with stream:
                data = stream.recv(65536)
                self.message = json.loads(data)
                stream.sendall(json.dumps(response).encode() + b'\n')
        thread = threading.Thread(target=worker)
        thread.start()
        return thread

    def test_discovery_reads_only_management_and_preserves_identity(self):
        scene = socket.socket(socket.AF_UNIX)
        scene.bind(str(self.path.with_suffix('.sock')))
        scene.listen(1)
        scene.settimeout(.02)
        try:
            worker = self.serve({'version': 1, 'ok': True, 'epoch': 'original', 'connected': True,
                                 'session': 'fixture', 'application': {'recording': 'recording'}})
            snapshot = bridge.discover(self.runtime)
            worker.join()
            self.assertEqual(snapshot['connections'], 1)
            self.assertEqual(snapshot['recordings'], 1)
            self.assertEqual(snapshot['sessions'][0]['epoch'], 'original')
            self.assertEqual(self.message, {'version': 1, 'op': 'status'})
            with self.assertRaises(TimeoutError): scene.accept()
        finally:
            scene.close()

    def test_apply_keeps_epoch_and_reports_rejections(self):
        worker = self.serve({'version': 1, 'ok': False, 'error': 'Session changed'})
        response = bridge.request(self.path, {'version': 1, 'epoch': 'retired', 'op': 'apply',
                                             'settings': {'stream': {'max_fps': 30}}}, self.runtime)
        worker.join()
        self.assertFalse(response['ok'])
        self.assertEqual(self.message['epoch'], 'retired')
        self.assertEqual(self.message['settings']['stream']['max_fps'], 30)

    def test_arbitrary_paths_symlinks_and_public_permissions_are_rejected(self):
        for path in [self.path.with_suffix('.sock'), self.runtime / 'wrong' / 'file.ctl']:
            with self.assertRaises(ValueError): bridge.validate_endpoint(path, self.runtime)
        link = self.folder / 'linked.ctl'
        link.symlink_to(self.path)
        with self.assertRaises(ValueError): bridge.validate_endpoint(link, self.runtime)
        self.path.chmod(0o666)
        with self.assertRaises(ValueError): bridge.validate_endpoint(self.path, self.runtime)
        self.path.chmod(0o600)
        self.folder.chmod(0o755)
        with self.assertRaises(ValueError): bridge.validate_endpoint(self.path, self.runtime)

    def test_offline_and_legacy_sessions_never_claim_a_live_connection(self):
        self.server.close()
        self.path.unlink()
        scene = socket.socket(socket.AF_UNIX)
        scene.bind(str(self.folder / ('starscreen-' + str(os.getpid()) + '.sock')))
        scene.listen(1)
        try:
            snapshot = bridge.discover(self.runtime)
            self.assertEqual(snapshot['connections'], 0)
            self.assertEqual(len(snapshot['sessions']), 1)
            self.assertFalse(snapshot['sessions'][0]['managed'])
        finally:
            scene.close()

    def test_older_graphical_paths_are_detected_without_attaching_and_stale_paths_are_skipped(self):
        self.server.close()
        self.path.unlink()
        folder = self.runtime / 'staramp' / 'graphical'
        folder.mkdir(parents=True, mode=0o700)
        scene = socket.socket(socket.AF_UNIX)
        scene.bind(str(folder / 'player.sock'))
        scene.listen(1)
        client = socket.socket(socket.AF_UNIX)
        client.connect(str(folder / 'player.sock'))
        peer, _ = scene.accept()
        scene.settimeout(.02)
        try:
            snapshot = bridge.discover(self.runtime)
            self.assertEqual(snapshot['connections'], 1)
            self.assertEqual(snapshot['sessions'][0]['application_id'], 'staramp')
            self.assertTrue(snapshot['sessions'][0]['connected'])
            with self.assertRaises(TimeoutError): scene.accept()
        finally:
            peer.close(); client.close(); scene.close()
        self.assertEqual(bridge.discover(self.runtime)['sessions'], [])

    def test_http_services_are_found_without_connecting_or_exposing_bootstrap_credentials(self):
        proc = self.runtime / 'proc'
        (proc / 'net').mkdir(parents=True)
        (proc / 'net/tcp').write_text('header\n0: 0100007F:1F90 00000000:0000 0A 0 0 0 1000 0 123\n')
        process = proc / '12345'
        (process / 'fd').mkdir(parents=True)
        (process / 'exe').symlink_to(self.runtime / 'bin/starscreen')
        (process / 'cmdline').write_bytes(b'starscreen\0--tv-serve\0--token\0private-bootstrap-secret\0')
        (process / 'fd/4').symlink_to('socket:[123]')
        services = bridge.http_backends(proc)
        self.assertEqual(len(services), 1)
        self.assertEqual(services[0]['pid'], 12345)
        self.assertFalse(services[0]['connected'])
        self.assertIn('8080', services[0]['application']['status'])
        self.assertNotIn('private-bootstrap-secret', json.dumps(services))


if __name__ == '__main__': unittest.main()
