"""Device transports. Guest commands never run through a host shell."""
import json
from pathlib import Path
import re
import shlex
import socket
import struct
import subprocess
import tempfile
import xml.etree.ElementTree as ET

from .httpd import Failure

PNG = b'\x89PNG\r\n\x1a\n'


def geometry(data):
    if data[:8] != PNG or data[12:16] != b'IHDR' or len(data) < 33:
        raise Failure(400, 'Expected a PNG frame')
    return struct.unpack('>II', data[16:24])


def frame(x, y, w, h):
    return dict(zip(('x', 'y', 'w', 'h'), map(round, (x, y, w, h))))


class IPhone:
    platform = 'ios'
    avd = ''
    model = 'iPhone VM'

    def __init__(self, path):
        self.socket = Path(path)
        self.name = self.socket.parent.name
        self.id = 'ios-vm-' + self.name

    def request(self, **msg):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(15)
            s.connect(str(self.socket))
            if msg['t'] != 'screenshot':
                msg['screen'] = False
            s.sendall(json.dumps(msg).encode() + b'\n')
            with s.makefile('rb') as f:
                response = json.loads(f.readline(16 << 20))
        if response.get('ok') is not True:
            raise Failure(400, 'iPhone rejected ' + msg.get('method', msg['t']))
        return response.get('result', {})

    def call(self, method, **params):
        return self.request(t='rpc', method=method, params=params)

    def identify(self):
        info = self.call('device.info')
        screen = info['screen']
        panel = self.request(t='screenshot', save=False)['screen']
        self.width, self.height = int(panel['width']), int(panel['height'])
        self.scale = self.width / max(1, screen['width'])
        if not 1 <= self.scale <= 4 or abs(self.scale * screen['height'] - self.height) > 1:
            raise Failure(400, 'Inconsistent iPhone display geometry')
        self.version = info['ios_version']

    def replaced(self):
        return False

    def measure(self):
        pass

    def foreground(self):
        return self.call('apps.foreground').get('bundle_id', '')

    def capture(self):
        with tempfile.TemporaryDirectory(prefix='surface-iphone-') as temp:
            path = Path(temp) / 'screen.png'
            result = self.request(t='screenshot', format='png', save=True, path=str(path))
            if result.get('lossless') is not True:
                raise Failure(400, 'Lossless frame unavailable')
            data = path.read_bytes()
        if geometry(data) != (self.width, self.height):
            self.identify()
            if geometry(data) != (self.width, self.height):
                raise Failure(400, 'Frame size differs from display')
        return data

    def tree(self):
        layers = []
        for item in self.call('ui.tree', visible_only=True)['elements']:
            rect = item.get('frame') or {}
            bounds = frame(*(rect.get(k, 0) * self.scale for k in ('x', 'y', 'width', 'height')))
            if min(bounds['w'], bounds['h']) <= 0 or item.get('visible') is False:
                continue
            role = str(item.get('role', '')).lower()
            private = bool('secure' in role or item.get('secure') or item.get('is_secure'))
            layers.append(dict(id=len(layers), frame=bounds, role=role, password=private,
                               text='' if private else str(item.get('value') or ''),
                               label='' if private else item.get('label', ''),
                               testID=item.get('identifier', ''), focused=bool(item.get('focused')),
                               clickable=bool(item.get('clickable') or role in ('button', 'cell', 'switch'))))
        return layers

    def act(self, kind, action):
        def point(p):
            return [coord / self.scale for coord in p]

        def key(name):
            self.request(t='key', name=name)

        if kind in ('tap', 'long_press'):
            x, y = point([action['x'], action['y']])
            extra = {'seconds': action.get('ms', 700) / 1000} if kind == 'long_press' else {}
            self.call('input.' + kind, x=x, y=y, **extra)
        elif kind == 'swipe':
            if action.get('hold') is True:
                raise Failure(400, 'Only an Android phone can hold before it swipes')
            self.call('input.swipe', **{'from': point(action['from']), 'to': point(action['to']),
                                        'seconds': action.get('ms', 350) / 1000})
        elif kind == 'type':
            if action.get('replace') is True:
                self.act('clear', action)
            if action.get('text'):
                self.call('input.type', text=action['text'], delay_ms=0)
            if action.get('submit'):
                key('return')
        elif kind in ('home', 'enter', 'backspace'):
            key(dict(home='home', enter='return', backspace='delete')[kind])
        elif kind == 'back':
            target = next((el for el in self.tree() if el['clickable'] and
                           (el['label'] or '').lower() == 'back'), None)
            if not target:
                raise Failure(400, 'No Back button on this screen')
            b = target['frame']
            x, y = point((b['x'] + b['w']/2, b['y'] + b['h']/2))
            self.call('input.tap', x=x, y=y)
        elif kind == 'clear':
            key('cmd+a')
            key('delete')
        elif kind == 'open' and 'app' in action:
            self.call('apps.launch', bundle_id=action['app'])
        elif kind in ('open_url', 'open'):
            self.call('apps.open_url', url=action['url'])
        else:
            raise Failure(400, 'Unsupported iPhone action')


def adb(executable, *args, timeout=12):
    try:
        out = subprocess.run([executable, *args], capture_output=True, timeout=timeout)
    except (OSError, subprocess.TimeoutExpired):
        raise Failure(503, f'could not run {executable}') from None
    if out.returncode:
        raise Failure(502, 'Android device did not respond')
    return out.stdout


