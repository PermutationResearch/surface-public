"""One fresh interpreter per APK/IPA. Never installs apps or submits external actions."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import zipfile

ROOT=Path(__file__).resolve().parents[1]


def display_kind(sim):
    program = sim.program
    panel = getattr(program,'dialog',None)
    if panel and panel.kind=='SystemPanel':
        return 'unavailable system action' if panel.fields.get('generic') else 'guest system panel'
    if panel and panel.kind=='FolderPicker':
        return 'guest folder picker'
    if getattr(program,'gl_surface',False):
        return 'layout without GL drawing'
    if getattr(program,'offline_document',False):
        return 'offline web page'
    return None


def probe(path):
    import resource
    resource.setrlimit(resource.RLIMIT_CPU,(12,13))
    resource.setrlimit(resource.RLIMIT_NOFILE,(64,64))
    sys.path.insert(0,str(ROOT))
    from surface_app.builds import open_native,LIMIT,member
    from surface_app.resources import launcher
    phase='load'
    out={}
    try:
        if path.stat().st_size>LIMIT:
            raise ValueError('Package exceeds native size limit')
        data=path.read_bytes()
        out['sha256']=hashlib.sha256(data).hexdigest()
        with zipfile.ZipFile(path) as archive:
            names=archive.namelist()
            out['dex_files']=sum(bool(re.fullmatch(r'classes[0-9]*\.dex',f)) for f in names)
            out['native_libraries']=sum(f.endswith('.so') for f in names)
            if path.suffix.lower()=='.apk' and 'AndroidManifest.xml' in names:
                try:
                    out['launcher']=launcher(lambda name:member(archive,name))
                except Exception as exc:
                    out['manifest_error']=type(exc).__name__
        phase='launch'
        sim=open_native(data)
        out.update(engine=sim.native['engine'],nodes=len(sim.nodes))
        first = display_kind(sim)
        if first:
            out['launch_view'] = first
        if not any(n.get('label') or n.get('role') in ('Button','TextInput') for n in sim.nodes):
            # Some display tools paint a solid surface with no textual controls.
            # Require an explicit color from the guest, not the renderer default.
            from surface_app.pixels import draw
            view = sim.program.controls.get('surface')
            color = view.background if view else ''
            if re.fullmatch('#[0-9a-fA-F]{6}',color or '') and len(sim.nodes)==1:
                rgba = draw(sim.width,sim.height,sim.nodes)
                if rgba == (bytes.fromhex(color[1:])+b'\xff')*(sim.width*sim.height):
                    return dict(out,status='rendered',visual='solid-fill',color=color,
                                pixels=sim.width*sim.height,rgba_sha256=hashlib.sha256(rgba).hexdigest())
            return dict(out,status='empty')
        phase='tap'
        button=next((n for n in sim.nodes if n['role']=='Button' and n.get('label')),None)
        if not button:
            return dict(out,status='rendered')
        before=json.dumps(sim.nodes,sort_keys=True)
        sim.step(dict(type='tap',query={'name':button['name']}))
        second = display_kind(sim)
        if second:
            out['tap_view'] = second
        if sim.native.get('finished'):
            return dict(out,status='exited')
        return dict(out,status='changed' if before!=json.dumps(sim.nodes,sort_keys=True) else 'tap-accepted')
    except Exception as e:
        problem=e.__cause__ or e
        detail=str(problem).replace(str(ROOT),'<root>')[:350]
        if detail=='Expected one launchable Android Activity' and 'launcher' in out:
            if out['launcher'] is None:
                detail='No MAIN/LAUNCHER activity or alias found by manifest reader'
            else:
                detail='Declared launcher not supported: '+out['launcher']
        kind='runtime'
        for category,pattern in [('instruction','opcode|instruction|arm64 at|dex op'),('graphics',r'shader|framebuffer|draw(?!erlayout)|render|metal|texture|\b_?gl[A-Z]|EAGL|GLKit|pipeline|raster'),
                                 ('native','Native-only APK|JNI|shared object'),('manifest','manifest reader'),('resource','resource|xml|layout tag|image|manifest'),('api','method|selector|call|api|class|field|unsupported|activity|not supported')]:
            if re.search(pattern,detail,re.I):
                kind=category
                break
        return dict(out,status=phase+'-error',category=kind,error=type(problem).__name__+': '+detail)


def child(path):
    start=time.monotonic()
    cmd=[sys.executable,'-I','-B','-S',str(Path(__file__).resolve()),'--probe',str(path.resolve())]
    if sys.platform=='darwin':
        cmd=['/usr/bin/sandbox-exec','-p','(version 1)(allow default)(deny network*)(deny file-write*)',*cmd]
    try:
        with tempfile.TemporaryDirectory() as home:
            p=subprocess.run(cmd,encoding='utf-8',capture_output=True,timeout=18,cwd=home,
                             env={'HOME':home,'PATH':'/usr/bin:/bin','TMPDIR':home})
        if p.returncode:
            result=dict(status='worker-error',error=p.stderr[:200],code=p.returncode)
        else:
            result=json.loads(p.stdout)
    except subprocess.TimeoutExpired:
        result=dict(status='timeout')
    except (OSError,ValueError) as exc:
        result=dict(status='worker-error',error=str(exc)[:200])
    return dict(file=path.name,ms=round(1000*(time.monotonic()-start)),**result)


def compare(previous,rows):
    old = {v['sha256']:v for v in previous['results'] if v.get('sha256')}
    if not old or len(rows)!=len(old) or {v.get('sha256') for v in rows}!=old.keys():
        raise ValueError('Comparison requires the same unique package hashes and completed workers')
    delta = dict(new_screens=[],lost_screens=[],changed_status=[],next_blocker=[])
    visible = {'rendered','tap-error','tap-accepted','changed','exited'}
    for row in rows:
        before = old[row['sha256']]
        a,b = before['status'],row['status']
        if a!=b:
            delta['changed_status'].append(dict(file=row['file'],before=a,after=b))
            if a not in visible and b in visible:
                delta['new_screens'].append(row['file'])
            elif a in visible and b not in visible:
                delta['lost_screens'].append(row['file'])
        elif before.get('error')!=row.get('error'):
            delta['next_blocker'].append(row['file'])
    return delta


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folders',nargs='*',type=Path)
    parser.add_argument('--probe',type=Path)
    parser.add_argument('--baseline',type=Path,help='Compare the exact same package hashes')
    parser.add_argument('--out',type=Path,default=ROOT/'var/compat-lab/report.json')
    parser.add_argument('--jobs',type=int,choices=range(1,5),default=2)
    parser.add_argument('--limit',type=int)
    args=parser.parse_args()
    if args.probe:
        print(json.dumps(probe(args.probe)))
        return
    folders=args.folders or [p for p in (ROOT/'var/compat-lab/apks',ROOT/'var/native-releases') if p.is_dir()]
    paths={}
    for folder in folders:
        for path in sorted(folder.iterdir()):
            if path.suffix.lower() in ('.apk','.ipa') and path.is_file() and not path.is_symlink():
                with path.open('rb') as stream:
                    digest=hashlib.file_digest(stream,'sha256').hexdigest()
                paths.setdefault(digest,path)
    if not paths:
        parser.error('No packages found')
    rows=[]
    args.out.parent.mkdir(parents=True,exist_ok=True)
    with ThreadPoolExecutor(args.jobs) as pool:
        for result in pool.map(child,list(paths.values())[:args.limit]):
            rows.append(result)
            if len(rows)%25==0:
                print(len(rows),Counter(r['status'] for r in rows),flush=True)
    summary=Counter(row['status'] for row in rows)
    report=dict(timestamp=int(time.time()),total=len(rows),summary=summary,
                categories=Counter(r['category'] for r in rows if 'category' in r),
                blockers=Counter(r['error'] for r in rows if 'error' in r).most_common(30),results=rows)
    report['views'] = {stage:Counter(row[stage] for row in rows if row.get(stage))
                       for stage in ('launch_view','tap_view')}
    if args.baseline:
        report['comparison']=compare(json.loads(args.baseline.read_bytes()),rows)
    with tempfile.NamedTemporaryFile('w',dir=args.out.parent,delete=False) as tmp:
        json.dump(report,tmp,indent=2)
    Path(tmp.name).replace(args.out)
    print(len(rows),summary)
    if summary['worker-error'] or len(rows)==0:
        raise SystemExit(1)


if __name__=='__main__':
    main()
