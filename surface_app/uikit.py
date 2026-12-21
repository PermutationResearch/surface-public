"""Interpret a development controller and dispatch supported UIKit messages."""
import re
from struct import unpack_from

from . import apple_frameworks, ios_services, foundation
from .arm_memory import HEAP, STACK
from .arm64 import execute
from .native import Program, Widget, signed


class Controller(Program):
    platform = 'iOS'
    engine = 'ARM64 · UIKit'

    def __init__(self, data, controller=None):
        super().__init__()
        self.memory = {}
        self.symbols = {}
        self.classes = {}
        self.instances = {}
        self.views = {}
        self.info_dictionary = {}
        self.resources = {}
        self.defaults = {}
        self.tabs = None
        self.tab_items = []
        self.tab_index = 0
        self.bss = []
        self.next_addr = HEAP + 0x10000000
        self.methods = {}
        self.data = data
        if data[:8] != bytes.fromhex('cffaedfe0c000001'):
            raise ValueError('Expected a thin arm64 iOS executable')
        self.segments = []
        self.calls = {}
        table = indirect = None
        stubs = []
        pos = 32
        for _ in range(self.uint(16)):
            cmd, size = unpack_from('<II', data, pos)
            if size < 8 or pos+size > len(data):
                raise ValueError('Invalid Mach-O command')
            if cmd == 0x19:
                base, memsize, offset, length = unpack_from('<4Q', data, pos+24)
                self.segments.append((base, offset, length))
                if memsize>length and length:
                    self.bss.append((base+length,base+memsize))
                if 72+80*self.uint(pos+64) > size:
                    raise ValueError('Invalid Mach-O section count')
                for i in range(self.uint(pos+64)):
                    sec = pos+72+80*i
                    if data[sec:sec+8] == b'__stubs\0':
                        addr, n = unpack_from('<QQ', data, sec+32)
                        first, stride = unpack_from('<II', data, sec+68)
                        if stride and n//stride <= 4096:
                            stubs.extend((addr+i*stride,first+i) for i in range(n//stride))
            elif cmd == 0x80000034:
                self.chained(*unpack_from('<II',data,pos+8))
            elif cmd == 0x80000022:
                self.bind(*unpack_from('<II',data,pos+16))
            elif cmd == 2:
                table, count, strings = unpack_from('<III', data, pos+8)
            elif cmd == 11:
                indirect = self.uint(pos+56)
            elif cmd == 0x2c and self.uint(pos+16):
                raise ValueError('Use an unencrypted development build')
            pos += size
        if not table or not indirect or count > 65536:
            raise ValueError('Development symbols required')
        names = []
        starts = []
        for i in range(count):
            index, addr = unpack_from('<I4xQ', data, table+16*i)
            start = strings+index
            name = data[start:data.index(0,start,start+4096)].decode()
            names.append(name)
            if addr:
                self.symbols[name] = addr
            if name.startswith('_OBJC_CLASS_$_') and addr:
                self.classes[addr] = name.split('$_')[1]
            if name.startswith('-[') and name.endswith(']'):
                owner, selector = name[2:-1].split(' ',1)
                self.methods[owner,selector] = addr
                if selector == 'viewDidLoad':
                    starts.append(owner)
            if addr and name.startswith(('_objc_msgSend$','_vterm_')):
                self.calls[addr] = name
        self.requested_controller = controller
        self.launch = 'viewDidLoad'
        if not starts or (not controller and len(starts)>1 and any(
                method=='application:didFinishLaunchingWithOptions:' for owner,method in self.methods)):
            self.launch = 'application:didFinishLaunchingWithOptions:'
            starts = [owner for owner,method in self.methods if method==self.launch]
        if controller:
            if controller not in starts:
                raise ValueError('No matching Objective-C controller')
            starts = [controller]
        if not controller and not starts and '_main' in self.symbols and b'SwiftUI' in data:
            self.launch = '_main'
            starts = ['SwiftUI']
        self.candidates = starts
        self.entry_name = starts[0] if len(starts)==1 else ''
        self.name = self.entry_name.removesuffix('Controller') or self.entry_name
        for addr, index in stubs:
            self.calls[addr] = names[self.uint(indirect+4*index)]

        # Imported functions may be used as guest pointers as well as called.
        stubs_by_name = {name:addr for addr,name in self.calls.items()}
        for location,symbol in self.memory.items():
            if isinstance(symbol,str) and symbol in stubs_by_name:
                self.memory[location] = stubs_by_name[symbol]

    def uint(self, offset):
        return unpack_from('<I', self.data, offset)[0]

    def offset(self, addr):
        for base, offset, length in self.segments:
            if base <= addr < base+length:
                return offset+addr-base
        raise ValueError('Address outside the image')

    def string(self, addr):
        pointer = self.load(addr+16)
        size = unpack_from('<Q', self.data, self.offset(addr)+24)[0]
        if size > 4096:
            raise ValueError('Text exceeds native limits')
        off = self.offset(pointer)
        if self.uint(self.offset(addr)+8)&16:
            return self.data[off:off+size*2].decode('utf-16-le')
        return self.data[off:off+size].decode('utf8')

    def chained(self, offset, length):
        """Resolve dyld's 64-bit pointer chains into the guest memory map."""
        end = offset+length
        version, starts, imports, symbols, count, fmt, compressed = unpack_from('<7I', self.data, offset)
        if version or compressed or fmt != 1 or end > len(self.data):
            raise ValueError('Unsupported chained imports')
        base = next((addr for addr, pos, size in self.segments if not pos and size), None)
        if base is None:
            raise ValueError('Missing Mach-O image base')
        starts += offset
        if self.uint(starts) > len(self.segments):
            raise ValueError('Invalid chained segment count')
        for i in range(self.uint(starts)):
            rel = self.uint(starts+4+4*i)
            if not rel:
                continue
            pos = starts+rel
            page_size, kind, location, _, pages = unpack_from('<HHQIH', self.data, pos+4)
            if kind not in (2,6) or pos+22+2*pages > end:
                raise ValueError('Unsupported pointer chain')
            for page in range(pages):
                delta = unpack_from('<H', self.data, pos+22+2*page)[0]
                if delta == 0xffff:
                    continue
                while True:
                    self.step()
                    if delta+8 > page_size:
                        raise ValueError('Invalid or multi-start fixup page')
                    addr = base+location+page*page_size+delta
                    raw = unpack_from('<Q', self.data, self.offset(addr))[0]
                    if raw>>63:
                        ordinal = raw & 0xffffff
                        if ordinal >= count:
                            raise ValueError('Invalid import ordinal')
                        name = offset+symbols+(self.uint(offset+imports+4*ordinal)>>9)
                        symbol = self.data[name:self.data.index(0,name,end)].decode()
                        self.memory[addr] = symbol.removeprefix('_OBJC_CLASS_$_')
                    else:
                        target = raw & ((1<<36)-1)
                        self.memory[addr] = target + (base if kind==6 else 0)
                    step = (raw>>51)&4095
                    if not step:
                        break
                    delta += step*4

    def bind(self, offset, size):
        """Read traditional dyld bindings for external Objective-C class references."""
        end = offset+size
        address = 0
        symbol = ''
        def integer():
            nonlocal offset
            result = 0
            for shift in range(0,64,7):
                byte = self.data[offset]
                offset += 1
                result |= (byte&127)<<shift
                if byte<128:
                    return result
            raise ValueError('Invalid binding operand')
        while offset<end:
            code = self.data[offset]
            offset += 1
            kind, value = code>>4,code&15
            if kind==0:
                break
            if kind==4:
                last = self.data.index(0,offset,end)
                symbol = self.data[offset:last].decode()
                offset = last+1
            elif kind in (2,6):
                integer()
            elif kind==7:
                address = self.segments[value][0]+integer()
            elif kind==8:
                address += integer()
            elif kind in (9,10,11,12):
                count = integer() if kind==12 else 1
                skip = integer() if kind in (10,12) else value*8 if kind==11 else 0
                for _ in range(count):
                    self.step()
                    self.memory[address & ((1<<64)-1)] = symbol.removeprefix('_OBJC_CLASS_$_')
                    address += 8+skip
            elif kind not in (1,3,5):
                raise ValueError('Unsupported Mach-O binding format')

    def load(self, addr):
        if addr in self.memory:
            return self.memory[addr]
        return unpack_from('<Q',self.data,self.offset(addr))[0]

    def selector(self, addr):
        pos = self.offset(addr)
        return self.data[pos:self.data.index(0,pos,pos+512)].decode()

    def start(self, dimensions=(390,844)):
        self.dimensions = dimensions
        self.budget = 150000
        if self.launch=='_main':
            from .arm_swift import start
            return start(self,dimensions)
        from .ios_storyboard import initial_view
        board = None if self.requested_controller else initial_view(self)
        if not self.entry_name:
            if self.candidates:
                raise ValueError('Choose a controller: '+', '.join(self.candidates[:20]))
            raise ValueError('No named Objective-C entry point')
        self.controller = HEAP
        self.instances[HEAP] = self.entry_name
        self.views[HEAP] = self.root
        apple_frameworks.initialize(self)
        if board:
            board.install(self)
        if self.launch=='viewDidLoad':
            self.appear(True)
        else:
            self.invoke(self.launch,[Widget('UIApplication'),0],0)
            if self.tabs:
                self.controllers = self.tabs.fields['controllers']
                self.tab_items = [self.widget(obj).fields['tab'].text for obj in self.controllers]
                self.loaded = {}
                self.select(self.tabs.fields.get('index',0),initial=True)
            elif self.timer:
                self.invoke(self.timer,[],0)
        return self

    def appear(self, first):
        from .ios_tables import populate
        owner = self.instances[self.controller]
        if first and (owner,'viewDidLoad') in self.methods:
            self.invoke('viewDidLoad',[],0)
        for selector, args in [('viewWillAppear:',[0]),('viewDidLayoutSubviews',[]),('viewDidAppear:',[0])]:
            if (owner,selector) in self.methods:
                self.invoke(selector,args,0)
        if self.timer:
            self.invoke(self.timer,[],0)
        ios_services.drain(self)
        populate(self)

    def select(self, index, initial=False):
        if type(index)!=int or not 0<=index<len(self.controllers):
            raise ValueError('Unknown tab')
        obj = self.controllers[index]
        target = obj.fields['root'] if isinstance(obj,Widget) else obj
        previous = self.controller,self.root,self.timer,getattr(self,'motion',False)
        self.controller,self.root = target,self.views[target]
        self.timer,self.motion = self.loaded.get(index,(None,False))
        self.budget = 150000
        try:
            self.appear(index not in self.loaded)
            if not initial:
                delegate = self.tabs.fields.get('delegate')
                selector = 'tabBarController:didSelectViewController:'
                if (self.instances.get(delegate),selector) in self.methods:
                    self.tabs.fields['index'] = index
                    self.call(delegate,selector,[self.tabs,obj])
        except Exception:
            self.controller,self.root,self.timer,self.motion = previous
            self.tabs.fields['index'] = self.tab_index
            raise
        self.loaded[index] = self.timer,self.motion
        self.tab_index = index

    def invoke(self,selector,params,depth,vectors=None):
        return self.call(self.controller,selector,params,depth,vectors)

    def call(self, target, selector, params, depth=0, vectors=None):
        address = self.methods[self.instances[target],selector]
        return execute(self,address,[target,selector,*params],depth,vectors)

    def layout(self):
        if self.tab_items or 'rows' in self.root.fields or hasattr(self,'terminal'):
            from .ios_tables import report_layout
            return report_layout(self)
        return super().layout()

    def click(self,view):
        from .ios_tables import populate
        if isinstance(view.handler,tuple) and view.handler[0]=='page':
            return populate(self,view.handler[1])
        if isinstance(view.handler,Widget) and view.handler.kind=='UIAction':
            action = view.handler
            action.fields['sender'] = view
            block = action.fields['block']
            execute(self,self.load(block+16),[block,action],0)
        else:
            self.invoke(view.handler,[view] if ':' in view.handler else [],0)
        if self.timer:
            self.invoke(self.timer,[],0)

        ios_services.drain(self)
        populate(self,self.root.fields.get('page',0))

    def tilt(self, degrees):
        import math
        tick = self.root.fields.get('sensor_tick')
        if not (self.timer or tick) or not -180<=degrees<=180:
            raise ValueError('Expected a simulated roll between -180 and 180 degrees')
        self.roll = math.radians(degrees)
        if tick:
            from .ios_tables import populate
            self.invoke(tick,[],0)
            return populate(self,self.root.fields.get('page',0))
        for _ in range(3):
            self.invoke(self.timer,[],0)

    def text(self, value):
        if isinstance(value, Widget):
            return value.text
        if isinstance(value,bytes):
            return value.decode(errors="replace")
        if isinstance(value,str):
            return value
        return self.string(value) if value else ''

    def allocate(self, cls):
        if cls not in self.classes:
            return Widget(cls)
        addr = self.next_addr
        self.next_addr += 0x10000
        name = self.classes[cls]
        self.instances[addr] = name
        self.views[addr] = Widget('View')
        return addr

    def widget(self, obj):
        return self.views.get(obj,obj) if isinstance(obj,int) else obj

    graphics = None

    @property
    def gpu(self):
        # Other tabs have their own display-link and Core Image semantics.
        if self.graphics and (not self.tabs or self.instances.get(self.controller)=='GPUController'):
            return self.graphics
        return None

    def dispatch(self, call, regs, params, depth, vectors):
        obj = regs[0]
        if isinstance(call,str) and call.startswith(('_objc_retain_x','_objc_release_x')):
            return obj
        if call=='_dispatch_once':
            if not self.memory.get(obj):
                self.memory[obj] = (1<<64)-1
                block = regs[1]
                execute(self,self.load(block+16),[block],depth+1)
            return 0
        if call=='_objc_msgSendSuper2':
            return self.load(obj)
        if call in ('_objc_opt_new','_objc_alloc','_objc_alloc_init'):
            value = self.allocate(obj)
            if call!='_objc_alloc' and isinstance(value,int) and (self.instances[value],'init') in self.methods:
                return self.call(value,'init',[],depth+1)
            return value
        if call=='_objc_opt_class':
            return obj
        if call=='_objc_msgSend':
            selector = self.selector(regs[1])
        elif call.startswith('_objc_msgSend$'):
            selector = call.split('$',1)[1]
        else:
            if self.gpu:
                value = self.gpu.extern(self,call,regs,vectors,params)
                if value is not NotImplemented:
                    return value
            value = foundation.external(self,call,regs,vectors,params)
            if value is NotImplemented:
                value = ios_services.extern(self,call,regs,vectors)
            if value is not NotImplemented:
                return value
            return apple_frameworks.runtime(self,call,regs,vectors)
        if obj==0:
            vectors[:4] = [(0,0)]*4
            return 0
        owner = self.instances.get(obj) if isinstance(obj,int) else None
        if (owner,selector) in self.methods:
            stack = STACK + 0x100000 - (depth+1)*0x4000
            for i,argument in enumerate(params):
                if argument is not None:
                    self.memory[stack+i*8] = argument
            return execute(self,self.methods[owner,selector],regs[:2+selector.count(':')],depth+1,vectors)
        if self.gpu:
            self.callback_depth = depth
            value = self.gpu.send(self,selector,regs,vectors,params)
            if value is not NotImplemented:
                return value
        if selector=='view':
            return self.views.get(obj,self.root)
        if selector in ('init','initWithStyle:'):
            return obj
        if selector=='setTitle:':
            self.widget(obj).text = self.text(regs[2])
            return 0
        if obj=='UIAction' and selector in ('actionWithTitle:image:identifier:handler:','actionWithHandler:'):
            title,block = (self.text(regs[2]),regs[5]) if selector.startswith('actionWithTitle') else ('',regs[2])
            return Widget('UIAction',title,fields={'block':ios_services.copy_block(self,block)})
        if isinstance(obj,Widget) and obj.kind=='UIAction':
            if selector=='title':
                return obj.text
            if selector=='sender':
                return obj.fields.get('sender',0)
        if selector=='buttonWithType:primaryAction:':
            action = regs[3]
            return Widget('UIButton',action.text if action else '',handler=action)
        if selector=='addAction:forControlEvents:' and regs[3] & (64|8192):
            obj.handler = regs[2]
            return 0
        if selector=='buttonWithType:':
            return Widget('UIButton')
        if selector in ('addSubview:','addArrangedSubview:'):
            self.widget(obj).children.append(self.widget(regs[2]))
        elif selector in ('setText:','setTitle:forState:'):
            obj.text = self.text(regs[2])
        elif selector=='setPlaceholder:':
            obj.hint = self.text(regs[2])
        elif selector=='setAccessibilityIdentifier:':
            obj.identifier = self.text(regs[2])
        elif selector=='setKeyboardType:':
            obj.numeric = regs[2] == 4
        elif selector=='setTag:':
            obj.tag = regs[2]
        elif selector=='tag':
            return obj.tag
        elif selector=='text':
            return obj.text
        elif selector=='intValue':
            match = re.match(r'\s*([+-]?\d+)',self.text(obj))
            return signed(int(match[1])) if match else 0
        elif selector=='addTarget:action:forControlEvents:':
            if regs[2]!=self.controller or not regs[4]&64:
                raise ValueError('Only controller touch-up actions are supported')
            obj.handler = self.selector(regs[3])
        elif selector=='stringWithFormat:':
            return ios_services.format_string(self,self.text(regs[2]),params)
        elif selector not in ('setBorderStyle:','setSpacing:','setAxis:','setDistribution:'):
            self.callback_depth = depth
            value = foundation.message(self,selector,regs,vectors,params)
            if value is NotImplemented:
                value = ios_services.send(self,selector,regs,vectors,params)
            if value is not NotImplemented:
                return value
            return apple_frameworks.message(self,selector,[self.widget(obj),*regs[1:]],vectors)
        return 0
