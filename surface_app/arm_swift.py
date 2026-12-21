"""Experimental ARM64 support for symbol-bearing SwiftUI applications."""
from .arm64 import execute
from .arm_memory import read, write
from .native import Widget, signed


class Swift:
    def __init__(self,image):
        self.image = image
        self.types = {}
        self.states = {}
        self.interpolations = {}
        self.locations = set()
        self.copy_sizes = {}
        self.strings = {}
        self.cases = {}
        self.memory = image.memory
        for name,addr in image.symbols.items():
            if name.startswith('_$s7SwiftUI11AnyLocationC') and name.endswith('Md'):
                self.locations.add(addr)
            if name.startswith(('___swift_instantiateConcreteTypeFromMangledName','___isPlatformVersionAtLeast')):
                image.calls[addr] = name

    def alloc(self,size=4096):
        if not isinstance(size,int) or not 0<=size<=1<<20:
            raise ValueError('Invalid Swift value size')
        address = self.image.next_addr
        self.image.next_addr += (size+31)&~15
        return address

    def metadata(self,key):
        """Allocate preview-only type storage and a minimal value witness table.

        Generic layout modifiers and lifecycle objects are opaque in the preview.
        Only inline value payloads are copied. No system Swift runtime is loaded.
        """
        if key not in self.types:
            value = self.alloc(512)+16
            table = self.alloc(128)
            self.types[key] = value
            self.memory[value-8] = table
            # Optional AnyLocation is one reference. Copying a wider object
            # here clobbers the next captured State in optimized closures.
            size = 8 if key in self.locations else 256
            self.copy_sizes[value] = min(size,32)
            self.memory[table+64] = self.memory[table+72] = size
            for i in range(0,64,8):
                self.memory[table+i] = 'swift_destroy' if i==8 else 'swift_copy'
            self.memory[table+56] = self.memory[table+104] = 'swift_putTag'
            self.memory[table+96] = 'swift_getTag'
            for i in range(20,192,4):
                write(self.image,value+i,(i-16)*4,4)
        return self.types[key]

    def invoke(self,addr,depth,context=None,output=None):
        return execute(self.image,addr,[],depth,context=context,output=output)

    def context(self,body):
        # Initialize the first stored field of each preview from Swift reflection data.
        name = next(n for n,a in self.image.symbols.items() if a==body and 'SwiftUI' in n)
        key = name.split('7SwiftUI')[0]+'MF'
        where = self.image.symbols.get(key)
        context = self.alloc()
        if where and self.image.uint(self.image.offset(where)+12):
            ref = self.image.offset(where)+20
            offset = ref + int.from_bytes(self.image.data[ref:ref+4],'little',signed=True)
            kind = self.image.data[offset:offset+3]
            if kind==b'Say':
                self.memory[context] = self.alloc(32)
            if kind.startswith(b'SS'):
                self.memory[context], self.memory[context+8] = self.encode('')
        return context

    def main(self):
        self.invoke(self.image.symbols['_main'],0)

    def string(self,first,second):
        if second>>60 in (10,14):
            raw = first.to_bytes(8,'little')+second.to_bytes(8,'little')
            return raw[:second>>56&15].decode()
        if second in self.strings:
            return self.strings[second]
        if first>>60==13:
            start = self.image.offset((second&((1<<63)-1))+32)
            length = first&0xffffffffffff
            if length<=4096:
                return self.image.data[start:start+length].decode()
        raise ValueError('Unsupported Swift string storage')

    def encode(self,text):
        data = text.encode()
        if len(data)<=15:
            data = data.ljust(15,b'\0')+bytes([224+len(data)])
            return int.from_bytes(data[:8],'little'),int.from_bytes(data[8:],'little')
        key = self.alloc(32)
        self.strings[key] = text
        return 0xd000000000000000+len(data),key

    def at(self,addr):
        return self.string(read(self.image,addr),read(self.image,addr+8))

    def dispatch(self,call,r,params,depth,v):
        if call.startswith('_$s7SwiftUI'):
            return self.swiftui(call,r,depth)
        obj = r[0]
        if call.startswith('___swift_instantiateConcreteTypeFromMangledName'):
            return self.metadata(obj)
        if call=='_swift_getSingletonMetadata':
            return self.metadata(r[1])
        if call in ('_swift_getWitnessTable','_swift_getObjCClassMetadata','_swift_getOpaqueTypeConformance'):
            return self.metadata(obj)
        if call=='___chkstk_darwin':
            return obj
        if call=='_swift_getKeyPath':
            return self.alloc()
        if call=='_swift_allocObject':
            ptr = self.alloc(r[1])
            self.memory[ptr] = obj
            return ptr
        if call=='___isPlatformVersionAtLeast':
            return int(obj==2 and (r[1],r[2],r[3])<=(18,0,0))
        if call=='_swift_getEnumCaseMultiPayload':
            return self.cases.get(obj,0)
        if call=='_swift_storeEnumTagMultiPayload':
            self.cases[obj] = r[2]
            return 0
        if call=='swift_copy':
            for offset in range(0,self.copy_sizes.get(r[2],32),8):
                self.memory[obj+offset] = read(self.image,r[1]+offset)
            return obj
        if call=='swift_destroy':
            return 0
        if call=='swift_putTag':
            self.memory[obj] = r[1]
            return 0
        if call=='swift_getTag':
            return read(self.image,obj)
        if call.startswith('_$s') and call.endswith('Ma'):
            return self.metadata(call)
        if call in ('_swift_retain','_swift_release','_swift_bridgeObjectRetain','_swift_bridgeObjectRelease',
                    '_objc_opt_self','_objc_release','_objc_retain','_objc_retainAutoreleasedReturnValue'):
            return obj
        if call in ('_os_log_type_enabled','_swift_getAtKeyPath','_$sSo13os_log_type_ta0A0E5faultABvgZ'):
            return 0
        if call=='_memcpy' and 0<=r[2]<=4096:
            for i in range(0,r[2],8):
                self.memory[obj+i] = read(self.image,r[1]+i)
            return obj
        if call.startswith('_$sSo7NSTimerC10FoundationE7publish'):
            return self.metadata(call)
        if call.startswith('_$s7Combine20ConnectablePublisher'):
            return obj
        if call.startswith('_$ss9OptionSetP8rawValue'):
            write(self.image,r[8],read(self.image,obj,1),1)
            return obj
        return self.foundation(call,r)

    def foundation(self,call,r):
        obj = r[0]
        if call.startswith('_$sSS10FoundationE36_unconditionallyBridgeFromObjectiveC'):
            first,r[1] = self.encode(obj)
            return first
        if call.startswith('_$ss23CustomStringConvertible') and obj=='_$sSiN':
            first,r[1] = self.encode(str(signed(read(self.image,r[20]),64)))
            return first
        if call=='_$sSS6appendyySSF':
            text = self.at(r[20])+self.string(obj,r[1])
            self.memory[r[20]],self.memory[r[20]+8] = self.encode(text)
            return 0
        if call=='_objc_msgSend':
            sel = self.image.selector(r[1])
            if sel=='stringFromByteCount:countStyle:':
                return f'{r[2]} bytes'
            if sel in ('mainBundle','mainRunLoop'):
                return self.metadata(sel)
            raise ValueError('Unhandled selector '+sel)
        if call.startswith('_$s10Foundation17NSLocalizedString'):
            key = self.string(obj,r[1])
            text = getattr(self.image,'localizations',{}).get(key,key)
            if not isinstance(text,str) or len(text)>4096:
                raise ValueError('Invalid localized string')
            self.image.root.children.append(Widget('UILabel',text))
            obj,r[1] = self.encode(text)
            return obj
        raise ValueError('Unsupported Swift call '+str(call)[:120])

    def swiftui(self,call,r,depth):
        obj = r[0]
        if call=='_$s7SwiftUI3AppPAAE4mainyyFZ':
            symbols = self.image.symbols
            prefix = next((name.removesuffix('5$mainyyFZ') for name in symbols
                           if name.endswith('V5$mainyyFZ')),None)
            self.app = prefix
            body = symbols.get(prefix+'4bodyQrvg') if prefix else next(
                (addr for name,addr in symbols.items() if name.endswith('AppV4bodyQrvg')),None)
            if not body:
                raise ValueError('Missing SwiftUI App body')
            return self.invoke(body,depth+1,self.alloc(),self.alloc())
        if call.startswith('_$s7SwiftUI11WindowGroupV'):
            code = r[6] if 'lazyContent' in call else obj
            self.window = self.alloc()
            self.invoke(code,depth+1,0,self.window)
            return 0
        if call.startswith('_$s7SwiftUI5StateV12wrappedValueAC'):
            # A State value consists of an inline payload and an aligned
            # location pointer. Copies inside action closures share that location.
            width = {'_$sSiN':8,'_$sSbN':1,'_$sSSN':16}.get(r[1])
            if not width:
                if getattr(self,'body',None):
                    raise ValueError('Unsupported SwiftUI state type')
                # Opaque values are only available to the preview path.
                self.memory[r[8]] = read(self.image,obj,1)
                self.memory[r[8]+8] = 0
                return 0
            location = self.alloc(16)
            self.states[location] = width
            for offset in range(0,width,8):
                value = read(self.image,obj+offset,min(width,8))
                self.memory[r[8]+offset] = self.memory[location+offset] = value
            self.memory[r[8]+max(width,8)] = location
            return 0
        if call.startswith('_$s7SwiftUI5StateV12wrappedValuexv'):
            location = read(self.image,r[20]+8)
            if location not in self.states:
                location = read(self.image,r[20]+16)
            if location not in self.states:
                if call.endswith('s') or hasattr(self,'body'):
                    raise ValueError('Unsupported SwiftUI state location')
                write(self.image,r[8],read(self.image,r[20],1),1)
                return obj
            width = self.states[location]
            src,dst = (obj,location) if call.endswith('s') else (location,r[8])
            for offset in range(0,width,8):
                write(self.image,dst+offset,read(self.image,src+offset,min(width,8)),min(width,8))
            return obj
        if call.startswith('_$s7SwiftUI18LocalizedStringKeyV0D13InterpolationV15literalCapacity'):
            self.interpolations[r[8]] = ''
            return 0
        if call.startswith('_$s7SwiftUI18LocalizedStringKeyV0D13InterpolationV13appendLiteral'):
            self.interpolations[r[20]] += self.string(obj,r[1])
            return 0
        if call.startswith('_$s7SwiftUI18LocalizedStringKeyV0D13InterpolationV06appendF0_9specifier'):
            if r[3]!='_$sSiN' or self.string(r[1],r[2]) not in ('%lld','%ld','%d'):
                raise ValueError('Only decimal Int interpolation supported')
            self.interpolations[r[20]] += str(signed(read(self.image,obj),64))
            return 0
        if call.startswith('_$s7SwiftUI18LocalizedStringKeyV19stringInterpolation'):
            first,r[1] = self.encode(self.interpolations.pop(obj))
            r[2] = r[3] = 0
            return first
        if call.startswith('_$s7SwiftUI18LocalizedStringKeyV13stringLiteral'):
            r[2] = r[3] = 0
            return obj
        if call.startswith(('_$s7SwiftUI4TextV_9tableName6bundle7comment','_$s7SwiftUI4TextV8verbatim')):
            text = self.string(obj,r[1])
            if 'LocalizedStringKey' in call:
                text = getattr(self.image,'localizations',{}).get(text,text)
            self.image.root.children.append(Widget('UILabel',text))
            r[2] = r[3] = 0
            return obj
        if call.startswith('_$s7SwiftUI6ButtonVA2A4TextVRszrlE_6action') and 'LocalizedStringKey' in call:
            key = self.string(obj,r[1])
            text = getattr(self.image,'localizations',{}).get(key,key)
            self.image.root.children.append(Widget('UIButton',text,handler=(r[4],r[5])))
            return 0
        if call.endswith(('Ma','vgZ')):
            return self.metadata(call)
        if call.startswith('_$s7SwiftUI4TextVyACxc'):
            text = self.at(obj)
            if not self.image.root.children or self.image.root.children[-1].text!=text:
                self.image.root.children.append(Widget('UILabel',text))
            first,r[1] = self.encode(text)
            r[2] = r[3] = 0
            return first
        if call.startswith('_$s7SwiftUI14ObservedObjectV12wrappedValue'):
            r[1] = obj
            return 0
        if call.startswith('_$s7SwiftUI9LazyVGridV'):
            return self.invoke(r[5],depth+1,r[6],r[8])
        if call.startswith('_$s7SwiftUI12ProgressView'):
            return 0
        if call.startswith(('_$s7SwiftUI4FontV','_$s7SwiftUI5ColorV','_$s7SwiftUI25CircularProgressViewStyleV')):
            return self.metadata(call)
        # Presentation-only modifiers preserve the value for subsequent guest calls.
        if call.startswith(('_$s7SwiftUI4TextV','_$s7SwiftUI4ViewPAAE','_$s7SwiftUI17EnvironmentValuesV',
                            '_$s7SwiftUI5StateV14projectedValue','_$s7SwiftUI12SceneBuilderV',
                            '_$s7SwiftUI19_ConditionalContent','_$s7SwiftUI12_FrameLayout',
                            '_$s7SwiftUI10EdgeInsets','_$s7SwiftUI7DividerV','_$s7SwiftUI8GridItemV',
                            '_$s7SwiftUI16_FlexFrameLayout','_$s7SwiftUI11StrokeStyle')):
            return obj
        raise ValueError('Unsupported SwiftUI call '+str(call)[:120])

    def interface(self):
        # A single View witness can be called on the concrete WindowGroup
        # result, including its initialized @State and captured action closures.
        views = [addr for name,addr in self.image.symbols.items()
                 if name.endswith('4body4BodyQzvgTW') and 'V7SwiftUI' in name
                 and not (self.app and name.startswith(self.app+'7SwiftUI'))]
        if not hasattr(self,'window') or len(views)!=1 or any(
                'BlockV7SwiftUI' in name for name in self.image.symbols):
            return self.panels()
        self.body = views[0]
        self.image.click = self.click
        self.image.engine = 'ARM64 · SwiftUI'
        self.render()

    def render(self):
        self.image.root = Widget('View')
        self.invoke(self.body,0,self.window,self.alloc())
        if not self.image.root.children:
            raise ValueError('No supported SwiftUI content')

    def click(self,view):
        code,context = view.handler
        self.invoke(code,0,context)
        self.render()

    def panels(self):
        """Execute the SwiftUI block view witnesses against default preview state.

        SwiftUI layouts are opaque generic tuples. Surface presents the localized
        strings actually requested while each body runs in separate preview tabs.
        The tab controls belong to Surface, not the app's navigation hierarchy.
        """
        image = self.image
        if not getattr(self,'window',None):
            raise ValueError('Missing SwiftUI WindowGroup')
        roots = [addr for name,addr in image.symbols.items()
                 if 'RootViewV7SwiftUI' in name and name.endswith('4body4BodyQzvgTW')]
        if len(roots)==1:
            self.invoke(roots[0],0,self.window,self.alloc())
        self.bodies = []
        image.tab_items = []
        for name,addr in image.symbols.items():
            if not ('BlockV7SwiftUI' in name and name.endswith('4body4BodyQzvgTW')):
                continue
            self.panel(addr)
            if len(image.root.children)>1:
                self.bodies.append(addr)
                image.tab_items.append(image.root.children[1].text)
                image.instances[addr] = name.split('V7SwiftUI')[0]
        if not self.bodies:
            raise ValueError('No supported SwiftUI block views')
        image.select = self.select
        self.select(0)

    def panel(self,addr):
        self.image.root = Widget('View')
        self.image.root.children.append(Widget('UILabel','SwiftUI preview · No live readings'))
        self.invoke(addr,0,self.context(addr),self.alloc())

    def select(self,index):
        if type(index)!=int or not 0<=index<len(self.bodies):
            raise ValueError('Unknown SwiftUI preview')
        addr = self.bodies[index]
        self.panel(addr)
        self.image.controller = addr
        self.image.tab_index = index


def start(image,dimensions):
    swift = Swift(image)
    image.engine = 'ARM64 · SwiftUI preview'
    image.dispatch = swift.dispatch
    swift.main()
    swift.interface()
    return image
