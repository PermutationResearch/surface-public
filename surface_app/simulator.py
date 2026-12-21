"""Data-only display tree and deterministic virtual phone."""
import copy
import json
import re
from pathlib import Path

from .devices import match
from .httpd import Failure
from .transports import frame

EXAMPLES = Path(__file__).resolve().parents[1] / 'examples'
PROFILES = {'phone': (390, 844, 60), 'phone120': (390, 844, 120),
            'tablet': (768, 1024, 60), 'small': (320, 568, 60)}
COMPONENTS = ['View', 'Button', 'Text', 'TextInput', 'ScrollView', 'Pressable', 'Image', 'Switch']


def load_app(name):
    if not re.fullmatch(r'[A-Za-z0-9_-]+', name):
        raise Failure(400, 'Invalid app name')
    path = EXAMPLES / name / 'app.json'
    if not path.is_file():
        raise Failure(400, 'Unknown example')
    return json.loads(path.read_text())


def expand(value, values):
    def lookup(m):
        current = values
        for key in m.group(1).split('.'):
            current = current.get(key, '') if isinstance(current, dict) else ''
        return str(current)
    return re.sub(r'\{\{([\w.]+)\}\}', lookup, str(value or ''))


def dimension(value, default=0):
    return min(8192, max(0, int(value))) if isinstance(value, (int, float)) else default


class Layout:
    def __init__(self, state, screen):
        self.data = state
        self.nodes = []
        self.screen = screen
        self.missing = set()

    def layout(self, spec, values, box, clip, depth=0):
        if depth > 64 or len(self.nodes) >= 4096:
            raise Failure(400, 'Screen too complex')
        x, y, w, h = box
        kind, style = spec.get('type', 'View'), spec.get('style', {})
        button = kind in ('Button', 'Pressable')
        field = kind == 'TextInput'
        identifier = expand(spec.get('testID'), values)
        label = expand(spec.get('label') or spec.get('text'), values)
        if field:
            label = self.data['fields'].get(spec.get('name'), '') or spec.get('placeholder', '')
        if kind not in COMPONENTS:
            self.missing.add(kind)
            label = label or kind
        index = len(self.nodes)
        key = self.screen + ('/id/' + identifier if identifier else '/index/' + str(index))
        bg = '#2357d7' if button else '#eef3fb' if field else None
        owner = spec.get('onPress', {})
        node = dict(id=index, key=key, testID=identifier, role=kind, label=label,
                    name=spec.get('name'), frame=frame(x, y, w, h), focused=self.data['focus'] == key,
                    visible=w > 0 and h > 0 and y + h > clip[0] and y < clip[1],
                    actionable=bool(button or field or owner), size=dimension(style.get('fontSize'), 16),
                    background=style.get('backgroundColor', bg),
                    color=style.get('color', '#ffffff' if button else '#172338'),
                    border=style.get('borderColor', '#c7d0dd'), stroke=dimension(style.get('borderWidth')),
                    radius=dimension(style.get('borderRadius'), 9 if button or field else 0),
                    press={k: expand(v, values) if isinstance(v, str) else v for k, v in owner.items()})
        self.nodes.append(node)
        children = []
        horizontal = style.get('flexDirection') == 'row'
        axis = 'width' if horizontal else 'height'
        pad, gap = dimension(style.get('padding')), dimension(style.get('gap'))
        for child in spec.get('children', []):
            repeats = values.get(child['repeatFrom'], []) if 'repeatFrom' in child else [{}]
            for record in repeats:
                if len(children) >= 4096:
                    raise Failure(400, 'Too many children')
                css = child.get('style', {})
                weight = dimension(css.get('flex'))
                base = dimension(css.get(axis), 0 if weight else (110 if horizontal else 46))
                if child.get('children') and not weight and axis not in css and not horizontal:
                    base = 46 + 2*dimension(css.get('padding'))
                children.append((child, dict(values, **record), weight, base))
        amount = sum(t[2] for t in children)
        available = max(0, (w if horizontal else h) - pad*2 - gap*(len(children)-1)
                        - sum(t[3] for t in children))
        cursor = pad
        if kind == 'ScrollView':
            cursor -= self.data['scroll'].get(key, 0)
            clip = max(clip[0], y), min(clip[1], y+h)
        for child, env, weight, base in children:
            size = base + (round(available*weight/amount) if amount else 0)
            rect = (x+cursor, y+pad, size, h-pad*2) if horizontal else (x+pad, y+cursor, w-pad*2, size)
            self.layout(child, env, rect, clip, depth+1)
            cursor += size + gap