class Android:
    platform = 'android'

    def __init__(self, executable, serial, model):
        self.executable = executable
        self.avd = ''
        self.id = serial
        self.target = ('-s',serial)
        self.model = self.name = model.replace('_', ' ')

    def cmd(self, *args):
        return adb(self.executable, *self.target, *args)

    def shell(self, *tokens):
        return self.cmd('shell', shlex.join(map(str, tokens))).decode(errors='replace')

    def identify(self):
        sizes = re.findall(r'(\d+)x(\d+)', self.shell('wm', 'size'))
        self.width, self.height = map(int, sizes[-1])
        self.measure()
        self.scale = int(re.findall(r'\d+', self.shell('wm', 'density'))[-1]) / 160
        self.version = self.shell('getprop', 'ro.build.version.release').strip()
        self.avd = self.ask_avd()

    def ask_avd(self):
        """An emulator's own name. Its serial is only its port, which another can take."""
        if not self.id.startswith('emulator-') or self.target[0] != '-s':
            return ''
        return self.shell('getprop', 'ro.boot.qemu.avd_name').strip()

    def replaced(self):
        try:
            now = self.avd and self.ask_avd()
        except Failure:
            return False  # It cannot tell now, and will not take a touch either.
        return bool(now) and now != self.avd

    def measure(self):
        """The size as the phone is held now. `wm size` stays the same when it turns."""
        size = re.search(r'\bcur=(\d+)x(\d+)', self.shell('dumpsys', 'window', 'displays'))
        if size:
            self.width, self.height = map(int, size.groups())

    def foreground(self):
        match = re.search(r'mCurrentFocus=.*?\s([\w.]+)/', self.shell('dumpsys', 'window', 'windows'))
        return match.group(1) if match else ''

    def capture(self):
        image = self.cmd('exec-out', 'screencap', '-p')
        self.width, self.height = geometry(image)
        return image

    def video(self):
        return subprocess.Popen([self.executable, *self.target, 'exec-out', 'screenrecord',
                                 '--output-format=h264', '-'], stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL)

    def nodes(self):
        data = self.cmd('exec-out', 'uiautomator', 'dump', '/dev/tty')
        try:
            tree = ET.fromstring(data[data.index(b'<hierarchy'):data.index(b'</hierarchy>') + 12])
        except (ET.ParseError, ValueError):
            raise Failure(502, 'No Android window tree') from None
        return tree.iter('node')

    def empty(self):
        """Delete what the focused field holds. Android gives a password as dots, so
        its length is known here, but nobody else is told. A field that keeps
        something of its own, such as the $ of an amount, is left with that."""
        def held():
            field = next((item for item in self.nodes() if item.get('focused') == 'true'), None)
            return 0 if field is None else len(field.get('text', ''))
        left = held()
        for _ in range(40):
            before = left
            # To the end first, as deleting goes backwards from the cursor. That is
            # the end of a line only, so what follows it is deleted as well.
            for first, key in (([123], 67), ([], 112)):
                if not left:
                    return
                self.shell('input', 'keyevent', *first, *[key] * min(left, 500))
                left = held()
            if left >= before:
                return
        raise Failure(409, 'There is too much text in this field to replace it')

    def tree(self):
        layers = []
        for item in self.nodes():
            x, y, r, b = map(int, re.findall(r'-?\d+', item.get('bounds', '')))
            private = item.get('password') == 'true'
            layers.append(dict(id=len(layers), frame=frame(x, y, r-x, b-y),
                               password=private, testID=item.get('resource-id', '').split('/')[-1],
                               role=item.get('class', ''), text='' if private else item.get('text', ''),
                               label='' if private else item.get('content-desc', ''),
                               clickable=item.get('clickable') == 'true', focused=item.get('focused') == 'true'))
        return layers

    def act(self, kind, a):
        keys = {'home': 3, 'back': 4, 'enter': 66, 'backspace': 67, 'recents': 187, 'power': 26}
        if kind in keys:
            self.shell('input', 'keyevent', keys[kind])
        elif kind == 'tap':
            self.shell('input', 'tap', round(a['x']), round(a['y']))
        elif kind in ('long_press', 'swipe'):
            if kind == 'long_press':
                coords = [a['x'], a['y']] * 2
            else:
                coords = a['from'] + a['to']
            # Android's own drag holds first, as an item of a list needs.
            how = 'draganddrop' if kind == 'swipe' and a.get('hold') is True else 'swipe'
            self.shell('input', how, *map(round, coords), int(a.get('ms', 700 if kind == 'long_press' else 350)))
        elif kind == 'type':
            text = a['text']
            if a.get('replace') is True:
                # Known before anything is deleted, as the old text cannot be put back.
                if not all(' ' <= c <= '~' for c in text):
                    raise Failure(400, 'Only plain English letters, digits and signs can be typed')
                self.empty()
            if text:
                self.shell('input', 'text', text.replace(' ', '%s'))
            if a.get('submit'):
                self.shell('input', 'keyevent', 66)
        elif kind == 'open' and 'app' in a:
            self.shell('monkey', '-p', a['app'], '1')
        elif kind in ('open', 'open_url'):
            self.shell('am', 'start', '-a', 'android.intent.action.VIEW', '-d', a['url'])
        elif kind == 'permission':
            self.shell('pm', 'grant' if a['allow'] else 'revoke', a['app'], a['permission'])
        elif kind == 'location':
            self.cmd('emu', 'geo', 'fix', str(float(a['lon'])), str(float(a['lat'])))
        elif kind == 'display':
            if 'dark' in a:
                self.shell('cmd', 'uimode', 'night', 'yes' if a['dark'] else 'no')
            if 'font_scale' in a:
                self.shell('settings', 'put', 'system', 'font_scale', float(a['font_scale']))
            if 'rotation' in a:
                self.shell('wm', 'user-rotation', 'lock', int(a['rotation']))
        elif kind == 'erase_app' and a.get('sure') is True:
            self.shell('pm', 'clear', a['app'])
        else:
            raise Failure(400, 'Unsupported Android action')
