"""Local macOS test batches. Only the sandboxed interpreter opens guest builds."""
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
import uuid

ROOT = Path(__file__).resolve().parents[1]
MAX_BUILD = 8 << 20
MAX_PLAN = 64 << 10
SANDBOX = ('(version 1)(allow default)(deny network*)(deny file-write*)'
           '(deny file-read-data (subpath (param "HOST_HOME")))'
           '(allow file-read-data (subpath (param "PYTHON_ROOT"))'
           ' (subpath (param "SURFACE_APP")) (literal (param "SURFACE_ROOT")))'
           '(deny file-read* (subpath (param "FLEET_ROOT")))'
           '(deny process-fork)')


def validate_name(value):
    if not isinstance(value,str) or not re.fullmatch('[a-z0-9][a-z0-9_-]{0,47}',value):
        raise ValueError('Use lowercase identifiers up to 48 characters')
    return value


def local_file(directory,name,limit):
    path = directory/name
    if path.is_symlink() or not path.is_file():
        raise ValueError('Missing or symlinked input: '+name)
    with path.open('rb') as f:
        data = f.read(limit+1)
    if len(data)>limit:
        raise ValueError('Oversized input: '+name)
    return data


def load_plan(root,tenant):
    directory = root/validate_name(tenant)
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError('Expected a dedicated tenant directory')
    jobs = json.loads(local_file(directory,'jobs.json',MAX_PLAN))
    if not isinstance(jobs,list) or not 1<=len(jobs)<=64:
        raise ValueError('Expected 1 to 64 jobs')
    seen = set()
    for job in jobs:
        if not isinstance(job,dict) or set(job)!={'device','app','steps'}:
            raise ValueError('Each job requires device, app and steps')
        slot = validate_name(job['device'])
        if slot in seen:
            raise ValueError('Duplicate device in batch: '+slot)
        seen.add(slot)
        if not isinstance(job['app'],str) or not re.fullmatch(r'[\w-][\w .-]{0,126}\.(ipa|apk)',job['app']):
            raise ValueError('Expected an APK or IPA filename within the tenant directory')
        steps = job['steps']
        if not isinstance(steps,list) or not 1<=len(steps)<=64:
            raise ValueError('Expected 1 to 64 steps')
        for step in steps:
            if not isinstance(step,dict) or len(step)!=1 or not set(step)<={'assert','tap'}:
                raise ValueError('Only tap and assert steps are supported')
            text = next(iter(step.values()))
            if not isinstance(text,str) or not 1<=len(text)<=256:
                raise ValueError('Expected a nonempty label of at most 256 characters')
        if not any('assert' in step for step in steps):
            raise ValueError('Each scenario must include an assertion')
    return directory,jobs


def worker():
    """Input is one line of JSON followed by the package bytes. No host paths."""
    import resource
    resource.setrlimit(resource.RLIMIT_CPU,(12,13))
    resource.setrlimit(resource.RLIMIT_NOFILE,(64,64))
    from .builds import open_native
    steps = json.loads(sys.stdin.buffer.readline(MAX_PLAN+1))
    package = sys.stdin.buffer.read(MAX_BUILD+1)
    result = {'status':'launch-error','steps_completed':0}
    try:
        sim = open_native(package)
        result.update(engine=sim.native['engine'],status='step-error')
        for step in steps:
            command,label = next(iter(step.items()))
            if command=='assert':
                if not any(n['visible'] and n['label']==label for n in sim.nodes):
                    result.update(status='assertion-failed')
                    break
            else:
                sim.step({'type':'tap','query':{'label':label,'visible':True}})
            result['steps_completed'] += 1
        else:
            result['status'] = 'passed'
    except Exception as exc:
        result['error'] = type(exc).__name__
    print(json.dumps(result))


