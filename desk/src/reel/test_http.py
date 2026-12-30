#!/usr/bin/env python3
"""Real local HTTP service: side-channel controls and intact media delivery."""
import argparse
import concurrent.futures
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import urllib.request
import urllib.error

parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--binary', default='starreel')
args=parser.parse_args()
import shutil
binary=shutil.which(args.binary) or str(Path(args.binary).resolve())
spec=importlib.util.spec_from_file_location('bridge',Path(__file__).with_name('bridge.py'))
bridge=importlib.util.module_from_spec(spec);spec.loader.exec_module(bridge)
with tempfile.TemporaryDirectory(prefix='http-control-proof-',dir='/tmp') as temp:
    work=Path(temp); state=work/'state'; runtime=state/'runtime'
    movies=work/'movies';movies.mkdir()
    movie=movies/'Control proof.mkv'
    subprocess.run(['ffmpeg','-v','error','-f','lavfi','-i','testsrc2=size=640x360:rate=24','-t','3','-c:v','libx264','-preset','ultrafast',str(movie)],check=True)
    env={**os.environ,'XDG_RUNTIME_DIR':str(runtime),'STARSCREEN_DIR':str(work/'data'), 'STARSCREEN_CONFIG_DIR':str(work/'config')}
    with (work/'server.log').open('w') as log:
        service=subprocess.Popen([binary,'serve','--state-dir',str(state),'--movies',str(movies)],env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,text=True)
        try:
            deadline=time.monotonic()+15
            while not (state/'library.json').exists() and time.monotonic()<deadline: time.sleep(.05)
            attached=subprocess.run([binary,'attach','--state-dir',str(state)],input='',capture_output=True,text=True,check=True)
            descriptor=json.loads(attached.stdout)
            base='http://127.0.0.1:'+str(descriptor['port'])
            endpoint=next((runtime/'starcore-streaming').glob('*.ctl'))
            def status():
                return bridge.request(endpoint,{'version':1,'op':'status'},runtime=runtime,timeout=3)
            initial=status();epoch=initial['epoch']
            assert descriptor['token'] not in json.dumps(initial)
            def operation(value):
                result=bridge.request(endpoint,{'version':1,'epoch':epoch,**value},runtime=runtime,timeout=3)
                assert result['ok'],result
                return result
            settings=initial['application']['settings']['transport']
            def apply(**values):
                settings.update(values)
                return operation({'op':'apply','settings':{'transport':settings}})
            def get(path):
                request=urllib.request.Request(base+path,headers={'Authorization':'Bearer '+descriptor['token']})
                with urllib.request.urlopen(request,timeout=10) as response:return response.read()
            catalog=json.loads(get('/v1/catalog'))
            resource=catalog['movies'][0]['id']
            path='/v1/media/'+resource
            assert get(path)==movie.read_bytes()
            deadline=time.monotonic()+3
            summary=status()
            while not summary['application'].get('movies') and time.monotonic()<deadline:
                time.sleep(.05); summary=status()
            film=summary['application']['movies'][0]
            assert film['details']['title']=='Control proof'
            assert film['details']['width']==640 and film['details']['height']==360
            assert film['bytes']==movie.stat().st_size
            assert film['mode']=='Original'
            apply(originals_enabled=False)
            try:get(path);raise AssertionError('Disabled originals route was served')
            except urllib.error.HTTPError as error:assert error.code==503
            apply(originals_enabled=True,paused=True)
            with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                pending=pool.submit(get,path)
                time.sleep(.15)
                assert not pending.done()
                deadline=time.monotonic()+3
                active=status()
                while active['connection_count'] != 1 and time.monotonic()<deadline:
                    time.sleep(.05); active=status()
                assert active['connection_count']==1
                assert active['application']['transfers']
                apply(paused=False,bandwidth_kbps=4000)
                assert pending.result(timeout=10)==movie.read_bytes()
            assert not bridge.request(endpoint,{'version':1,'op':'apply','epoch':'old','settings':{'transport':settings}},runtime=runtime)['ok']
            operation({'op':'command','action':'clear-cache'})
            assert get(path)==movie.read_bytes()
            service.terminate();service.wait(timeout=10)
            assert service.returncode==0
            assert not endpoint.exists()
            print('PASS: real HTTP byte ranges, route policy, pause/resume, live transfer metrics, bandwidth settings, stale epoch rejection, cache command and clean endpoint shutdown.')
        except Exception:
            print((work/'server.log').read_text()[-3000:]);raise
        finally:
            if service.poll() is None:
                service.terminate()
                try:service.wait(timeout=10)
                except subprocess.TimeoutExpired:service.kill();service.wait()
