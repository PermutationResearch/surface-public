"""Run an app's packaged JS and web assets using Surface session semantics."""
from collections import deque
from pathlib import Path
import re
import threading
import time

from .devices import center, match, notes_route
from .httpd import Failure, MIB
from .renderer import Renderer
from .simulator import PROFILES

TREE = Path(__file__).with_name('layers.js').read_text()


class WebSession:
    file = None

    def __init__(self, key, package, profile='phone'):
        self.id = key
        self.lock = threading.RLock()
        self.touched = time.monotonic()
        self.info = package.info
        self.width, self.height, hz = PROFILES[profile]
        self.device = dict(name=profile, width=self.width, height=self.height, hz=hz)
        self.notes = []
        self.history = deque(['Launch'], maxlen=256)
        self.frames = {}
        self.revision = 0
        self.failed = False
        self.render = Renderer(package)
        try:
            self.render.open(self.width, self.height)
            self.wait_for_content()
            self.capture('Launch')
        except BaseException:
            self.close()
            raise

    def close(self):
        self.render.close()

    def wait_for_content(self):
        ready = "location.hostname==='surface-app.invalid' && document.readyState==='complete' && document.body.children.length"
        end = time.monotonic()+8
        while time.monotonic()<end:
            if self.render.evaluate(ready):
                time.sleep(.35)
                return
            time.sleep(.08)
        raise Failure(422, 'The package did not load its local start page')

    def scene(self):
        result = self.render.evaluate(TREE)
        if not isinstance(result, dict) or not isinstance(result.get('nodes'), list):
            raise Failure(422, 'App has no accessible document')
        issues = list(result.get('unsupported') or [])
        for line in list(self.render.log):
            missing = re.search(r'"([\w.]+)" plugin is not implemented', line)
            if missing and missing[1] not in issues:
                issues.append(missing[1])
        return dict(width=self.width,height=self.height,title=result.get('title') or self.info['name'],
                    nodes=result['nodes'],unsupported=issues[:16])

    def capture(self, action):
        scene = self.scene()
        png = self.render.screenshot()
        if self.frames and next(reversed(self.frames.values()))[1] == png:
            return
        if self.frames:
            self.revision += 1
        self.frames[str(self.revision)] = (dict(scene,action=action),png)
        while len(self.frames)>32 or (len(self.frames)>1 and sum(len(p) for _,p in self.frames.values())>16*MIB):
            del self.frames[next(iter(self.frames))]

    def summary(self):
        scene, _ = next(reversed(self.frames.values()))
        platform = 'iOS' if self.info['platform']=='ios' else 'Android'
        screen = dict(title=scene['title'], device=self.device, revision=self.revision)
        return dict(id=self.id, name=self.info['name'], app=self.info['id'] or self.info['name'],
                    label=self.info['name']+' · '+platform, screen=screen, package=self.info,
                    revision=self.revision, frame_ids=list(self.frames), failed=self.failed,
                    chat=None, agent='', last=self.history[-1], messages=len(self.history),
                    open_notes=sum(not n['done'] for n in self.notes))

    def touch(self, kind, x, y):
        points = [] if kind=='touchEnd' else [dict(x=x,y=y)]
        self.render.call('Input.dispatchTouchEvent', type=kind, touchPoints=points)

    def step(self, a):
        kind = a['type']
        if kind in ('assert','wait'):
            end = time.monotonic()+(min(5,max(0,float(a.get('ms',2500))/1000)) if kind=='wait' else 0)
            if 'query' in a and not isinstance(a['query'],dict):
                raise Failure(400, 'Expected an element query')
            while True:
                rows = self.scene()['nodes']
                if 'query' in a:
                    rows = [r for r in rows if all(r.get(k)==v for k,v in a['query'].items())]
                if rows and any(a.get('contains','') in n['label'] for n in rows):
                    return
                if time.monotonic()>=end:
                    raise Failure(400,'No matching app element')
                time.sleep(.08)
        if kind in ('tap','long_press','type') and ('query' in a or kind!='type'):
            x,y = center(match(self.scene()['nodes'],a['query'])) if 'query' in a else (a['x'],a['y'])
            self.touch('touchStart',x,y)
            if kind=='long_press':
                time.sleep(.65)
            self.touch('touchEnd',x,y)
        if kind=='type':
            self.render.call('Input.insertText',text=a['text'])
        elif kind in ('backspace','enter'):
            key, code = ('Enter',13) if kind=='enter' else ('Backspace',8)
            for event in ('keyDown','keyUp'):
                # Enter sends a form only when it comes with its text.
                text = '\r' if (kind,event)==('enter','keyDown') else ''
                self.render.call('Input.dispatchKeyEvent',type=event,key=key,code=key,windowsVirtualKeyCode=code,text=text)
        elif kind=='back':
            self.render.evaluate('window.surfaceBack()')
        elif kind=='reload':
            self.render.call('Page.reload')
            time.sleep(.15)
            self.wait_for_content()
        elif kind in ('swipe','scroll'):
            x,y = a.get('from',[self.width//2,self.height*.72])
            u,v = a['to'] if kind=='swipe' else (x,y-a['dy'])
            self.touch('touchStart',x,y)
            for i in range(1,11):
                self.touch('touchMove',x+(u-x)*i/10,y+(v-y)*i/10)
                time.sleep(.015)
            self.touch('touchEnd',u,v)
        elif kind not in ('tap','long_press'):
            raise Failure(400,'Unsupported app action')
        time.sleep(.18)
        self.capture(kind)

    def perform(self, data):
        actions = data.get('actions',[data])
        if not isinstance(actions,list) or not 1<=len(actions)<=128:
            raise Failure(400,'Expected 1 to 128 actions')
        self.failed = False
        for i, a in enumerate(actions):
            try:
                if not isinstance(a,dict) or not isinstance(a.get('type'),str):
                    raise Failure(400,'Expected an action type')
                if a.get('revision',self.revision)!=self.revision:
                    raise Failure(409,'Stale screen revision')
                self.step(a)
                self.history.append(a['type'])
            except Failure as exc:
                self.failed = True
                self.history.append('Failed · '+str(exc))
                return dict(ok=False,done=i,detail=str(exc))
        return dict(ok=True,done=len(actions),screen=self.summary()['screen'])

    def route(self,method,path,data):
        self.touched = time.monotonic()
        key = path[0] if path else ''
        if key=='notes':
            return notes_route(self.notes,method,path[1:],data)
        if method=='POST' and key=='actions':
            return self.perform(data)
        if method=='GET':
            if not path:
                return self.summary()
            if key=='screen':
                return self.summary()['screen']
            if key=='log':
                return dict(lines=list(self.history))
            if key=='screenshot.png':
                return 'image/png',self.render.screenshot()
            if key in ('tree','stamps','observe'):
                scene = self.scene()
                if key=='observe':
                    return dict(screen=self.summary()['screen'],tree=scene['nodes'],revision=self.revision)
                return scene
            if key=='frames' and len(path)==2:
                name = path[1]
                item = self.frames.get(name.removesuffix('.png'))
                if item:
                    return ('image/png',item[1]) if name.endswith('.png') else item[0]
        raise Failure(404,'Unknown packaged app operation')
