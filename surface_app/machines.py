"""Discover existing local VM state. Never provision or replace a guest at startup."""
import json
import os
from pathlib import Path
import re
import subprocess
import time
import zipfile


def ios_home():
    if os.getenv('SURFACE_IOS_HOME'):
        return Path(os.environ['SURFACE_IOS_HOME'])
    return Path('/Volumes/SurfaceIOS/surface-vphone')


def machine():
    name = os.getenv('SURFACE_IOS_MACHINE', 'Surface16')
    if not re.fullmatch(r'[\w-][\w.-]*', name):
        raise ValueError('Invalid machine name')
    return ios_home() / 'library' / name


def vm_socket():
    return os.getenv('SURFACE_IOS_VM_SOCKET', str(machine() / 'vphone.sock'))


def stage(log):
    if not log.is_file():
        return None
    with log.open('rb') as stream:
        stream.seek(max(0, log.stat().st_size - 16384))
        lines = stream.read().decode('utf-8', errors='replace').splitlines()
    for line in reversed(lines):
        if 'CFW VM created' in line or 'vphoned ping succeeded' in line:
            return None
        if line.startswith(('Error:', '[-]', '[!] Error')):
            return 'failed'
        if 'Restoring cloudOS' in line:
            return 'cloud'
        if line.startswith('==='):
            for k, v in [('boot', 'boot'), ('cfw', 'install'), ('restore', 'restore'), ('patch', 'patch')]:
                if k in line.lower():
                    return v
            return None
    return None


class Progress:
    def __init__(self):
        self.vm = machine()
        self.log = ios_home() / (self.vm.name + '.log')
        self.folder = None
        self.sizes = {}
        self.started = None

    def index(self, folder, phone):
        self.folder = folder
        self.started = None
        self.sizes = {}
        cache = Path(os.getenv('SURFACE_IOS_IPSWS', ios_home() / 'ipsws'))
        if not cache.is_dir():
            cache = Path('/Volumes/LaCie/Surface-vphone-ipsws')
        archives = [f for f in cache.glob('*.ipsw') if not f.name.startswith('.')]
        prefix = phone.name.replace(',', '_')
        for name, files in [(phone.name, [p for p in archives if p.name.startswith(prefix)]),
                            ('cloudOS', [p for p in archives if not p.name.startswith(('iPhone', 'iPad'))])]:
            if len(files) != 1:
                self.sizes = {}
                return
            with zipfile.ZipFile(files[0]) as z:
                for member in z.infolist():
                    if not member.is_dir():
                        self.sizes[name + '/' + member.filename] = member.file_size

    def measure(self):
        phase = stage(self.log)
        folder = max(self.vm.glob('.firmware-prepare-*'), key=lambda p: p.stat().st_mtime, default=None)
        if folder is None:
            if phase == 'install':
                work = [p for p in self.vm.parent.glob('.vphone-cfw.*') if (p/'Disk.img').is_file()]
                if len(work) == 1:
                    data = work[0]
                    image = data / 'SystemOS.dmg'
                    return dict(stage=phase, image_bytes=image.stat().st_size if image.is_file() else 0,
                                finalizing=(data / 'vphoned').is_file(),
                                system_mounted=(data / 'system').is_mount(),
                                os_mounted=(data / 'mnt-os').is_mount(),
                                app_mounted=(data / 'mnt-app').is_mount(),
                                disk_bytes=(data/'Disk.img').stat().st_blocks*512)
            return {'stage': phase} if phase else None
        phone = next(folder.glob('iPhone*_Restore'), None)
        cloud = folder / 'cloudOS'
        if not cloud.is_dir() or not phone:
            return {'stage': phase or 'cloud'}
        if folder != self.folder:
            self.index(folder, phone)
        size = last = 0
        for tree in (phone, cloud):
            for path in tree.rglob('*'):
                if not path.is_file():
                    continue
                key = str(path.relative_to(folder))
                if self.sizes and key not in self.sizes:
                    continue
                st = path.stat()
                size += min(st.st_size, self.sizes.get(key, st.st_size))
                last = max(last, st.st_mtime)
        if self.started is None:
            self.started, self.initial = time.time(), size
        elapsed = last - self.started
        rate = (size-self.initial)/elapsed if elapsed >= 10 else 0
        total = sum(self.sizes.values())
        return dict(stage='extract', written=size, total=total, updated=int(last), speed=round(rate),
                    version=phone.name.split('_')[1], eta=round((total-size)/rate) if rate > 0 and total > size else None)

    def run(self, devices, pipe):
        if pipe:
            for line in pipe:
                try:
                    sample = json.loads(line)
                    devices.progress = sample if isinstance(sample, dict) else None
                except ValueError:
                    continue
            return
        while True:
            try:
                devices.progress = self.measure()
            except (OSError, zipfile.BadZipFile, IndexError):
                devices.progress = None
            time.sleep(10)


