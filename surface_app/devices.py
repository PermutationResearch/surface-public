"""Device lifecycle, lease and gesture handling."""
import json
import os
import threading
import time
from collections import deque
from pathlib import Path

from .httpd import Failure
from .machines import listening
from .transports import IPhone, Android, adb


def match(layers, query):
    if not isinstance(query, dict) or not query:
        raise Failure(400, 'Empty selector')
    for row in layers:
        if all(row.get(k) == v for k, v in query.items()):
            return row
    raise Failure(400, 'No matching element')


def center(row):
    rect = row['frame']
    return rect['x'] + rect['w'] / 2, rect['y'] + rect['h'] / 2


def notes_route(notes, method, path, data):
    if method == 'POST':
        if not path:
            notes.append(dict(id=len(notes), text=str(data['text']), done=False, replies=[]))
        else:
            i = int(path[0])
            if not 0 <= i < len(notes):
                raise Failure(404, 'No such note')
            if 'reply' in data:
                notes[i]['replies'].append(str(data['reply']))
            if 'done' in data:
                notes[i]['done'] = bool(data['done'])
    elif method != 'GET':
        raise Failure(405, 'Use GET or POST')
    return {'notes': notes}


class Claim:
    """Who has a phone to itself, and until when."""
    owner = ''
    until = duration = 0


class Phone:
    def __init__(self, backend, folder, before=None):
        self.io = backend
        self.lock = threading.RLock()
        self.log = deque(maxlen=200)
        self.attempts = self.failures = 0
        self.last = self.app = ''
        # The same phone after a lost connection still belongs to its agent.
        same = before and (before.io.model, before.io.avd) == (backend.model, backend.avd)
        self.claim = before.claim if same else Claim()
        self.look = 0
        self.seen = None
        self.path = folder / (backend.id.encode().hex() + '.json')
        self.notes = json.loads(self.path.read_text()) if self.path.is_file() else []

    def agent(self):
        return self.claim.owner if time.monotonic() < self.claim.until else ''

    def summary(self):
        dev = self.io
        return dict(id=dev.id, model=dev.model, name=dev.name, platform=dev.platform,
                    width=dev.width, height=dev.height, density=dev.scale, app=self.app,
                    answering=True, power='on', agent=self.agent(), last=self.last,
                    open_notes=sum(not n['done'] for n in self.notes), **{dev.platform: dev.version})

    def see_app(self):
        """Which app is in front, unless the phone is busy with an action."""
        if self.lock.acquire(False):
            try:
                self.app = self.io.foreground()
            finally:
                self.lock.release()

    def observe(self):
        self.look += 1
        self.seen = self.io.tree()
        self.io.measure()
        lines = []
        for i, row in enumerate(self.seen, 1):
            x, y = center(row)
            title = row['label'] or row['text'] or row['testID'] or row['role']
            lines.append(f'{i}. {title} ({x:g},{y:g})')
        return {'look': self.look, 'screen': '\n'.join(lines)}

    def run(self, a):
        kind = a['type']
        if 'n' in a:
            if (a.get('look') != self.look or not self.seen or not 1 <= a['n'] <= len(self.seen)
                    or self.seen != self.io.tree()):
                raise Failure(409, 'Screen changed. Request another look.')
            a['x'], a['y'] = center(self.seen[a['n'] - 1])
        if 'query' in a:
            a['x'], a['y'] = center(match(self.io.tree(), a['query']))
        if kind in ('tap', 'long_press', 'swipe', 'scroll') or 'x' in a:
            # It may have been turned since the last picture.
            self.io.measure()
        w, h = self.io.width, self.io.height
        if kind == 'scroll':
            dx, dy = a.get('dx', 0), a.get('dy', 0)
            a.update({'from': [(w + dx)/2, (h + dy)/2], 'to': [(w - dx)/2, (h - dy)/2]})
            kind = 'swipe'
        points = []
        aimed = kind == 'type' and ('n' in a or 'query' in a)
        if kind in ('tap', 'long_press') or aimed:
            points = [(a['x'], a['y'])]
        elif kind == 'swipe':
            points = [a['from'], a['to']]
        if not all(0 <= x < w and 0 <= y < h for x, y in points) or not 0 <= a.get('ms', 0) <= 30000:
            raise Failure(400, 'Invalid gesture')
        self.seen = None
        if aimed:
            # The field gets the keyboard first, or another one would be typed in.
            self.io.act('tap', a)
            time.sleep(0.4)
        self.io.act(kind, a)
        if 'rotation' in a:
            self.io.measure()

    def perform(self, data):
        agent = data.get('agent') or data.get('by')
        if self.agent() and agent != self.claim.owner:
            raise Failure(409, 'Device already claimed')
        if agent and agent == self.agent():
            self.claim.until = time.monotonic() + self.claim.duration
        steps = data.get('actions', [data])
        if not isinstance(steps, list) or not 1 <= len(steps) <= 50:
            raise Failure(400, 'Expected 1 to 50 actions')
        result = dict(ok=True, done=0, detail='', app=self.app, open_notes=self.summary()['open_notes'])
        for a in steps:
            self.attempts += 1
            self.last = str(a.get('type', ''))[:40] if isinstance(a, dict) else ''
            try:
                self.run(dict(a))
                result['done'] += 1
            except (TypeError, ValueError, KeyError, OSError, Failure) as e:
                self.failures += 1
                result.update(ok=False, detail=str(e) if isinstance(e, Failure) else 'Invalid device action')
            self.log.append(dict(action=self.last, ok=result['ok'], agent=agent, time=time.time()))
            if not result['ok']:
                break
        try:
            self.see_app()
        except (OSError, Failure):
            pass  # The actions were made all the same.
        result['app'] = self.app
        if result['ok'] and data.get('then') == 'look':
            result.update(self.observe())
        return result

    def route(self, method, path, data):
        key = path[0] if path else ''
        with self.lock:
            if key == 'notes':
                out = notes_route(self.notes, method, path[1:], data)
                if method == 'POST':
                    tmp = self.path.with_suffix('.tmp')
                    tmp.write_text(json.dumps(self.notes))
                    tmp.replace(self.path)
                return out
            if method == 'GET':
                if key == '':
                    return self.summary()
                if key == 'tree':
                    return dict(layers=self.io.tree())
                if key == 'look':
                    return self.observe()
                if key == 'log':
                    return dict(log=list(self.log))
                if key == 'screenshot.png':
                    return 'image/png', self.io.capture()
                if key == 'video' and isinstance(self.io, Android):
                    return 'video/h264', self.io.video()
            if method == 'POST':
                if key == 'actions':
                    return self.perform(data)
                if key == 'release':
                    if data.get('agent') != self.agent():
                        raise Failure(409, 'Claim owner required')
                    self.claim.until = 0
                    return dict(ok=True)
        raise Failure(404, 'No such device operation')


