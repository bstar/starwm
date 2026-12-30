"""Read-only server telemetry. No stream URLs, source paths or playback estimates."""
from collections import deque
import os
from pathlib import Path
import time


def encoders(pid, proc=Path('/proc')):
    """Only inspect FFmpeg children of the selected daemon, including worker threads."""
    if type(pid) is not int or pid <= 0:
        return {}
    workers = {}
    children = set()
    for task in (proc / str(pid) / 'task').glob('*/children'):
        try:
            children.update(task.read_text().split())
        except OSError:
            continue
    for child in children:
        process = proc / child
        try:
            if process.stat().st_uid != os.getuid() or (process / 'comm').read_text().strip() != 'ffmpeg':
                continue
            fields = (process / 'stat').read_text().rsplit(')', 1)[1].split()
            if int(fields[1]) != pid:
                continue
            args = (process / 'cmdline').read_bytes().split(b'\0')
            filename = Path(os.fsdecode(args[args.index(b'-i') + 1])).name
            identity = (child, fields[19])
            workers.setdefault(filename, {})[identity] = (
                fields[0], (int(fields[11]) + int(fields[12])) / os.sysconf('SC_CLK_TCK'))
        except (OSError, ValueError, IndexError):
            continue
    return workers


class Health:
    def __init__(self):
        self.epoch = None
        self.history = {}
        self.workers = {}
        self.errors = deque()

    def update(self, service, movies, now=None, proc=Path('/proc')):
        now = time.monotonic() if now is None else now
        if self.epoch != service.get('epoch'):
            self.__init__()
            self.epoch = service.get('epoch')
        metrics = service.get('metrics', {})
        errors = metrics.get('errors', 0)
        self.errors.append((now, errors))
        while self.errors[0][0] < now - 60:
            self.errors.popleft()
        current = encoders(service.get('pid'), proc)
        hls = service.get('application', {}).get('hls', {})
        entries = hls.get('movies', [])
        by_id = {entry['id']: entry for entry in entries}
        history = {}
        for movie in movies:
            key = movie.get('id')
            entry = by_id.get(key, {})
            if movie.get('mode') == 'HLS':
                movie.update(cache=entry.get('cache_bytes'), segments=entry.get('cached_segments'),
                             cache_limit=hls.get('cache_limit_per_movie_bytes'))
                name = entry.get('movie')
                jobs = current.get(name, {})
                if jobs and sum(e.get('movie') == name for e in entries) == 1:
                    movie['held'] = all(state == 'T' for state, _ in jobs.values())
                    movie['workers'] = len(jobs)
                    previous = self.workers.get(name, {})
                    if previous.keys() == jobs.keys() and now > self.last:
                        seconds = sum(max(0, jobs[k][1] - previous[k][1]) for k in jobs)
                        movie['cores'] = round(seconds / (now - self.last), 2)
            size = movie.get('bytes')
            if not isinstance(size, int):
                continue
            points = self.history.get(key, deque(maxlen=32))
            if points and (size < points[-1][1] or now - points[-1][0] > 10):
                points.clear()
            points.append((now, size))
            history[key] = points
            recent = [(t, b) for t, b in points if now - t <= 15]
            elapsed = now - recent[0][0]
            if elapsed > 0:
                movie['mbps'] = round((size - recent[0][1]) * 8e-6 / elapsed, 2)
                movie['window'] = round(elapsed)
            movie['rates'] = [round((b-a)*8e-6/(t-u), 2)
                              for (u, a), (t, b) in zip(points, list(points)[1:]) if t > u]
        self.history, self.workers, self.last = history, current, now
        return dict(errors=errors, recent_errors=max(0, errors-self.errors[0][1]),
                    requests=metrics.get('requests', 0), uptime=metrics.get('uptime_seconds', 0))
