"""Identify the SSH client owning a movie service without opening its streams."""
import ipaddress
import os
from pathlib import Path
import re
import subprocess
import time


def hostname(address):
    """Bounded mDNS/DNS lookup. IP addresses are validated before invocation."""
    address = str(ipaddress.ip_address(address))
    for executable, arguments in [('avahi-resolve-address',[address]),('getent',['hosts',address])]:
        try:
            result = subprocess.run([executable,*arguments],capture_output=True,text=True,timeout=.5,check=True)
            fields = result.stdout.splitlines()[0].split()
            name = fields[1].rstrip('.')
            if len(name)<=253 and re.fullmatch(r'[\w.-]+',name) and name!=address:
                return name
        except (OSError,ValueError,IndexError,subprocess.SubprocessError):
            pass
    return None


class Devices:
    def __init__(self, proc=Path('/proc'), lookup=hostname, clock=time.monotonic):
        self.proc, self.lookup, self.clock = Path(proc), lookup, clock
        self.cache = {}

    def identify(self, pid):
        try:
            process = self.proc / str(int(pid))
            if process.stat().st_uid != os.getuid():
                return None
            with (process/'environ').open('rb') as file:
                # Select the connection keys only; never return the environment.
                entries = file.read(131072).split(b'\0')
            connection = next((e.split(b'=',1)[1].decode('ascii') for e in entries if e.startswith(b'SSH_CONNECTION=')),None)
            if connection:
                fields = connection.split()
                if len(fields)!=4 or not all(0<int(fields[i])<=65535 for i in (1,3)):
                    return None
                ipaddress.ip_address(fields[2])
                address = str(ipaddress.ip_address(fields[0]))
            else:
                connection = next((e.split(b'=',1)[1].decode('ascii') for e in entries if e.startswith(b'SSH_CLIENT=')),None)
                if not connection:
                    return None
                fields = connection.split()
                if len(fields)!=3 or not all(0<int(fields[i])<=65535 for i in (1,2)):
                    return None
                address = str(ipaddress.ip_address(fields[0]))
        except (OSError,ValueError,UnicodeError,TypeError):
            return None
        now = self.clock()
        cached = self.cache.get(address)
        if not cached or now>=cached['expires']:
            name = self.lookup(address)
            if len(self.cache)>=64:
                self.cache.pop(next(iter(self.cache)))
            cached = self.cache[address] = {'hostname':name,'expires':now+(600 if name else 30)}
        name = cached['hostname']
        return {'name':name.removesuffix('.local').removesuffix('.lan').replace('-',' ') if name else address,
                'hostname':name,'address':address,'connection':'SSH','identity_source':'SSH client address'}

    def attachments(self, limit):
        """Only the default REEL service's SSH attachments, never other SSH logins."""
        clients = []
        for process in self.proc.iterdir():
            if len(clients) >= min(limit, 8):
                break
            if not process.name.isdecimal():
                continue
            try:
                if process.stat().st_uid != os.getuid() or (process/'comm').read_text().strip() != 'starreel':
                    continue
                if (process/'cmdline').read_bytes().split(b'\0')[1:] != [b'attach', b'']:
                    continue
                device = self.identify(process.name)
                if device:
                    clients.append(device)
            except OSError:
                continue
        return sorted(clients, key=lambda device: device['address'])
