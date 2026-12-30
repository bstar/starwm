"""STAR/WM worker. The desk sends embedded modules followed by control requests."""
import json
import select
import os
from pathlib import Path
import re
import sys
import types

sources = json.loads(sys.stdin.readline())
for name in ("devices", "legacy_movie", "health", "bridge"):
    source = sources[name]
    module = sys.modules[name] = types.ModuleType(name)
    exec(compile(source, name + '.py', 'exec'), module.__dict__)

import bridge
from health import Health
health = Health()
directory = Path(os.environ.get("XDG_DATA_HOME") or Path.home()/".local/share")
try:
    aliases = json.loads((directory/"starwm/reel/clients.json").read_text())
    if not isinstance(aliases, dict):
        aliases = {}
except (OSError, ValueError):
    aliases = {}


def display_title(title):
    # Drop release tags only when the year is followed by a known format.
    match = re.match(r"^(.+?)\s+((?:19|20)\d{2})\s+(?:(?:BR|BD|WEB|BluRay)\s+)?(?:480|720|1080|2160)p\b", title, re.I)
    return f"{match[1]} ({match[2]})" if match else title

def sample():
    data = bridge.discover(include_other_apps=False, movies_only=True)
    server = data['server']
    sessions = data['sessions']
    service = next((s for s in sessions if s['application_id'] == 'starreel'), None)
    if not service and not server['up'] and sessions:
        service = sessions[0]
    service = service or {}
    app = service.get('application', {})
    clients = bridge.DEVICES.attachments(server['connections']) if server['connections'] else []
    if not clients and app.get('device'):
        clients.append(app['device'])
    for client in clients:
        label = aliases.get(client.get('hostname'))
        if isinstance(label, str) and label.strip():
            client['name'] = label.strip()[:80]
    movies = []
    encoders = {e['id']: e for e in app.get('hls', {}).get('movies', [])}
    for movie in bridge.recent_movies(app):
        details = movie.get('details', {})
        if isinstance(details.get('title'), str):
            details['title'] = display_title(details['title'])
        encoder = encoders.get(movie.get('id'), {}) if movie.get('mode') == 'HLS' else {}
        quality = next((q for q in encoder.get('qualities', [])
                        if q['name'] == movie.get('rendition')), {})
        movies.append(dict(movie, quality=quality, encoder=encoder.get('encoder'), fps=encoder.get('fps')))
    movies.sort(key=lambda m: str(m.get('id')))
    return dict(health=health.update(service, movies), clients=clients, movie_count=len(movies), movies=movies[:32], transfers=len(app.get('transfers', [])),
                settings=app.get('settings') if app.get('controls_supported') and service.get('managed') else None,
                revision=app.get('revision'), epoch=service.get('epoch'), endpoint=service.get('id'),
                bytes=service.get('metrics', {}).get('video_bytes', 0))

result = None
while True:
    snapshot = {"movie_count": bridge.movie_count()} if sources.get("compact") else sample()
    print(json.dumps(dict(snapshot, result=result)), flush=True)
    result = None
    if select.select([sys.stdin], [], [], 2)[0]:
        line = sys.stdin.readline()
        if not line:
            break
        operation = json.loads(line)
        try:
            if not snapshot['settings'] or operation['epoch'] != snapshot['epoch']:
                raise ValueError('Service changed. Refresh settings.')
            response = bridge.request(snapshot['endpoint'], operation, timeout=2.5)
            result = 'Applied' if response.get('ok') else response.get('error', 'Request rejected')
        except (OSError, ValueError) as error:
            result = str(error)