def sandbox(root):
    return ['/usr/bin/sandbox-exec','-D','FLEET_ROOT='+str(root),
            '-D','HOST_HOME='+str(Path.home().resolve()),'-D','PYTHON_ROOT='+str(Path(sys.base_prefix).resolve()),
            '-D','SURFACE_ROOT='+str(ROOT),'-D','SURFACE_APP='+str(ROOT/'surface_app'),
            '-p',SANDBOX]


def attempt(root,payload,timeout):
    code = 'import sys; sys.path.insert(0,sys.argv[1]); from surface_app.fleet import worker; worker()'
    cmd = [*sandbox(root),sys.executable,'-I','-S','-B','-c',code,str(ROOT)]
    try:
        with tempfile.TemporaryDirectory() as home:
            p = subprocess.run(cmd,input=payload,capture_output=True,timeout=timeout,cwd=home,
                               env={'HOME':home,'TMPDIR':home,'PATH':'/usr/bin:/bin'})
        if p.returncode:
            return dict(status='crash' if p.returncode<0 else 'worker-error',exit=p.returncode)
        result = json.loads(p.stdout)
        if not isinstance(result,dict) or 'status' not in result:
            raise ValueError('Missing worker result')
        return result
    except subprocess.TimeoutExpired:
        return dict(status='timeout')
    except (OSError,ValueError) as exc:
        return dict(status='worker-error',error=type(exc).__name__)


def run_job(directory,job,timeout,retries):
    started = time.monotonic()
    device = uuid.uuid5(uuid.NAMESPACE_URL,'surface-fleet/'+directory.name+'/'+job['device'])
    report = dict(device=job['device'],device_id=str(device),app=job['app'],attempts=[])
    try:
        package = local_file(directory,job['app'],MAX_BUILD)
    except (OSError,ValueError) as exc:
        return dict(report,status='input-error',error=type(exc).__name__)
    report['sha256'] = hashlib.sha256(package).hexdigest()
    payload = json.dumps(job['steps'],ensure_ascii=False,separators=(',',':')).encode()+b'\n'+package
    for _ in range(retries+1):
        result = attempt(directory.parent,payload,timeout)
        report['attempts'].append(result['status'])
        if result['status'] not in ('crash','timeout'):
            break
    return dict(report,**result,elapsed_ms=round((time.monotonic()-started)*1000))


def pmset(query):
    try:
        result = subprocess.run(['/usr/bin/pmset','-g',query],text=True,capture_output=True,timeout=2)
        return result.stdout if not result.returncode else ''
    except (OSError,subprocess.TimeoutExpired):
        return ''


def telemetry():
    battery = pmset('batt')
    power = re.search(r"Now drawing from '([^']+)'",battery)
    charge = re.search(r'(\d{1,3})%',battery)
    thermal = [s.strip() for s in pmset('therm').splitlines()
               if 'error' not in s.lower() and any(k in s.lower() for k in ('thermal','warning','cpu_'))]
    return dict(power=power[1] if power else None,charge_percent=int(charge[1]) if charge else None,
                thermal=thermal[:6] or None)


def run(root,tenant,*,jobs=2,timeout=18,retries=1):
    if sys.platform!='darwin' or not os.access('/usr/bin/sandbox-exec',os.X_OK):
        raise ValueError('Fleet requires macOS sandbox-exec')
    if not 1<=jobs<=4 or not 1<=timeout<=30 or not 0<=retries<=2:
        raise ValueError('Use jobs 1..4, timeout 1..30 and retries 0..2')
    root = Path(root).resolve()
    directory,plan = load_plan(root,tenant)
    report = dict(tenant=tenant,started=time.time(),host_before=telemetry())
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        report['results'] = list(pool.map(lambda job:run_job(directory,job,timeout,retries),plan))
    report['passed'] = sum(r['status']=='passed' for r in report['results'])
    report.update(host_after=telemetry(),finished=time.time())
    with tempfile.NamedTemporaryFile('w',dir=directory,prefix='report-',suffix='.json',delete=False) as file:
        json.dump(report,file,indent=2)
    return Path(file.name),report
