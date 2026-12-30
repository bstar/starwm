#!/usr/bin/env python3
"""Bounded local session discovery. Never connects to a graphical session socket."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import socket
import stat
import sys
import time
from legacy_movie import Observer
from devices import Devices

OBSERVER = Observer()
DEVICES = Devices()

VERSION = 1
MAX_RESPONSE = 1024 * 1024
MAX_REQUEST = 32 * 1024


def runtime_dir():
    return Path(os.environ.get('XDG_RUNTIME_DIR', f'/tmp/starcore-{os.getuid()}'))


def validate_endpoint(path, runtime):
    path = Path(path)
    base = Path(runtime).resolve()
    named = path.parent.parent.resolve() == base and path.parent.name.startswith('starcore-')
    established = {folder.resolve() for folder, _ in legacy_folders(base, Path.home() if base == runtime_dir().resolve() else None)}
    if path.suffix != '.ctl' or not (named or path.parent.resolve() in established):
        raise ValueError('Only local STAR management sockets are supported')
    if path.is_symlink() or path.parent.is_symlink():
        raise ValueError('Management paths must not be symlinks')
    root = path.parent.stat()
    endpoint = path.lstat()
    if root.st_uid != os.getuid() or root.st_mode & 0o077 or not stat.S_ISDIR(root.st_mode):
        raise ValueError('Management directory must be private and owned by this user')
    if endpoint.st_uid != os.getuid() or not stat.S_ISSOCK(endpoint.st_mode) or endpoint.st_mode & 0o077:
        raise ValueError('Management socket must be private and owned by this user')
    return path


def request(path, message, runtime=None, timeout=0.7):
    path = validate_endpoint(path, runtime or runtime_dir())
    payload = json.dumps(message, separators=(',', ':')).encode() + b'\n'
    if len(payload) > MAX_REQUEST:
        raise ValueError('Control request exceeds limit')
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as stream:
        stream.settimeout(timeout)
        stream.connect(str(path))
        stream.sendall(payload)
        data = bytearray()
        while b'\n' not in data:
            block = stream.recv(min(65536, MAX_RESPONSE + 1 - len(data)))
            if not block:
                raise ValueError('Management connection ended without a response')
            data.extend(block)
            if len(data) > MAX_RESPONSE:
                raise ValueError('Management response exceeds limit')
        result = json.loads(data.split(b'\n', 1)[0])
        if not isinstance(result, dict) or result.get('version') != VERSION:
            raise ValueError('Unsupported management response')
        return result


def unix_connections():
    """Kernel metadata only; probing the graphical socket can steal its viewer."""
    entries = {}
    try:
        for line in Path('/proc/net/unix').read_text().splitlines()[1:]:
            fields = line.split(maxsplit=7)
            if len(fields) == 8:
                entry = entries.setdefault(fields[7], {'listening':False,'connections':0})
                entry['listening'] |= fields[3] == '00010000'
                entry['connections'] += fields[5] == '03'
    except OSError:
        pass
    return entries


def legacy_folders(base, home=None):
    folders = [(path, path.name[8:]) for path in sorted(base.glob('starcore-*'))]
    if home is not None:
        folders.append((Path(home) / '.local/state/starreel/runtime/starcore-streaming', 'streaming'))
    for name in ['starscreen','starreel','staramp','starfold','starcord','starwire']:
        folders.append((base / name / 'graphical', name))
        if home is not None:
            folders.append((Path(home) / '.local' / name / 'graphical', name))
    return folders


def http_backends(proc=Path('/proc')):
    """Find older local TV services without reading their bearer-token bootstrap."""
    sessions = []
    if not proc.exists():
        return sessions
    tcp = {}
    try:
        for line in (proc / 'net/tcp').read_text().splitlines()[1:]:
            fields = line.split()
            tcp[fields[9]] = (fields[1],fields[3])
        for process in proc.iterdir():
            if not process.name.isdecimal():
                continue
            try:
                if process.stat().st_uid != os.getuid():
                    continue
                executable = (process / 'exe').resolve().name.removesuffix(' (deleted)')
                if executable not in ('starstream','starstreams','starscreen','starreel'):
                    continue
                environment = process / 'environ'
                if environment.exists():
                    current = next((e.split(b'=',1)[1] for e in environment.read_bytes().split(b'\0') if e.startswith(b'XDG_RUNTIME_DIR=')), None)
                    if current is not None and Path(os.fsdecode(current)).resolve() != runtime_dir().resolve():
                        continue
                arguments = (process / 'cmdline').read_bytes().split(b'\0')
                if b'--tv-serve' not in arguments and executable not in ('starstream','starstreams','starreel'):
                    continue
                ports, connections = set(), 0
                for fd in (process / 'fd').iterdir():
                    try:
                        target = os.readlink(fd)
                    except OSError:
                        # HTTP descriptors close constantly during discovery.
                        continue
                    if target.startswith('socket:['):
                        address, state = tcp.get(target[8:-1], ('',''))
                        if state == '0A' and address.startswith('0100007F:'):
                            ports.add(int(address.rsplit(':',1)[1],16))
                        elif state == '01':
                            connections += 1
                if ports:
                    sessions.append({'id':'http-process:' + process.name,'session':'TV server',
                        'application_id':executable,'pid':int(process.name),'managed':False,
                        'connected':connections > 0,'connection_count':connections,'transport':'http / hls',
                        'application':{'name':'STAR/REEL','project':'Movie streaming server','status':'localhost:' + ', '.join(map(str,sorted(ports)))},
                        'error':'HTTP/HLS service is running on localhost:' + ', '.join(map(str,sorted(ports)))
                            + '. Playback continues unchanged. Movie details and controls become available on the next service connection using the updated backend.'})
            except (OSError, ValueError):
                continue
    except OSError:
        pass
    return [OBSERVER.enrich(session) for session in sessions]


def recent_movies(app):
    # Buffered playback has gaps between requests for segments.
    return [movie for movie in app.get('movies', [])
            if movie.get('active_transfers') or movie.get('last_activity_seconds', 0) <= 90]


def movie_count():
    folder = Path.home() / '.local/state/starreel/runtime/starcore-streaming'
    for path in sorted(folder.glob('*.ctl'))[:32]:
        try:
            data = request(path, {'version': VERSION, 'op': 'status'})
        except (OSError, ValueError):
            continue
        app = data.get('application', {})
        if app.get('kind') == 'media-service':
            return len(recent_movies(app))
    return 0


def server_status(state=None):
    """Credential-free daemon liveness and persistent client attachment count."""
    state = Path(state) if state is not None else Path.home() / '.local/state/starreel'
    offline = {'up': False, 'ready': False, 'connections': 0}
    try:
        directory = state.lstat()
        endpoint = (state / 'server.sock').lstat()
        if not stat.S_ISDIR(directory.st_mode) or directory.st_uid != os.getuid() or directory.st_mode & 0o077:
            return offline
        if not stat.S_ISSOCK(endpoint.st_mode) or endpoint.st_uid != os.getuid() or endpoint.st_mode & 0o077:
            return offline
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as peer:
            peer.settimeout(.5)
            peer.connect(str(state / 'server.sock'))
            peer.sendall(b'status\n')
            data = bytearray()
            while b'\n' not in data and len(data) < 4096:
                block = peer.recv(4096 - len(data))
                if not block:
                    return offline
                data.extend(block)
        value = json.loads(data.split(b'\n', 1)[0])
        count = value.get('connections')
        if value.get('version') != 1 or value.get('up') is not True or not isinstance(value.get('ready'), bool) or type(count) is not int or not 0 <= count <= 64:
            return offline
        return {'up': True, 'ready': value['ready'], 'connections': count}
    except (OSError, ValueError, TypeError, AttributeError):
        return offline


def discover(runtime=None, include_other_apps=True, home=None, movies_only=False):
    base = Path(runtime or runtime_dir())
    candidates = []
    legacy = []
    sockets = unix_connections()
    for folder, app_id in legacy_folders(base, home if runtime is not None else Path.home()):
        try:
            info = folder.lstat()
            if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
                continue
            if not include_other_apps and app_id not in ('starscreen', 'starreel', 'streaming'):
                continue
            candidates.extend(sorted(folder.glob('*.ctl'))[:32])
            for scene in sorted(folder.glob('*.sock'))[:32]:
                if scene.with_suffix('.ctl').exists():
                    continue
                info = sockets.get(str(scene))
                if info is not None and not info['listening']:
                    continue
                # On Linux, exclude stale filesystem sockets without connecting.
                if Path('/proc/net/unix').exists() and str(scene) not in sockets:
                    continue
                legacy.append({'id': str(scene.with_suffix('.ctl')), 'session': scene.stem,
                               'application_id': app_id, 'managed': False,
                               'connected': bool(info and info['connections']),
                               'connection_count': info['connections'] if info else 0,
                               'error': 'Session is running. Live controls require a management-enabled backend; restart it after updating.'})
        except OSError:
            continue

    def read(path):
        try:
            snapshot = request(path, {'version': VERSION, 'op': 'status'}, base)
            snapshot.update(id=str(path), application_id=path.parent.name[8:], managed=snapshot.get('ok') is True)
            if 'starreel' in path.parts and snapshot.get('application', {}).get('kind') == 'media-service':
                snapshot['application']['name'] = 'STAR/REEL'
                snapshot['application_id'] = 'starreel'
            return snapshot
        except (OSError, ValueError) as error:
            return {'id': str(path), 'session': path.stem, 'application_id': path.parent.name[8:],
                    'managed': False, 'connected': False, 'error': str(error)}
    with ThreadPoolExecutor(max_workers=4) as pool:
        sessions = list(pool.map(read, candidates[:64]))
    if movies_only:
        sessions = [s for s in sessions if s.get("application", {}).get("kind") == "media-service"]
    else:
        sessions.extend(legacy[:64])
    if runtime is None:
        managed_pids = {s.get("pid") for s in sessions if s.get("managed")}
        sessions.extend(s for s in http_backends() if s.get("pid") not in managed_pids)
    for session in sessions:
        device = DEVICES.identify(session.get('pid'))
        if device:
            session.setdefault('application',{}).setdefault('device',device)
    sessions.sort(key=lambda entry: (entry.get('application_id') not in ('starscreen','starreel','streaming'), not entry.get('connected', False), not entry.get('managed', False), entry['id']))
    return {'version': VERSION, 'ok': True, 'server': server_status() if runtime is None else None, 'sessions': sessions, 'sampled_at': time.time(),
            'connections': sum(s.get('connection_count', int(bool(s.get('connected')))) for s in sessions),
            'recordings': sum(s.get('application', {}).get('recording') == 'recording' for s in sessions),
            'movies': sum(len(s.get('application', {}).get('movies', [])) for s in sessions)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--runtime', type=Path)
    parser.add_argument('--watch', action='store_true')
    parser.add_argument('--interval', type=float, default=2.0)
    parser.add_argument('--screen-only', action='store_true')
    parser.add_argument('--movies-only', action='store_true')
    parser.add_argument('--request', nargs=2, metavar=('SOCKET', 'JSON'))
    args = parser.parse_args()
    if args.request:
        try:
            value = json.loads(args.request[1])
            result = request(args.request[0], value, args.runtime, timeout=2.5)
        except (OSError, ValueError) as error:
            result = {'ok': False, 'version': VERSION, 'error': str(error)}
        print(json.dumps(result), flush=True)
        return 0 if result.get('ok') else 1
    while True:
        began = time.monotonic()
        print(json.dumps(discover(args.runtime, not args.screen_only, movies_only=args.movies_only)), flush=True)
        if not args.watch:
            return 0
        deadline = began + max(1.0,min(30.0,args.interval))
        while time.monotonic() < deadline:
            time.sleep(max(.001,min(.25,deadline-time.monotonic())))
            OBSERVER.sample_all()


if __name__ == '__main__':
    try:
        raise SystemExit(main())
    except BrokenPipeError:
        pass