class Simulator:
    def __init__(self, opts):
        self.app = opts.get('app', 'condo')
        self.spec = opts.get('spec') or load_app(self.app)
        self.name = self.spec.get('name', self.app)
        state = opts.get('resume')
        if state:
            self.state = copy.deepcopy(state)
        else:
            profile = opts.get('device', 'phone')
            if profile not in PROFILES:
                raise Failure(400, 'Unknown device')
            w, h, hz = PROFILES[profile]
            self.state = dict(nav=[self.spec['entry']], fields={}, memory={}, focus=None,
                              storage=copy.deepcopy(self.spec.get('seed', {})), scroll={},
                              device=dict(name=profile, width=w, height=h, hz=hz),
                              revision=0, actions=[], ticks=0, dropped_actions=0)
        self.width, self.height = (self.state['device'][k] for k in ('width', 'height'))
        if (self.width, self.height) not in [p[:2] for p in PROFILES.values()]:
            raise Failure(400, 'Invalid dimensions')
        self.refresh()

    def refresh(self):
        s = self.state
        name = s['nav'][-1]
        screen = self.spec['screens'][name]
        view = Layout(s, name)
        w, h = self.width, self.height
        values = dict(s['storage'], **s['fields'])
        chrome = screen.get('chrome', {})
        title = chrome.get('title', self.name)
        heading = '‹  ' + title if chrome.get('back') else title
        view.layout(dict(type='Text', text=heading, testID='screen-title',
                         style={'fontSize': 22, 'backgroundColor': '#f0f4fc'},
                         onPress={'back': True} if chrome.get('back') else {}),
                    values, (0, 0, w, 68), (0, h))
        view.layout(screen['body'], values, (0, 68, w, h-68), (68, h))
        self.nodes = view.nodes
        self.screen = dict(device=s['device'], nav=s['nav'], revision=s['revision'],
                           title=title, missing_apis=sorted(view.missing))

    def observe(self):
        return dict(screen=self.screen, tree=self.nodes, revision=self.state['revision'], idle=True)

    def target(self, a):
        if 'query' in a:
            return match(self.nodes, a['query'])
        if 'x' in a and 'y' in a:
            for n in reversed(self.nodes):
                box = n['frame']
                if (n['actionable'] and n['visible'] and box['x'] <= a['x'] < box['x'] + box['w']
                        and box['y'] <= a['y'] < box['y'] + box['h']):
                    return n
            raise Failure(400, 'No control at that point')
        return match(self.nodes, {'focused': True})

    def go(self, name):
        if name not in self.spec['screens']:
            raise Failure(400, 'No such screen')
        self.state['nav'].append(name)
        self.state['focus'] = None

    def press(self, node):
        s = self.state
        storage, fields = s['storage'], s['fields']
        if node['role'] == 'TextInput':
            s['focus'] = node['key']
            return
        op = node['press']
        if 'submit' in op:
            if any(not fields.get(k, '').strip() for k in op['submit']):
                storage['error'] = 'Complete all fields'
                return
            storage['error'] = ''
            storage['last'] = {k: fields[k] for k in op['submit']}
        if 'send' in op:
            text = fields.pop(op['send'], '')
            if text:
                storage.setdefault('messages', []).append({'from': 'me', 'text': text})
        if 'param' in op:
            storage['ticket'] = next((t for t in storage.get('tickets', []) if t['id'] == op['param']), {})
        if 'go' in op:
            self.go(op['go'])
        elif op.get('back') and len(s['nav']) > 1:
            s['nav'].pop()

    def step(self, a):
        s, kind = self.state, a['type']
        if a.get('revision', s['revision']) != s['revision']:
            raise Failure(409, 'Stale screen revision')
        if kind in ('assert', 'wait'):
            if a.get('nav', s['nav'][-1]) != s['nav'][-1]:
                raise Failure(400, 'Unexpected navigation')
            rows = [n for n in self.nodes if n['visible']]
            if 'query' in a:
                rows = [match(rows, a['query'])]
            if 'contains' in a and not any(a['contains'] in n['label'] for n in rows):
                raise Failure(400, 'Expected text is missing')
            return
        if kind == 'memory':
            s['memory'][a['key']] = a['value']
        elif kind == 'open':
            self.go(a['url'].split('://')[-1].strip('/'))
        elif kind == 'back':
            if len(s['nav']) > 1:
                s['nav'].pop()
            s['focus'] = None
        elif kind in ('tap', 'long_press'):
            self.press(self.target(a))
        elif kind in ('type', 'clear', 'backspace'):
            node = self.target(a)
            if node['role'] != 'TextInput':
                raise Failure(400, 'Expected a text field')
            s['focus'] = node['key']
            name = node['name']
            text = s['fields'].get(name, '')
            s['fields'][name] = text + a['text'] if kind == 'type' else (text[:-1] if kind == 'backspace' else '')
        elif kind == 'scroll':
            target = match(self.nodes, a.get('query', {'role': 'ScrollView'}))
            key = target['key']
            s['scroll'][key] = max(0, s['scroll'].get(key, 0) + int(a.get('dy', 0)))
        else:
            raise Failure(400, 'Unsupported simulation action')
        s['revision'] += 1
        s['ticks'] += 1
        self.refresh()

    def run(self, body, on_step=None):
        actions = body.get('actions', [body])
        if not isinstance(actions, list) or not 1 <= len(actions) <= 1024 or not all(
                isinstance(a, dict) and isinstance(a.get('type'), str) for a in actions):
            return dict(ok=False, done=0, detail='Expected 1 to 1024 actions')
        done = 0
        try:
            for a in actions:
                self.step(a)
                if on_step:
                    on_step(a)
                done += 1
                self.state['actions'].append(a)
                if len(self.state['actions']) > 1024:
                    self.state['actions'].pop(0)
                    self.state['dropped_actions'] += 1
        except (Failure, ValueError, KeyError, TypeError) as e:
            return dict(ok=False, done=done, detail=str(e) if isinstance(e, Failure) else 'Invalid action')
        return dict(ok=True, done=done, screen=self.screen)
