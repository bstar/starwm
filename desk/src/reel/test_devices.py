import json
import tempfile
import unittest
from pathlib import Path
from devices import Devices


class DeviceTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.proc = Path(self.temp.name)
        self.process = self.proc/'123'; self.process.mkdir()
        self.calls = []
        self.now = 0
        self.devices = Devices(self.proc,self.lookup,lambda:self.now)

    def test_attachment_filter(self):
        self.environment(b'SSH_CONNECTION=192.168.86.45 51050 192.168.86.57 22\0')
        (self.process/'comm').write_text('starreel\n')
        cmd = self.process/'cmdline'
        cmd.write_bytes(b'starreel\0attach\0')
        self.assertEqual(self.devices.attachments(1)[0]['address'], '192.168.86.45')
        self.assertEqual(self.devices.attachments(0), [])
        for args in (b'starreel\0serve\0', b'starreel\0attach\0--state-dir\0/tmp/test\0'):
            cmd.write_bytes(args)
            self.assertEqual(self.devices.attachments(1), [])

    def tearDown(self): self.temp.cleanup()

    def lookup(self, address):
        self.calls.append(address)
        return 'Master-Bedroom-6.local'

    def environment(self, value): (self.process/'environ').write_bytes(value)

    def test_ssh_peer_is_named_and_lookup_is_cached_without_exposing_other_environment(self):
        self.environment(b'SECRET=not-for-display\0SSH_CONNECTION=192.168.86.45 51050 192.168.86.57 22\0')
        device = self.devices.identify(123)
        self.assertEqual(device['name'],'Master Bedroom 6')
        self.assertEqual(device['address'],'192.168.86.45')
        self.assertEqual(device['connection'],'SSH')
        self.assertNotIn('not-for-display',json.dumps(device))
        self.devices.identify(123)
        self.assertEqual(self.calls,['192.168.86.45'])
        self.now=601
        self.devices.identify(123)
        self.assertEqual(len(self.calls),2)

    def test_ipv6_client_address_is_supported(self):
        self.environment(b'SSH_CLIENT=2001:db8::a 51050 22\0')
        self.assertEqual(self.devices.identify(123)['address'],'2001:db8::a')

    def test_unidentified_local_clients_are_not_invented(self):
        self.environment(b'OTHER=value\0')
        self.assertIsNone(self.devices.identify(123))
        self.assertEqual(self.calls,[])
        self.assertIsNone(self.devices.identify(None))

    def test_invalid_peer_data_never_reaches_a_name_lookup(self):
        for value in [b'--help 1 192.168.0.1 22',b'192.168.0.1 nope 192.168.0.2 22',b'192.168.0.1 22',b'192.168.0.1 70000 192.168.0.2 22']:
            self.environment(b'SSH_CONNECTION='+value+b'\0')
            self.assertIsNone(self.devices.identify(123))
        self.assertEqual(self.calls,[])

if __name__=='__main__': unittest.main()
