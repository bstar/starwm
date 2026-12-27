"""Build a private, offline Playtronics Nix Studio snapshot. No Nix evaluation."""
import argparse
import base64
import datetime
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = Path('/etc/nixos')
PROFILES = Path('/nix/var/nix/profiles')
HOME = Path.home()
OUT = HOME / '.local/share/playtronics/nix-studio/index.html'


def read(path):
    try:
        return path.read_text().strip()
    except (OSError, UnicodeError):
        return ''


def generation(p):
    target = p.resolve()
    bins = target / 'sw/bin'
    packages = {}
    if bins.is_dir():
        for f in sorted(bins.iterdir()):
            try:
                store = f.resolve().relative_to('/nix/store').parts[0]
            except (OSError, ValueError, IndexError, RuntimeError):
                continue
            if len(store) > 33:
                packages.setdefault(store, []).append(f.name)
    return dict(number=int(p.name.split('-')[1]), path=str(target),
                date=datetime.datetime.fromtimestamp(p.lstat().st_mtime).strftime('%d %b %Y   %H:%M'),
                running=target == Path('/run/current-system').resolve(),
                booted=target == Path('/run/booted-system').resolve(),
                selected=target == (PROFILES / 'system').resolve(),
                version=read(target / 'nixos-version'),
                kernel=(target / 'kernel').resolve().parent.name[33:], packages=packages)


def modules():
    # Only expose literal boolean assignments from known modules. No source
    # bodies, env vars, arbitrary includes or hardware identifiers in the UI.
    files = ['flake.nix', 'configuration.nix', 'desktop.nix', 'installed.nix',
             'creator.nix', 'machine.nix', 'boot-efi.nix', 'fleet.nix']
    profile = read(Path('/etc/playtronics/profile'))
    if re.fullmatch('[a-z0-9-]+', profile):
        files.insert(2, f'profiles/{profile}.nix')
    result = []
    for f in files:
        lines = read(ROOT / f).splitlines()
        if not lines:
            continue
        opts = []
        for n, line in enumerate(lines, 1):
            m = re.fullmatch(r'  ([a-zA-Z][a-zA-Z0-9_.-]*\.[a-zA-Z0-9_.-]+) = (true|false);', line)
            if m:
                opts.append(dict(key=m[1], value=m[2]=='true', line=n, file=f))
        result.append(dict(file=f, lines=len(lines), opts=opts))
    return result


def snapshot():
    paths = [p for p in PROFILES.glob('system-*-link') if re.fullmatch('system-[0-9]+-link',p.name) and p.is_dir()]
    gens = sorted(map(generation, paths), key=lambda g:g['number'], reverse=True)
    try:
        lock = json.loads(read(ROOT / 'flake.lock'))
    except ValueError:
        lock = {}
    inputs = []
    for name,node in lock.get('nodes',{}).items():
        info = node.get('locked',{})
        if info:
            inputs.append(dict(name=name, kind=info.get('type','unknown'),
                               rev=info.get('rev',''), source='/'.join(filter(None,[info.get('owner'), info.get('repo')])) or name))
    return dict(gens=gens, modules=modules(), inputs=inputs,
                time=datetime.datetime.now().astimezone().strftime('%d %b %Y  %H:%M %Z'))


def build():
    os.umask(0o077)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    page = (HERE/'index.html').read_text()
    for key,path in [('WORDMARK', ROOT/'brand/wordmark.svg'), ('ARCADE',ROOT/'brand/arcade.svg'),
                     ('RIBBON',ROOT/'brand/ribbon.svg'), ('SANS',HERE.parent.parent/'fonts/IBMPlexSans-Medium.ttf'),
                     ('MONO',HERE.parent.parent/'fonts/IBMPlexMono-Medium.ttf')]:
        if path.exists():
            mime = 'font/ttf' if path.suffix=='.ttf' else 'image/svg+xml'
            page = page.replace('@'+key+'@','data:'+mime+';base64,'+base64.b64encode(path.read_bytes()).decode())
    payload = json.dumps(snapshot(),separators=(',',':')).replace('<','\\u003c')
    with tempfile.NamedTemporaryFile('w',dir=OUT.parent,delete=False) as tmp:
        tmp.write(page.replace('/*SNAPSHOT*/null',payload))
    Path(tmp.name).replace(OUT)
    settings = (HERE.parent / 'system-settings.html').read_text()
    settings = settings.replace('href="nix-studio/index.html"', 'href="index.html"')
    settings = settings.replace('../fonts/', (HERE.parent.parent/'fonts').as_uri() + '/')
    (OUT.parent/'settings.html').write_text(settings)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--snapshot-only',action='store_true')
    args=parser.parse_args()
    build()
    if not args.snapshot_only:
        subprocess.Popen(['chromium','--app='+OUT.as_uri()],start_new_session=True)
