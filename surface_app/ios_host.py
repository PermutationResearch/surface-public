"""On-demand control of one installed iPhone. The VM outlives the dashboard.

The pinned MIT vphone host ABI is --config, --headless and a local control
socket. Surface owns launch, discovery and verification. No provisioning here.
"""
import fcntl
import json
import os
from pathlib import Path
import plistlib
import signal
import subprocess
import time

from .httpd import Failure
from .machines import disk_users, listening, machine, running, setting_up, stage, vm_socket
from .transports import IPhone, geometry


def bundle(home):
    if os.getenv('SURFACE_IOS_BUNDLE'):
        return Path(os.environ['SURFACE_IOS_BUNDLE']).resolve()
    mode = os.getenv('SURFACE_IOS_HOST', 'release')
    if mode == 'source':
        source = home/'source'
        if not source.is_dir():
            source = Path('/Volumes/SurfaceAndroid/surface-vphone/source')
        return source/'.build/XcodeBundle/Build/Products/Debug/VPhone.bundle'
    if mode != 'release':
        raise ValueError('Select a source or release iPhone host')
    local = home/'runtime/VPhone.bundle'
    installed = Path.home()/'Library/Application Support/Surface/vphone-3.1.1/VPhone.bundle'
    return installed if installed.is_dir() else local


def tail(path):
    if not path.is_file():
        return ''
    with path.open('rb') as log:
        log.seek(max(0, path.stat().st_size-8192))
        return log.read().decode(errors='replace')


class IOSHost:
    def __init__(self):
        self.vm = machine().resolve()
        self.home = self.vm.parent.parent
        self.socket = self.vm/'vphone.sock'
        if Path(vm_socket()).resolve() != self.socket:
            raise ValueError('On-demand boot requires the selected machine’s own socket')
        self.host = bundle(self.home)/'Contents'
        self.binary = self.host/'MacOS/vphone-hv'
        self.log = self.home/(self.vm.name+'.boot.log')
        self.pidfile = self.vm/'.surface-host.pid'
        self.child = None

    def process(self):
        if self.child and self.child.poll() is not None:
            self.child = None
        try:
            pid = int(self.pidfile.read_text())
            if pid > 1:
                os.kill(pid,0)
                # After a restart the number can belong to any other program.
                if self.child and self.child.pid==pid:
                    return pid
                name = subprocess.run(['/bin/ps','-p',str(pid),'-o','comm='],capture_output=True,text=True).stdout
                if Path(name.strip()).name=='vphone-hv':
                    return pid
        except (OSError,ValueError):
            pass
        return None

    def status(self):
        vm = self.vm
        result = dict(name=vm.name, state='missing', engine='vphone-hv')
        if not (vm/'config.plist').is_file() or not (vm/'Disk.img').is_file():
            return result
        config = plistlib.loads((vm/'config.plist').read_bytes())
        result['memory_mb'] = config['memorySize']//(1024*1024)
        info = vm/'restore-info.json'
        if info.is_file():
            result['version'] = json.loads(info.read_text()).get('ios',{}).get('version')
        phase = stage(self.home/(vm.name+'.log'))
        if running(vm):
            result['state'] = 'connecting'
        elif self.process():
            result['state'] = 'starting'
        elif phase in ('install','restore','patch','cloud'):
            if setting_up(vm):
                result['state'] = phase
            else:
                result['state'] = 'incomplete'
                result['problem'] = 'Setup was interrupted. After a completed restore, run ./surface ios resume.'
        elif not (vm/'hv-fw/boot-manifest-hash.txt').is_file() or (
                phase=='failed' and 'installation failed' in tail(self.home/(vm.name+'.log')).split('===')[-1]):
            result['state'] = 'incomplete'
            reason = tail(self.home/(vm.name+'.install.log'))
            if 'failed to mount' in reason.rsplit('[*] Patch preset:',1)[-1]:
                result['problem'] = 'Guest disk mount failed. The iOS restore is still saved.'
        elif not os.access(self.binary,os.X_OK):
            result['state'] = 'no-host'
        else:
            result['state'] = 'offline'
            if self.pidfile.exists():
                result['problem'] = 'Previous host exited. Check the boot log before retrying.'
        return result

    def start(self):
        if not self.vm.is_dir():
            raise Failure(409,'No saved iPhone')
        with (self.vm/'.surface-start.lock').open('a') as lock:
            fcntl.flock(lock,fcntl.LOCK_EX)
            info = self.status()
            if info['state'] in ('connecting','starting'):
                return dict(info,reused=True)
            if info['state'] != 'offline':
                raise Failure(409,info.get('problem','iPhone is not ready: '+info['state']))
            if disk_users(self.vm):
                raise Failure(409,'iPhone disk already in use')
            # Left by a host that crashed.
            self.socket.unlink(missing_ok=True)
            config = self.vm/'config.plist'
            args = [self.binary,'--config',config,'--headless']
            daemon = self.host/'Resources/guest-resources/vphoned'
            if daemon.is_file():
                args.extend(['--vphoned-bin',daemon])
            env = dict(os.environ,VPHONE_ROOT=str(self.home),VPHONE_LIBRARY_ROOT=str(self.vm.parent))
            with self.log.open('ab') as output:
                output.write(time.strftime('\n=== Surface boot %Y-%m-%d %H:%M:%S ===\n').encode())
                output.flush()
                self.child = subprocess.Popen(args,cwd=self.vm,env=env,stdin=subprocess.DEVNULL,
                    stdout=output,stderr=subprocess.STDOUT,start_new_session=True)
            self.pidfile.write_text(str(self.child.pid))
            info.pop('problem',None)
            return dict(info,state='starting',reused=False)

    def stop(self):
        pid = self.process()
        users = disk_users(self.vm)
        if not pid or not any(a==f'p{pid}' and b=='cvphone-hv' for a,b in zip(users,users[1:])):
            raise Failure(409,'No Surface host confirmed on this disk')
        os.kill(pid,signal.SIGINT)
        for _ in range(60):
            if not self.process() and not listening(self.socket):
                self.pidfile.unlink(missing_ok=True)
                return self.status()
            time.sleep(.5)
        raise Failure(409,'Shutdown still pending. The host was not forcibly stopped.')


def verify(path, timeout=60):
    """Require live guest RPC, lossless framebuffer and accessibility elements."""
    phone = IPhone(path)
    deadline = time.monotonic()+timeout
    problem = 'No guest socket'
    while True:
        if Path(path).is_socket():
            try:
                phone.identify()
                width,height = geometry(phone.capture())
                layers = phone.tree()
                if layers:
                    return dict(name=phone.name,ios=phone.version,width=width,height=height,
                                layers=len(layers),state='verified')
                problem = 'Empty guest accessibility tree'
            except (OSError,Failure,KeyError,TypeError,ValueError) as error:
                problem = str(error)
        if time.monotonic()>=deadline:
            raise Failure(503,'iPhone not verified: '+problem)
        time.sleep(1)
