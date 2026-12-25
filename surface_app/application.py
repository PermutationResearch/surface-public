"""HTTP-independent session registry, actions and durable chat checkpoints."""
import base64
import json
import re
import secrets
import threading
import time
from pathlib import Path

from . import pixels
from .machines import avds, start_android
from .devices import Devices, notes_route
from .httpd import Failure, encode, MIB
from .simulator import Simulator, EXAMPLES, PROFILES, COMPONENTS


def ticket():
    return json.loads((EXAMPLES / 'condo/check-ticket.json').read_text())


class Session:
    def __init__(self, folder, key, opts, chat, simulator=None):
        self.lock = threading.RLock()
        self.touched = time.monotonic()
        self.file = folder / (key + '.json') if chat else None
        self.id = key
        self.sim = simulator or Simulator(opts)
        self.budget = int(opts.get('budget', 8))
        if not 1 <= self.budget <= 256:
            raise Failure(400, 'Invalid budget')
        self.notes = opts.get('notes', [])
        self.history = opts.get('history', [f'Opened {self.sim.name}'])
        self.failed = False
        self.agent = opts.get('agent') if isinstance(opts.get('agent'), str) else ''
        self.label = opts.get('name') if isinstance(opts.get('name'), str) else ''
        self.frames = {}
        self.capture({'type': 'start'})

    def capture(self, action):
        # Layout produces fresh nodes on each step. Keep previous layouts by reference.
        sim = self.sim
        revision = str(sim.state['revision'])
        if self.frames and next(reversed(self.frames.values()))['nodes'] == sim.nodes:
            return
        self.frames[revision] = dict(title=sim.screen['title'], action=action['type'],
                                     width=sim.width, height=sim.height, nodes=sim.nodes)
        while len(self.frames) > 32 or sum(len(f['nodes']) for f in self.frames.values()) > 4096:
            del self.frames[next(iter(self.frames))]

    def graphics(self):
        return getattr(getattr(self.sim,'program',None),'graphics',None)

    def close(self):
        program = getattr(self.sim,'program',None)
        if getattr(program,'platform',None)=='Android':
            program.close()
        gpu = self.graphics()
        if gpu:
            gpu.close()

    def gpu_frame(self):
        gpu = self.graphics()
        if not gpu or not gpu.live:
            raise Failure(409, 'Session has no live GPU')
        if not gpu.active:
            return dict(active=False)
        before = gpu.latest
        frame = gpu.tick(self.sim.program,1/30)
        self.sim.native['gpu'] = dict(gpu.stats,live=True,active=gpu.active)
        if not gpu.active:
            self.sim.refresh()
            self.sim.state['revision'] += 1
            self.capture({'type':'gpu'})
        if frame and frame is not before:
            return 'image/png', frame[3]
        return dict(active=gpu.active)

    def save(self):
        if self.file:
            tmp = self.file.with_suffix('.tmp')
            tmp.write_bytes(encode(dict(app=self.sim.app, spec=self.sim.spec, budget=self.budget,
                                        notes=self.notes, name=self.label, agent=self.agent,
                                        resume=self.sim.state, history=self.history)))
            tmp.replace(self.file)

    def summary(self):
        return dict(id=self.id, app=self.sim.app, name=self.sim.name, screen=self.sim.screen,
                    revision=self.sim.state['revision'], failed=self.failed,
                    native=getattr(self.sim, 'native', None),
                    label=self.label, agent=self.agent, last=next(reversed(self.frames.values()))['action'],
                    frame_ids=list(self.frames),
                    open_notes=sum(not n['done'] for n in self.notes),
                    chat=self.id if self.file else None, messages=len(self.history))

    def view(self):
        count = len(self.history)
        stride = max(1, (count+self.budget-1)//self.budget)
        items = []
        for first in range(0, count, stride):
            group = self.history[first:first+stride]
            text = group[0][:160]
            if len(group) > 1:
                text += ' … ' + group[-1][:160]
            if any(t.startswith('Failed') for t in group):
                text = 'Failed · ' + text
            items.append(dict(id=first, n=len(group), text=text))
        return dict(items=items, messages=count)

    def zoom(self, data):
        start = int(data.get('id', data.get('lo', 0)))
        end = start + int(data['n']) if 'n' in data else int(data.get('hi', start+1))
        if not 0 <= start < end <= len(self.history):
            raise Failure(400, 'Range outside chat history')
        if data.get('direction') == 'out':
            return self.view()
        pivot = (end+start+1)//2
        rows = []
        for lo, hi in ((start, pivot), (pivot, end)):
            if lo < hi:
                text = self.history[lo] if hi-lo == 1 else ' … '.join([self.history[lo][:128], self.history[hi-1][:128]])
                rows.append(dict(id=lo, n=hi-lo, text=text))
        return dict(items=rows, text='\n'.join(f"{r['id']}+{r['n']}|{r['text']}" for r in rows)[:65536])

    def image(self):
        return pixels.draw(self.sim.width, self.sim.height, self.sim.nodes)

    def screenshot(self):
        gpu = self.graphics()
        if gpu and gpu.active and gpu.latest:
            return gpu.latest[3]
        return pixels.png(self.sim.width, self.sim.height, self.image())

    def perform(self, data):
        out = self.sim.run(data, self.capture)
        actions = data.get('actions', [data])
        if isinstance(actions, list):
            for a in actions[:out['done']]:
                name = a['type']
                if name == 'tap':
                    target = a.get('query', {}).get('testID', '')
                    name = 'Tapping ' + target.replace('-', ' ').capitalize()
                self.history.append(name)
        self.failed = not out['ok']
        if self.failed:
            self.history.append('Failed · ' + out['detail'])
        return out

    def message(self, body):
        if 'text' in body:
            text = body['text']
            if not isinstance(text, str):
                raise Failure(400, 'Expected message text')
            if len(text.encode()) > MIB:
                raise Failure(413, 'Message too long')
            self.history.append(text)
            return dict(ok=True, view=self.view())
        tool = body['tool'].removeprefix('surface.')
        inputs = body.get('input', {})
        if tool == 'inspect':
            output = self.sim.observe()
        elif tool == 'screenshot':
            output = {'png_base64': base64.b64encode(self.screenshot()).decode()}
        elif tool == 'close':
            output = {'ok': True}
        else:
            output = self.perform(inputs if tool in ('act', 'actions') else dict(inputs, type=tool))
        self.history.append('Tool ' + tool)
        return dict(output=output, view=self.view())

    def route(self, method, path, data):
        self.touched = time.monotonic()
        action = path[0] if path else ''
        if action == 'notes':
            return notes_route(self.notes, method, path[1:], data)
        if method == 'GET':
            if action == '':
                return self.summary()
            if action == 'log':
                return dict(lines=self.history)
            if action == 'view':
                return self.view()
            if action == 'screen':
                return self.sim.screen
            if action == 'frames':
                frame = self.frames.get(path[1]) if len(path) == 2 else None
                if frame is None:
                    raise Failure(404, 'Frame no longer available')
                return frame
            if action == 'recording':
                return self.sim.state
            if action == 'observe':
                return self.sim.observe()
            if action == 'tree':
                return dict(nodes=self.sim.nodes)
            if action == 'stamps':
                return dict(width=self.sim.width, height=self.sim.height, nodes=self.sim.nodes)
            if action == 'media.mp4' and getattr(self.sim,'native',{}).get('media'):
                from .builds import resource
                program = self.sim.program
                return 'video/mp4', resource(program,program.root.fields['player'].fields['file'])
            if action == 'screenshot.png':
                return 'image/png', self.screenshot()
        if method == 'POST':
            if action == 'gpu-frame':
                return self.gpu_frame()
            if action == 'diff':
                raw = data if isinstance(data, bytes) else base64.b64decode(data['oracle_png'], validate=True)
                tolerance = 0 if isinstance(data, bytes) else data.get('tolerance', 0)
                return pixels.diff(raw, self.sim.width, self.sim.height, self.image(), tolerance)
            if action == 'example' and data.get('task') == 'ticket' and self.sim.app == 'condo':
                return self.perform(ticket())
            if action == 'actions':
                if self.graphics() and self.graphics().active:
                    raise Failure(409,'Wait for the live GPU run to finish')
                return self.perform(data)
            if self.file:
                if action == 'zoom':
                    return self.zoom(data)
                if action == 'messages':
                    return self.message(data)
                if action == 'subagents' and data.get('task') == 'ticket':
                    return dict(report=self.perform(ticket()), view=self.view())
        raise Failure(404, 'Unknown session operation')


class Application:
    def __init__(self, folder, adb, socket):
        self.folder = Path(folder)
        self.folder.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.chatdir = self.folder / 'surface-chats'
        self.chatdir.mkdir(exist_ok=True)
        self.ios_host = None
        self.devices = Devices(self.folder, adb, socket)
        self.opened = {}
        self.launching = 0
        self.lock = threading.RLock()

    def open_package(self, package, profile='phone'):
        from .webview import WebSession
        with self.lock:
            if self.launching + sum(isinstance(s, WebSession) for s in self.opened.values()) >= 4:
                raise Failure(409, 'Close a packaged app before opening another (4 open)')
            self.launching += 1
        try:
            key = secrets.token_hex(12)
            session = WebSession(key, package, profile)
            with self.lock:
                self.opened[key] = session
            return session.summary()
        finally:
            with self.lock:
                self.launching -= 1

    def close(self):
        for session in list(self.opened.values()):
            session.close()

    def snapshot(self):
        with self.lock:
            now = time.monotonic()
            for key, instance in list(self.opened.items()):
                if now - instance.touched > 1800:
                    del self.opened[key]
                    instance.close()
            rows = [s.summary() for s in self.opened.values()]
        return dict(sessions=rows, chats=[s for s in rows if s['chat']])

    def create(self, opts, chat, simulator=None):
        if set(opts) - {'app', 'spec', 'device', 'resume', 'restore', 'budget', 'agent', 'name'}:
            raise Failure(400, 'Unknown session option')
        key = secrets.token_hex(12)
        with self.lock:
            if 'restore' in opts:
                key = opts['restore']
                if not chat or not re.fullmatch('[0-9a-f]{24}', key):
                    raise Failure(400, 'Invalid saved chat')
                if key in self.opened:
                    raise Failure(409, 'Chat already active')
                path = self.chatdir / (key + '.json')
                if not path.exists():
                    raise Failure(404, 'No saved chat')
                opts = json.loads(path.read_bytes())
            if len(self.opened) >= 1024:
                raise Failure(409, 'Session capacity reached')
            session = Session(self.chatdir, key, opts, chat, simulator)
            session.save()
            self.opened[key] = session
            summary = session.summary()
            return dict(session=summary, chat=summary) if chat else summary

    def route(self, method, parts, data):
        group, *rest = parts
        if group=='health' and method=='GET' and not rest:
            from .health import snapshot
            return snapshot()
        if group=='compat-lab' and method=='GET' and not rest:
            report = Path(__file__).resolve().parents[1]/'var/compat-lab/report.json'
            if not report.is_file():
                return dict(total=0)
            return json.loads(report.read_bytes())
        if group=='releases' and method=='POST' and (len(rest)==1 or rest[1:]==['live']):
            from .releases import read
            data,controller = read(rest[0])
            return self.route('POST',['builds','native-live' if len(rest)==2 else 'native']+([controller] if controller else []),data)
        if group=='builds' and method=='POST' and isinstance(data,bytes):
            if rest and (rest[0] not in ('native','native-live') or len(rest)>2):
                raise Failure(404,'Unknown build endpoint')
            from .builds import open_native, LIMIT
            from .packages import Package
            package = None if rest else Package.detect(data)
            if package:
                return self.open_package(package)
            if len(data) > LIMIT:
                raise Failure(422, 'Native development builds must be at most 8 MiB.')
            try:
                simulator = open_native(data,live=rest[:1]==['native-live'],controller=rest[1] if len(rest)==2 else None)
            except ValueError as e:
                raise Failure(400, str(e)) from e
            return self.create({}, False, simulator)
        if group == 'ios' and self.ios_host and rest==['start'] and method=='POST':
            return self.ios_host.start()
        if group == 'devices':
            result = self.devices.route(method, rest, data)
            if self.ios_host and not rest and method=='GET':
                info = self.ios_host.status()
                if any(phone['platform']=='ios' for phone in result['devices']):
                    info['state'] = 'online'
                    result['ios_setup'] = None
                result['ios_host'] = info
            return result
        if group == 'phones' and not rest:
            if method == 'GET':
                return dict(phones=avds())
            if method == 'POST':
                return start_android(data['name'])
        if group == 'metrics' and method == 'GET':
            lines = []
            for phone in self.devices.phones.values():
                for name, count in [('actions', phone.attempts), ('failures', phone.failures)]:
                    lines.append('surface_' + name + '_total{device=' + json.dumps(phone.io.id) + '} ' + str(count))
            return 'text/plain', ('\n'.join(lines) + '\n').encode()
        if group == 'apps' and method == 'GET':
            from .releases import available
            return dict(apps=[f.parent.name for f in EXAMPLES.glob('*/app.json')],releases=available(),
                        runtime_tools=True)
        if group == 'capabilities' and method == 'GET':
            return dict(devices=PROFILES, components=COMPONENTS, platforms=['android', 'ios', 'simulator'])
        if group == 'scrape':
            from .scrape import ScrapeError, inspect_profile, prepare, read, scrape, status
            try:
                if method == 'GET' and not rest:
                    return status(self.folder)
                if method == 'POST' and not rest:
                    return scrape(self.folder, data)
                if rest[:1] == ['session']:
                    if method == 'POST' and rest == ['session']:
                        return prepare(self.folder, data)
                    if method == 'GET' and len(rest) == 2:
                        return inspect_profile(self.folder, rest[1])
                    raise Failure(404, 'Unknown endpoint')
                if method == 'GET' and len(rest) == 1:
                    query = data if isinstance(data, dict) else {}
                    return read(self.folder, rest[0], query.get('section', 'records'),
                                int(query.get('limit', 25)), int(query.get('offset', 0)))
                raise Failure(404, 'Unknown endpoint')
            except ScrapeError as error:
                raise Failure(error.code, str(error)) from error
            except (TypeError, ValueError) as error:
                raise Failure(400, str(error)) from error
        if group not in ('sessions', 'chats'):
            raise Failure(404, 'Unknown endpoint')
        if not rest:
            if method == 'GET':
                return {group: self.snapshot()[group]}
            if method == 'POST':
                return self.create(data, group == 'chats')
            raise Failure(405, 'Use GET or POST')
        key, *path = rest
        with self.lock:
            session = self.opened.get(key)
        if not session or (group == 'chats' and not session.file):
            raise Failure(404, 'Unknown session')
        with session.lock:
            if method == 'DELETE' and not path:
                with self.lock:
                    self.opened.pop(key, None)
                session.close()
                return dict(ok=True)
            out = session.route(method, path, data)
            if method == 'POST' and session.file:
                session.save()
                if path == ['messages'] and data.get('tool') == 'surface.close':
                    with self.lock:
                        self.opened.pop(key, None)
            return out