class Devices:
    def __init__(self, folder, executable, path):
        self.folder = folder / 'phones'
        self.folder.mkdir(exist_ok=True)
        self.executable, self.path = executable, path
        self.managed = os.getenv('SURFACE_ANDROID_HOME')
        self.phones = {}
        # Claimed phones that adb does not list now, until their claims end.
        self.away = {}
        self.lock = threading.Lock()
        self.progress = None
        self.problem = ''

    def local_android(self,fields,model):
        serial = fields[0]
        dev = Android(self.executable,serial,model)
        if not self.managed:
            return dev
        # Match the AVD and address this connection even if the port is reused.
        transport = next((v.partition(':')[2] for v in fields if v.startswith('transport_id:')),None)
        if not serial.startswith('emulator-') or not transport:
            return None
        for file in Path(self.managed).glob('phone-*.json'):
            profile = json.loads(file.read_text())
            if profile['serial']!=serial:
                continue
            dev.target = ('-t',transport)
            if dev.cmd('emu','avd','name').decode().splitlines()[:1]!=[profile['name']]:
                return None
            if dev.shell('getprop','sys.boot_completed').strip()!='1':
                return None
            dev.id = profile['id']
            dev.name = 'Surface Android '+str(profile['slot'])
            return dev
        return None

    def discover(self, wait=False):
        """Look for phones. One look at a time is enough for everybody: `wait` is for
        those who need what it finds, and not only what is known already."""
        if not self.lock.acquire(False):
            if wait:
                with self.lock:
                    pass
            return
        try:
            active = {}
            problems = []
            candidates = []
            if self.path and listening(self.path):
                candidates.append(IPhone(self.path))
            if self.executable and self.executable != 'off':
                try:
                    for line in adb(self.executable, 'devices', '-l', timeout=4).decode().splitlines():
                        fields = line.split()
                        if len(fields) > 1 and fields[1] == 'device':
                            model = next((f[6:] for f in fields if f.startswith('model:')), fields[0])
                            try:
                                dev = self.local_android(fields,model)
                                if dev:
                                    candidates.append(dev)
                            except (Failure,OSError,KeyError,ValueError):
                                problems.append('Local Android profile or transport unavailable')
                except Failure as e:
                    problems.append(str(e))
            for dev in candidates:
                try:
                    phone = self.phones.get(dev.id)
                    if not phone or (isinstance(dev,Android) and (dev.target!=phone.io.target or phone.io.replaced())):
                        dev.identify()
                        phone = Phone(dev, self.folder, phone or self.away.get(dev.id))
                    phone.see_app()
                    active[dev.id] = phone
                except (Failure, OSError, ValueError, KeyError, TypeError, IndexError):
                    problems.append(f'{dev.name} is not responding')
            self.away = {key: phone for key, phone in {**self.away, **self.phones}.items()
                         if key not in active and phone.agent()}
            self.phones = active
            self.problem = '; '.join(problems)
        finally:
            self.lock.release()

    def route(self, method, parts, data):
        if not parts and method == 'GET':
            self.discover()
            return dict(devices=[p.summary() for p in self.phones.values()],
                        problem=self.problem, ios_setup=self.progress)
        if parts == ['claim'] and method == 'POST':
            self.discover(wait=True)
            if not data.get('agent'):
                raise Failure(400, 'Agent required')
            target = data.get('id')
            if target is not None and target not in self.phones:
                raise Failure(404,'No such phone')
            for p in self.phones.values():
                if target is not None and p.io.id!=target:
                    continue
                with p.lock:
                    if not p.agent() or (target and p.agent()==data['agent']):
                        p.claim.owner = data['agent']
                        p.claim.duration = min(3600, max(1, int(data.get('seconds', 60))))
                        p.claim.until = time.monotonic() + p.claim.duration
                        return p.summary()
            raise Failure(409, 'No free phone')
        if parts and parts[0] not in self.phones:
            self.discover(wait=True)
        if method == 'POST' and parts[1:] == ['release'] and parts[0] in self.away:
            return self.away[parts[0]].route(method, parts[1:], data)
        if not parts or parts[0] not in self.phones:
            raise Failure(404, 'No such phone')
        phone = self.phones[parts[0]]
        if phone.io.replaced():
            self.discover()
            raise Failure(409, 'This phone is gone, and another one has taken its place')
        return phone.route(method, parts[1:], data)
