"""Retained native controls and simulator adapter. Guest instructions are interpreted."""
from dataclasses import dataclass, field
from math import degrees
from struct import error as StructError
from zlib import error as ZlibError

from .httpd import Failure
from .simulator import Simulator


def signed(n, bits=32):
    sign = 1 << (bits-1)
    return ((n+sign) & (2*sign-1))-sign


def divide(a, b):
    if not b:
        raise ValueError('Division by zero')
    return (-1 if (a < 0) != (b < 0) else 1)*(abs(a)//abs(b))


class BoxedZero(int):
    """A boxed number or Boolean whose value is 0 or false. Boxed values are host numbers in the guest, and a
    plain 0 is also null; this one equals 0 everywhere but is a reference, so null tests see it as present."""
    __slots__ = ()


BOXED_ZERO = BoxedZero(0)


def box(value):
    """Integer.valueOf and friends: the boxed value, with zero kept apart from null."""
    return BOXED_ZERO if type(value) is int and value==0 else value


def unbox(value):
    return int(value) if isinstance(value,BoxedZero) else value


@dataclass(eq=False)
class Widget:
    kind: str
    text: str = ''
    hint: str = ''
    tag: int = 0
    numeric: bool = False
    background: str = ''
    visible: bool = True
    touch: object = None
    handler: object = None
    children: list = field(default_factory=list)
    fields: dict = field(default_factory=dict)
    identifier: str = ''


class Program:
    def __init__(self):
        self.root = Widget('View')
        self.controls = {}
        self.budget = 50000

    def step(self):
        self.budget -= 1
        if self.budget < 0:
            raise ValueError('Native instruction budget exceeded')

    def spec(self):
        return dict(name=self.name,entry='main',screens=dict(main=dict(body=self.layout())))

    def layout(self):
        self.controls = {}
        seen = set()
        content = []

        def place(view):
            if not view.visible:
                return
            if view in seen or len(seen) >= 2048:
                raise ValueError('Invalid or oversized native view tree')
            seen.add(view)
            if view.kind=='ListView':
                lines = [line for child in view.fields.get('items',view).children[-48:]
                         for line in child.text.rstrip().splitlines() if line.strip()]
                for line in lines[-160:]:
                    content.append(dict(type='Text',text=line,style=dict(
                        fontSize=16,height=29,color='#18232d')))
                return
            if view.kind not in ('View', 'FrameLayout', 'LinearLayout', 'UIStackView'):
                role = {'EditText':'TextInput', 'UITextField':'TextInput',
                        'Button':'Button','UIButton':'Button'}.get(view.kind,'Text')
                key = 'control-'+str(len(self.controls))
                self.controls[key] = view
                item = dict(type=role, text=view.text, name=key, placeholder=view.hint,
                            testID=view.identifier or key)
                if role == 'TextInput':
                    item['style'] = dict(height=49, fontSize=18)
                if role == 'Button':
                    item['style'] = dict(height=48,backgroundColor='#186354',borderRadius=10)
                if role == 'Text':
                    caption = any(v.kind in ('EditText','UITextField') and v.hint == view.text
                                  for v in siblings)
                    item['style'] = (dict(fontSize=15,height=28,color='#475459') if caption else
                                     dict(fontSize=19,height=66,color='#153932',backgroundColor='#e6f3ee',borderRadius=10))
                content.append(item)
            for child in view.children:
                place(child)

        siblings = [child for group in self.root.children for child in group.children] + self.root.children
        place(self.root)
        base = next((v for v in [self.root,*self.root.children]
                     if v.kind in ('FrameLayout','LinearLayout','View') and (v.background or v.handler)), None)
        if base:
            self.controls['surface'] = base
            return dict(type='View', name='surface', testID='surface',
                        style=dict(backgroundColor=base.background or '#ffffff',padding=20,gap=12),
                        onPress={'native':True} if base.handler else {},children=content)
        if not content:
            raise ValueError('No supported controls attached')
        return dict(type='ScrollView',style=dict(padding=20,gap=12),children=content)


class NativeSimulator(Simulator):
    def __init__(self, program, profile):
        self.program = program
        self.native = dict(platform=program.platform, engine=program.engine, entry=program.entry_name, swipe=bool(getattr(program,'touch',None)),
                           intent=bool(getattr(program,'accepts_intent',False)),
                           motion=bool(getattr(program,'timer',None) and getattr(program,'motion',False)))
        super().__init__(dict(app=program.entry_name,device=profile,spec=program.spec()))

    def refresh(self):
        program = self.program
        finished = (program.platform=='Android' and self.state['revision']>0 and program.activity.fields.get('finishing')
                    and not program.stack and not program.dialog)
        if finished:
            self.native['finished'] = True
            program.controls = {}
            self.spec['screens']['main']['body'] = dict(type='View',style=dict(padding=20,gap=12),children=[
                dict(type='Text',text='Activity finished'),
                dict(type='Button',name='reopen',text='Reopen app')])
        else:
            self.native.pop('finished',None)
            self.spec['screens']['main']['body'] = program.layout()
        if getattr(self.program,'graphics',None):
            gpu = self.program.graphics
            self.native['gpu'] = dict(gpu.stats,live=gpu.live,active=gpu.active)
        self.native.update(motion=bool(getattr(self.program,'timer',None) and getattr(self.program,'motion',False)),
                           swipe=bool(getattr(self.program,'touch',None)),back=hasattr(self.program,'back'),
                           advance=hasattr(self.program,'advance'))
        if self.program.root.fields.get('sensor_tick'):
            self.native.update(motion=True,roll=round(degrees(self.program.roll)))
        self.native['terminal'] = hasattr(self.program,'terminal')
        self.native['table'] = 'rows' in self.program.root.fields
        self.native.pop('media',None)
        player = self.program.root.fields.get('player')
        if player:
            self.native['media'] = {'epoch':player.fields['epoch']}
        if getattr(self.program,'tab_items',None):
            self.native.update(tabs=self.program.tab_items,selected=self.program.tab_index,
                               active=self.program.instances[self.program.controller])
        self.state['fields'] = {key:w.text for key,w in self.program.controls.items()
                                if w.kind in ('EditText','UITextField')}
        super().refresh()
        if self.native.get('tabs'):
            title = self.native['tabs'][self.native['selected']]
            self.screen['title'] = self.nodes[0]['label'] = title
        for node in self.nodes:
            widget = self.program.controls.get(node['name'])
            if widget and widget.fields.get('focus') and self.state['focus'] is None:
                self.state['focus'] = node['key']
                node['focused'] = True
        if self.native['motion'] and not self.program.root.fields.get('sensor_tick'):
            from .layers import scene
            self.nodes = scene(self)
            self.native['roll'] = round(degrees(self.program.roll))
            return
        if 'surface' in self.program.controls:
            from .simulator import Layout
            full = Layout(self.state,'main')
            full.layout(self.spec['screens']['main']['body'],{},(0,0,self.width,self.height),(0,self.height))
            self.nodes = full.nodes

    def edit(self, action):
        node = self.target(action)
        if node['role']!='TextInput':
            raise Failure(400,'Expected a text field')
        widget = self.program.controls[node['name']]
        kind = action['type']
        if kind=='enter':
            if 'editor' not in widget.fields:
                raise Failure(400,'No editor listener')
            self.program.enter(widget)
        else:
            text = widget.text + action['text'] if kind=='type' else (widget.text[:-1] if kind=='backspace' else '')
            if widget.numeric and text and not (text.isascii() and text.isdecimal()):
                raise Failure(400, 'Enter digits only')
            if len(text)>4096:
                raise Failure(400,'Text field too long')
            widget.text = text
        self.state['focus'] = node['key']

    def step(self, action):
        kind = action['type']
        if action.get('revision',self.state['revision']) != self.state['revision']:
            raise Failure(409,'Stale screen revision')
        self.program.budget = 250000
        self.program.heap = 0
        try:
            if kind=='intent' and self.native['intent']:
                extras = action.get('extras',{})
                if not isinstance(extras,dict) or not all(isinstance(v,str) for v in extras.values()):
                    raise Failure(400,'Expected string extras')
                new = type(self.program)(self.program.data,self.program.read).start(extras)
                new.layout()
                self.program.close()
                self.program = new
            elif kind in ('type','clear','backspace','enter'):
                if self.native['terminal']:
                    from .ios_terminal import input_line
                    input_line(self.program,kind,action.get('text',''))
                else:
                    self.edit(action)
            elif kind=='swipe' and self.native['swipe']:
                self.program.swipe(action['from'],action['to'],action.get('ms',250))
            elif kind=='tilt' and self.native['motion']:
                self.program.tilt(float(action['roll']))
            elif kind=='playback' and self.native.get('media'):
                state = self.program.root.fields['player'].fields
                w,h,ms = (int(action[k]) for k in ('width','height','ms'))
                if not 0<w<=16384 or not 0<h<=16384 or not 0<=ms<=86400000:
                    raise Failure(400,'Invalid playback sample')
                state.update(size=(w,h),position=ms,playing=bool(action.get('playing')))
                if self.program.timer:
                    self.program.invoke(self.program.timer,[],0)
            elif kind=='tab' and self.native.get('tabs'):
                self.program.select(action['index'])
                self.state['scroll'].clear()
                self.state['focus'] = None
            elif kind=='advance' and self.native['advance']:
                ms = int(action.get('ms',1000))
                if not 1 <= ms <= 60000:
                    raise Failure(400,'Advance time by 1 to 60000 ms')
                self.program.advance(ms)
            elif kind=='back' and self.native['back']:
                self.program.back()
                self.state['focus'] = None
                self.state['scroll'].clear()
            elif kind=='long_press' and hasattr(self.program,'long_press'):
                self.program.long_press(self.program.controls[self.target(action)['name']])
            elif kind=='open':
                raise Failure(400,'Deep links are unavailable in native sessions')
            else:
                return super().step(action)
            self.state['revision'] += 1
            self.state['ticks'] += 1
            self.refresh()
            if kind=='enter' and not self.native['terminal']:
                box = self.target({'query':{'focused':True}})['frame']
                delta = box['y']+box['h']+20-self.height
                key = self.nodes[1]['key']
                self.state['scroll'][key] = max(0,self.state['scroll'].get(key,0)+delta)
                super().refresh()
        except (ValueError, TypeError, AttributeError, StructError, KeyError, IndexError,
                ArithmeticError, StopIteration, ZlibError) as exc:
            raise Failure(422,'Native action failed: '+str(exc)) from exc

    def press(self,node):
        if self.native.get('finished') and node['name']=='reopen':
            old = self.program
            fresh = type(old)(old.data,old.read).start()
            self.spec = fresh.spec()
            old.close()
            self.program = fresh
            self.state['scroll'].clear()
            self.state['focus'] = None
            return
        view = self.program.controls.get(node['name'])
        if self.native['terminal'] and node['name']=='terminal-line':
            self.state['focus'] = node['key']
            return
        if not view or node['role']=='TextInput':
            return super().press(node)
        if not view.handler:
            raise Failure(400,'Button has no supported action')
        self.program.click(view)
        if self.native.get('tabs') or 'rows' in self.program.root.fields:
            self.state['scroll'].clear()
        self.state['focus'] = None