def manage_ios(command):
    vm = machine()
    home = ios_home()
    executable = Path(os.getenv('VPHONE_CLI', Path.home() /
        'Library/Application Support/Surface/vphone-3.1.1/VPhone.bundle/Contents/MacOS/vphone-cli'))
    if not (vm / 'Disk.img').is_file():
        raise ValueError('Existing iPhone disk required')
    if command == 'start' and stage(home / (vm.name + '.log')) in ('install', 'restore', 'patch', 'failed'):
        raise ValueError('Finish the saved installation first')
    args = {'status': ['list'], 'start': ['launch', vm.name, '--detach'], 'stop': ['stop', vm.name]}
    env = dict(os.environ, VPHONE_ROOT=str(home), VPHONE_LIBRARY_ROOT=str(vm.parent),
               TMPDIR=str(home / 'tmp'), XDG_CACHE_HOME=str(home / 'cache'))
    return subprocess.run([executable, 'vm', *args[command]], env=env, cwd=home).returncode


def samsung():
    root = Path.home() / 'Samsung-Phone-Emulator'
    disk = root / 'run-macos/S23-disk.img'
    original = root / 'boot-inputs/S23/disk.img'
    for file in [disk, original, Path(str(disk)+'.hwvault'), Path(str(disk)+'.efs-overlay')]:
        if not file.is_file() or not file.stat().st_size:
            raise ValueError('Missing saved Samsung state. Check that the external disk is mounted.')
    if original.samefile(disk) or disk.stat().st_size != original.stat().st_size:
        raise ValueError('Expected a separate, complete Samsung working disk')
    owners = subprocess.run(['lsof', '-nP', '-Fc', disk], capture_output=True, text=True)
    names = [line[1:] for line in owners.stdout.splitlines() if line.startswith('c')]
    if owners.returncode == 0 and names == ['dm2q-emu']:
        print('Samsung already running')
        return 0
    if owners.returncode != 1 or owners.stderr or owners.stdout:
        raise ValueError('Samsung disk busy or ownership unknown')
    subprocess.run([os.getenv('SURFACE_ADB', 'adb'), 'start-server'], check=True)
    return subprocess.run(['/bin/sh', 'tools/macos/run-stock.sh', '--firmware', 'boot-inputs/S23',
                           '--ram', '4G', '--run-seconds', '0'], cwd=root,
                          env=dict(os.environ, DM2Q_SLOW_DISK='1')).returncode


def avds():
    folder = Path(os.getenv('ANDROID_AVD_HOME', Path.home() / '.android/avd'))
    return sorted(p.stem for p in folder.glob('*.ini') if re.fullmatch(r'[\w.-]+', p.stem))


def start_android(name):
    if name not in avds():
        raise ValueError('Choose an existing Android virtual device')
    runtime = Path(os.getenv('ANDROID_HOME', Path.home() / 'Library/Android/sdk')) / 'emulator/emulator'
    proc = subprocess.Popen([runtime, '-avd', name], stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    return dict(name=name, pid=proc.pid)


def resume_ios():
    """Finish a saved install without invoking any firmware preparation commands."""
    vm = machine()
    home = vm.parent.parent
    log = home / (vm.name + '.log')
    launcher = Path(__file__).resolve().parents[1] / 'scripts' / 'ios-vm.sh'
    if (vm / 'vphone.sock').is_socket():
        return subprocess.run([launcher, 'check']).returncode
    if stage(log) in ('install', 'patch', 'restore', 'cloud', 'boot'):
        raise ValueError('Setup is already in progress. Check the local dashboard.')
    if not (home / (vm.name + '.restore.log')).is_file():
        raise ValueError('A completed restore is required. No firmware was changed.')
    installed = False
    if log.exists():
        with log.open('rb') as f:
            f.seek(max(0, log.stat().st_size - 8192))
            installed = b'CFW VM created.' in f.read()
    if not installed:
        print('Stay at the Mac to approve guest disk mounts as they appear.', flush=True)
        result = subprocess.run([launcher, 'install'])
        if result.returncode:
            return result.returncode
    with log.open('a') as f:
        print('=== First boot check ===', file=f, flush=True)
        for step in ('start', 'check'):
            result = subprocess.run([launcher, step])
            if result.returncode:
                print('Error: first boot was not verified. Check VM status.', file=f)
                return result.returncode
        print('CFW VM created. Surface live check passed.', file=f)
    return 0

