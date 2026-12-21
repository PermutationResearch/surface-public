"""Build a sample of published APKs from a local F-Droid index-v2.json."""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import subprocess
import argparse


def catalog(index):
    apps = []
    for key,entry in index['packages'].items():
        meta = entry['metadata']
        if not meta.get('sourceCode') or not meta.get('license') or not entry['versions']:
            continue
        v = max(entry['versions'].values(),key=lambda r:r['manifest']['versionCode'])
        f = v['file']
        if (0<f['size']<=8<<20 and re.fullmatch(r'/[\w.-]+\.apk',f['name']) and
                re.fullmatch('[a-f0-9]{64}',f['sha256'])):
            apps.append(dict(package=key,file=f['name'][1:],size=f['size'],sha256=f['sha256'],
                             source=meta['sourceCode'],license=meta['license']))
    return sorted(apps,key=lambda r:(r['size'],r['package']))


def fetch(out,item):
    path = out/item['file']
    if path.exists():
        return hashlib.sha256(path.read_bytes()).hexdigest()==item['sha256']
    for origin in ('https://ftp.gwdg.de/pub/android/fdroid/repo/', 'https://f-droid.org/repo/'):
        job = subprocess.run(['curl','-fsL','--proto','=https','--max-time','18',
                              '--max-filesize',str(item['size']),origin+item['file']],capture_output=True)
        if not job.returncode and hashlib.sha256(job.stdout).hexdigest()==item['sha256']:
            with path.open('xb') as stream:
                stream.write(job.stdout)
            return True
    return False


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('index',type=Path)
    p.add_argument('directory',type=Path)
    p.add_argument('--count',type=int,default=240)
    args=p.parse_args()
    apps=catalog(json.loads(args.index.read_bytes()))[:args.count]
    args.directory.mkdir(parents=True,exist_ok=True)
    (args.directory/'catalog.json').write_text(json.dumps(apps,indent=2))
    print(len(apps),'files,',sum(a['size'] for a in apps),'bytes',flush=True)
    with ThreadPoolExecutor(5) as pool:
        good=0
        for i,ok in enumerate(pool.map(lambda x:fetch(args.directory,x),apps),1):
            good+=ok
            if i%20==0 or i==len(apps):
                print(i,'checked,',good,'verified',flush=True)

