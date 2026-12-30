"""Passive movie observations for running services without a management API.

Reads owned process metadata and probes source headers. Never connects to the
service, reads its bootstrap token, signals it or modifies its encoder.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time


def option(arguments, name):
    try:
        return arguments[arguments.index(name) + 1]
    except (ValueError, IndexError):
        return None


def numeric(value):
    try:
        result = float(value)
        return result if 0 <= result < 10**10 else None
    except (TypeError, ValueError):
        return None


def bitrate(value):
    if not value:
        return None
    match = re.fullmatch(r'(\d+(?:\.\d+)?)([kKmM]?)', value)
    return int(float(match[1]) * {'':1,'k':1000,'m':1000000}[match[2].lower()]) if match else None


def encode_details(arguments):
    source = option(arguments, '-i')
    if not source or option(arguments, '-f') != 'mp4':
        return None
    codec = option(arguments, '-c:v')
    if codec not in ('libx264','libx265','hevc_vaapi','h264_vaapi','hevc_videotoolbox','h264_videotoolbox'):
        return None
    scale = re.search(r'(?:^|,)scale=(\d+):(\d+)(?:,|$)', option(arguments, '-vf') or '')
    return {'source':source,'encoder':codec,'fps':option(arguments,'-r'),
            'width':int(scale[1]) if scale else None,'height':int(scale[2]) if scale else None,
            'bitrate_bps':bitrate(option(arguments,'-b:v')),
            'segment_start_seconds':numeric(option(arguments,'-ss')),
            'segment_seconds':numeric(option(arguments,'-t'))}


def probe(source):
    title = source.stem.replace('_',' ')
    release = re.match(r'^(.*?)\s+((?:19|20)\d{2})\b', title)
    details = {'title':f'{release[1]} ({release[2]})' if release else title}
    try:
        result = subprocess.run(['ffprobe','-v','error','-show_entries',
            'format=duration:stream=codec_type,codec_name,width,height,avg_frame_rate,channels,sample_rate',
            '-of','json',str(source)],capture_output=True,timeout=2,check=True)
        info = json.loads(result.stdout[:65536])
        video = next((s for s in info.get('streams',[]) if s.get('codec_type')=='video'), {})
        audio = next((s for s in info.get('streams',[]) if s.get('codec_type')=='audio'), {})
        details.update(width=video.get('width'),height=video.get('height'),source_codec=video.get('codec_name'),
                       duration_seconds=numeric(info.get('format',{}).get('duration')),
                       audio_codec=audio.get('codec_name'),audio_channels=audio.get('channels'))
    except (OSError,ValueError,subprocess.SubprocessError):
        pass
    return details


class Observer:
    def __init__(self, proc=Path('/proc'), clock=time.monotonic, metadata=probe):
        self.proc, self.clock, self.metadata = Path(proc), clock, metadata
        self.services, self.sources = {}, {}

    def children(self, process):
        ids = set()
        try:
            for task in (process/'task').iterdir():
                try:
                    ids.update(word for word in (task/'children').read_text().split() if word.isdecimal())
                except OSError:
                    pass
        except OSError:
            pass
        return ids

    def sample(self, pid):
        process = self.proc / str(pid)
        try:
            if process.stat().st_uid != os.getuid():
                return
            # PID reuse must not inherit another service's observed movie.
            identity = (process/'stat').read_text().rsplit(')',1)[1].split()[19]
            arguments = [os.fsdecode(v) for v in (process/'cmdline').read_bytes().split(b'\0') if v]
            root = option(arguments,'--movies')
            if not root:
                return
            library = Path(root).resolve()
            service = self.services.setdefault(pid, {'identity':identity,'movies':{}})
            if service['identity'] != identity:
                service = self.services[pid] = {'identity':identity,'movies':{}}
            now = self.clock()
            for movie in service['movies'].values():
                movie['encoding_jobs'] = 0
            observations = []
            for child in self.children(process):
                worker = self.proc / child
                try:
                    if worker.stat().st_uid != os.getuid():
                        continue
                    if (worker/'exe').resolve().name.removesuffix(' (deleted)') != 'ffmpeg':
                        continue
                    args = [os.fsdecode(v) for v in (worker/'cmdline').read_bytes().split(b'\0') if v]
                    encoded = encode_details(args)
                    if encoded:
                        observations.append(encoded)
                except OSError:
                    continue
            # Original-file streams have no encoder, but hold the source open.
            try:
                for fd in (process/'fd').iterdir():
                    try:
                        source = fd.resolve(strict=True)
                        if source.suffix.lower() in ('.mkv','.mp4','.mov','.m4v','.webm','.ts','.avi') and source.is_relative_to(library):
                            observations.append({'source':str(source),'original':True})
                    except OSError:
                        pass
            except OSError:
                pass
            for observed in observations:
                source = Path(observed['source']).resolve()
                if not source.is_relative_to(library) or not source.is_file():
                    continue
                key = str(source)
                if key not in self.sources:
                    if len(self.sources)>=32:
                        self.sources.pop(next(iter(self.sources)))
                    self.sources[key] = self.metadata(source)
                movie = service['movies'].setdefault(key, {'id':hashlib.sha256(os.fsencode(source)).hexdigest(),
                    'details':self.sources[key],'observed':True,'bytes':None,'requests':None,'active_transfers':None,'encoding_jobs':0})
                movie.update(last_observed=now,mode='Original' if observed.get('original') else 'HLS',rendition='observed',
                    segment_start_seconds=observed.get('segment_start_seconds'),segment_seconds=observed.get('segment_seconds'))
                movie['encoding_jobs'] += not observed.get('original',False)
                movie['encoder_info'] = {'id':movie['id'],'encoder':observed.get('encoder'),'fps':observed.get('fps'),
                    'qualities':[{'name':'observed','width':observed.get('width'),'height':observed.get('height'),'bitrate_bps':observed.get('bitrate_bps')}]}
        except (OSError,IndexError,ValueError):
            return

    def sample_all(self):
        for pid in list(self.services):
            if not (self.proc/str(pid)).exists():
                del self.services[pid]
            else:
                self.sample(pid)

    def enrich(self, session):
        pid = session['pid']
        self.sample(pid)
        now = self.clock()
        movies = []
        for value in self.services.get(pid,{}).get('movies',{}).values():
            age = now - value['last_observed']
            if age > 90:
                continue
            movie = {k:v for k,v in value.items() if k not in ('last_observed','encoder_info')}
            movie['last_activity_seconds'] = age
            movies.append(movie)
        application = session.setdefault('application',{})
        application.update(kind='media-service',controls_supported=False,movies=movies,
            hls={'movies':[v['encoder_info'] for v in self.services.get(pid,{}).get('movies',{}).values()]})
        session['error'] = 'Monitoring this connection without restarting it. Live controls become available when your next connection starts the updated server.'
        return session
