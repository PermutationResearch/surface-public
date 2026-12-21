"""Bounded DEX execution for programmatically constructed Android views."""
from struct import pack, unpack, unpack_from

from . import android_compat, android_compose, android_jni, java
from .android import Framework, ACTIVITY, is_framework_class, widget_kind
from .dalvik_file import DexFile
from .native import Program, Widget, signed, divide, BoxedZero, box


STRING_TYPES = {'Ljava/lang/String;','Ljava/lang/CharSequence;','Ljava/lang/Object;','Ljava/lang/Comparable;',
                'Ljava/io/Serializable;'}
NUMBER_TYPES = {'Ljava/lang/Number;','Ljava/lang/Object;','Ljava/lang/Comparable;','Ljava/io/Serializable;'}
INTEGER_TYPES = NUMBER_TYPES|{'Ljava/lang/Integer;','Ljava/lang/Long;','Ljava/lang/Short;','Ljava/lang/Byte;'}
FLOAT_TYPES = NUMBER_TYPES|{'Ljava/lang/Double;','Ljava/lang/Float;'}


class GuestException(ValueError):
    """An exception explicitly raised by guest code or an emulated Java API."""
    def __init__(self,kind,message='',value=None):
        super().__init__(kind+' '+message)
        self.value = value or Widget(kind,message)


def catch_target(vm,image,code,count,handlers,pc,exc):
    # try_item offsets are relative to the encoded_catch_handler_list.
    start = code+16+4*((count+1)//2)
    for i in range(handlers):
        vm.step()
        first,length,offset = unpack_from('<IHH',image.data,start+i*8)
        if not first<=pc<first+length:
            continue
        pos = start+handlers*8+offset
        raw,end = image.integer(pos)
        size = signed(raw,7*(end-pos))
        pos = end
        for _ in range(abs(size)):
            vm.step()
            kind,pos = image.integer(pos)
            address,pos = image.integer(pos)
            target = image.typename(kind)
            if vm.is_kind(exc.kind,target) or target=='Ljava/lang/Throwable;' or (
                    target=='Ljava/lang/Exception;' and exc.kind.endswith('Exception;')):
                return address
        if size<=0:
            return image.integer(pos)[0]
        break
    return None


def as_float(value):
    return value if isinstance(value,float) else unpack('<f',pack('<I',value & 0xffffffff))[0]


def to_integer(value, bits):
    """Java's float-to-integer narrowing: NaN is 0, and values beyond the range saturate."""
    if value!=value:
        return 0
    limit = 1<<(bits-1)
    if value>=limit:
        return limit-1
    if value<=-limit:
        return -limit
    return int(value)


BOXED = {'Ljava/lang/Integer;','Ljava/lang/Long;','Ljava/lang/Short;','Ljava/lang/Byte;','Ljava/lang/Boolean;',
         'Ljava/lang/Float;','Ljava/lang/Double;','Ljava/lang/Character;'}


def boxed_value(owner, value):
    """new Integer(5), new Boolean("true"), new Character('x'): the host value the box stands for."""
    if owner=='Ljava/lang/Character;':
        return chr(value) if isinstance(value,int) else value
    if not isinstance(value,str):
        return float(value) if owner in ('Ljava/lang/Float;','Ljava/lang/Double;') else value
    if owner=='Ljava/lang/Boolean;':
        return int(value.lower()=='true')
    try:
        if owner in ('Ljava/lang/Float;','Ljava/lang/Double;'):
            return float(value.strip())
        number = int(value,10)
    except ValueError:
        raise GuestException('Ljava/lang/NumberFormatException;',f'For input string: "{value}"') from None
    bits = {'Ljava/lang/Integer;':32,'Ljava/lang/Long;':64,'Ljava/lang/Short;':16,'Ljava/lang/Byte;':8}[owner]
    if not -(1<<bits-1)<=number<1<<bits-1:
        raise GuestException('Ljava/lang/NumberFormatException;',f'Value out of range. Value:"{value}" Radix:10')
    return number


def platform_widget_is(vm, kind, descriptor):
    """instance-of for the platform's widget classes, which the session names by short kind (FrameLayout)."""
    if not isinstance(kind,str) or not descriptor.startswith(('Landroid/widget/','Landroid/view/')):
        return False
    base = kind
    for _ in range(32):  # A guest view class is also the platform widget it extends.
        if base not in vm.parents:
            break
        base = vm.parents[base]
    from .android import widget_kind
    from .android_compat import widget_is
    descriptor_form = lambda name: name.startswith('L') and name.endswith(';')  # Short kinds like ListView also start with L.
    short = widget_kind(base) if descriptor_form(base) else base
    if descriptor_form(short) or short not in android_compat.WIDGET_PARENTS and short not in ('View','ViewGroup'):
        return False
    return widget_is(short,descriptor.rsplit('/',1)[1][:-1]) and descriptor.count('/')==2


def null_call(method):
    """The message ART gives for a call on a null reference."""
    def java(descriptor):
        depth = len(descriptor)-len(descriptor.lstrip('['))
        base = descriptor[depth:]
        names = {'V':'void','Z':'boolean','B':'byte','S':'short','C':'char','I':'int','J':'long','F':'float','D':'double'}
        name = names.get(base) or base[1:-1].replace('/','.')
        return name+'[]'*depth
    owner,name,result,params = method
    return (f"Attempt to invoke virtual method '{java(result)} {java(owner)}.{name}"
            f"({', '.join(java(p) for p in params)})' on a null object reference")


def decode_floats(params, args):
    """Platform calls get float and double arguments as numbers, not register bits. Wide pairs keep their slots."""
    from .java import wide
    width = sum(2 if p in ('J','D') else 1 for p in params)
    position = len(args)-width  # 1 when a receiver comes first
    if position not in (0,1):
        return args
    args = list(args)
    for p in params:
        if p=='D' and isinstance(args[position],int):
            args[position] = wide(args[position])
        elif p=='F' and isinstance(args[position],int):
            args[position] = as_float(args[position])
        position += 2 if p in ('J','D') else 1
    return args


def switch(words, pc, key):
    def word(i):
        return signed(words[i] | words[i+1]<<16)
    pos = pc+word(pc+1)
    if pos>=0 and words[pos]==0x200:
        count = words[pos+1]
        if pos+2+count*4 > len(words):
            raise ValueError('Invalid sparse switch')
        lo,hi = 0,count
        while lo<hi:
            mid = (lo+hi)//2
            value = word(pos+2+2*mid)
            if value==key:
                return word(pos+2+2*(mid+count))
            if value<key:
                lo = mid+1
            else:
                hi = mid
        return 3
    if pos<0 or words[pos]!=0x100 or pos+4+2*words[pos+1]>len(words):
        raise ValueError('Invalid packed switch')
    i = key-word(pos+2)
    return word(pos+4+2*i) if 0<=i<words[pos+1] else 3


class Dex(Framework, Program):
    platform = 'Android'
    engine = 'DEX'

    def __init__(self, data, read=None, extra=()):
        super().__init__()
        self.read = read
        self.ids = {}
        self.window = Widget('Window')
        self.statics = {}
        self.libraries = {}
        self.attributes = Widget('LayoutParams')
        # The simulator reuses program.data when launching a new intent.
        self.data = data if isinstance(data,tuple) else (data,*extra)
        self.images = [DexFile(chunk) for chunk in self.data]

    def link(self,image,classes):
        if image.word(96)>16384:
            raise ValueError('This DEX has too many classes for the native interpreter')
        self.setup_fields(image)
        for i in range(image.word(96)):
            offset = image.word(100)+32*i
            owner = image.typename(image.word(offset))
            if owner in classes:
                raise ValueError('Duplicate DEX class '+owner)
            classes.add(owner)
            if is_framework_class(owner) or owner in android_compose.BRIDGED:
                continue
            if image.word(offset+4)&0x400:
                self.abstract.add(owner)
            self.class_defs[owner] = image,offset
            image.constants(offset,self)
            parent = image.word(offset+8)
            interfaces = image.word(offset+12)
            if interfaces:
                count = image.word(interfaces)
                if count>256:
                    raise ValueError('Too many DEX interfaces')
                # Declaration order, as Class.getInterfaces reports it.
                self.interfaces[owner] = tuple(image.typename(i) for i in unpack_from(f'<{count}H',image.data,interfaces+4))
            if parent!=0xffffffff:
                self.parents[owner] = image.typename(parent)
            for key, code in image.methods_for(offset):
                self.step()
                if not code:
                    self.native_methods.add(key)
                    continue
                self.code[key] = image,code
                _,name,result,params = key
                if name=='<init>' and params:
                    self.names.setdefault((owner,name),key)
                elif name!='onCreate' or (result,params)==('V',('Landroid/os/Bundle;',)):
                    self.names[owner,name] = key

    def close(self):
        for release in self.application.fields.pop('database_finalizers',[]):
            release()

    def start(self,extras=None):
        self.extras = extras or {}
        self.code,self.names,self.interfaces = {},{},{}
        self.native_methods,self.abstract = set(),set()
        self.class_defs = {}  # Guest class descriptor -> (DEX image, class_def offset).
        self.budget = 250000
        self.setup()
        classes = set()
        for image in self.images:
            self.link(image,classes)
        # A DEX field reference may name a subclass rather than the declaring class.
        declared = set().union(*(image.instance_fields for image in self.images))
        for image in self.images:
            for i,field in list(image.field_refs.items()):
                owner,name,kind = field
                for _ in range(32):
                    if (owner,name,kind) in declared:
                        image.field_refs[i] = owner,name,kind
                        break
                    if owner not in self.parents:
                        break
                    owner = self.parents[owner]
        activities,bare = [],set()
        for owner in classes-self.abstract:
            if not self.is_kind(owner,ACTIVITY):
                continue
            target = owner
            for _ in range(32):
                if target not in self.parents or (target,'onCreate') in self.names:
                    break
                target = self.parents[target]
            if (target,'onCreate') in self.names:
                self.names[owner,'onCreate'] = self.names[target,'onCreate']
                activities.append(owner)
            else:
                bare.add(owner)
        if self.read and (len(activities)>1 or bare):
            from .resources import launcher
            main = launcher(self.read)
            # A launcher activity may inherit every lifecycle method from the platform.
            activities = [owner for owner in [*activities,*bare] if owner==main] or activities
        if len(activities)!=1:
            raise ValueError('Expected one launchable Android Activity')
        owner = activities[0]
        self.entry_name = owner[1:-1].replace('/','.')
        self.name = self.entry_name.split('.')[-1].removesuffix('Activity') or 'Android'
        if self.read:
            from .resources import app_label
            self.name = app_label(self.read) or self.name
        android_compat.start_application(self)
        self.launch(owner)
        for observer in list(self.layout_observers):
            for listener in observer.fields['layout'][:]:
                self.invoke((listener.kind,'onGlobalLayout','V',()),[listener],0,virtual=True)
        return self

    def launch(self, owner, depth=0):
        self.launching = getattr(self,'launching',0)+1
        if self.launching==1:
            self.after_launch = []
        try:
            self.start_activity(owner,depth)
        finally:
            self.launching -= 1
        if not self.launching:
            jobs,self.after_launch = self.after_launch,[]
            for job in jobs[:32]:
                job()
            self.run_due()

    def run_due(self):
        """Before the first frame the main looper runs work already due: posted Runnables and new threads."""
        if not any(not frame and time<=self.clock for time,_,frame in self.pending):
            return
        frames = [entry for entry in self.pending if entry[2]]
        self.pending[:] = [entry for entry in self.pending if not entry[2]]
        try:
            self.drain(0)
        finally:
            self.pending.extend(frames)  # Animation callbacks wait for a frame, as on a phone.

    def start_activity(self, owner, depth=0):
        self.initialize(owner,depth)
        activity = Widget(owner)
        constructor = owner,'<init>','V',()
        if constructor in self.code:
            self.execute(constructor,[activity],depth)
        self.activity = activity
        if (owner,'onCreate') in self.names:
            self.execute(self.names[owner,'onCreate'],[activity,0],depth)
        from .android_dispatch import override
        if self.activity is activity and not activity.fields.get('finishing'):
            override(self,activity,'onStart','V',(),[],depth)
        if self.activity is activity and not activity.fields.get('finishing'):
            override(self,activity,'onPostCreate','V',('Landroid/os/Bundle;',),[0],depth)  # After onStart, as on a phone.
        if not activity.fields.get('finishing'):
            self.resume(depth)  # finish() in onCreate skips onStart and onResume.
        if self.activity is activity and not activity.fields.get('finishing'):
            override(self,activity,'onPostResume','V',(),[],depth)
        if self.activity is activity:
            from .android_menu import build
            build(self,activity,depth)

    def enter(self, view):
        listener = view.fields['editor']
        self.execute(self.names[listener.kind,'onEditorAction'],
                     [listener,view,view.fields.get('ime',6),0])

    def swipe(self, start, end, ms):
        listener = self.touch
        event = Widget('MotionEvent')
        event.fields.update(start=start, end=end, ms=ms)
        receiver = listener.touch
        self.execute(self.names[receiver.kind,'onTouch'],[receiver,listener,event])

    def click(self,view):
        receiver = view.handler
        self.dispatch(view,receiver)
        if self.pending:
            self.drain(0)

    def invoke(self,idx,args,depth,virtual=False):
        owner,name,result,params = idx
        if owner in android_compose.BRIDGED:
            value = android_compose.invoke(self,idx,args,depth)
            if value is not NotImplemented:
                return value
        if owner=='Ljava/lang/System;' and name=='loadLibrary':
            return android_jni.load(self,args[0])
        target = args[0].kind if virtual and args and isinstance(args[0],Widget) else owner
        if virtual and args and args[0] in (0,None) and not isinstance(args[0],BoxedZero) and (
                idx in self.code or idx in self.native_methods):
            raise GuestException('Ljava/lang/NullPointerException;',null_call(idx))  # ART checks before entry.
        for _ in range(32):
            key = target,name,result,params
            if key in self.native_methods:
                self.initialize(target,depth+1)
                return android_jni.invoke(self,key,args,depth+1)
            if key in self.code:
                self.initialize(target,depth+1)
                # Audio is silent, so omit generating PCM buffers for SoundPool.
                if target in self.audio_owners and result=='[S' and params[:1]==('D',):
                    return []
                return self.execute(key,args,depth+1)
            if name=='<init>' or target not in self.parents:
                break
            target = self.parents[target]
        if target!=owner and idx in self.code:
            self.initialize(owner,depth+1)
            return self.execute(idx,args,depth+1)
        obj = args[0] if args else None
        if 'D' in params or 'F' in params:
            args = decode_floats(params,args)
        value = self.bridge(owner,name,args,depth)
        if value is not NotImplemented:
            return value
        value = android_compat.invoke(self,idx,args,depth)
        if value is not NotImplemented:
            return value
        if name=='<init>' and owner=='Ljava/lang/StringBuilder;' and len(args)>1 and isinstance(args[1],str):
            obj.text = args[1]
            return
        if name=='<init>' and owner=='Landroid/view/GestureDetector;':
            self.gestures = True
            obj.fields['listener'] = args[-1]
            return
        if name=='<init>' and owner=='Landroid/widget/ArrayAdapter;':
            # (Context, resource[, textViewResourceId][, items]): the context and layouts are kept for the app.
            obj.fields['context'] = args[1] if len(args)>1 else 0
            obj.fields['resource'] = args[2] if len(args)>2 and isinstance(args[2],int) else 0
            if len(args)>3 and isinstance(args[3],int) and not isinstance(args[3],bool):
                obj.fields['textViewResourceId'] = args[3]
            items = args[-1] if len(args)>3 or len(args)==3 and not isinstance(args[-1],int) else []
            if isinstance(items,list):
                items = Widget('ListView',children=[java.array_item(item) for item in items])
            obj.fields['items'] = items if isinstance(items,Widget) else Widget('ListView')
            return
        if name=='<init>' and owner=='Ljava/lang/String;':
            return java.invoke(owner,name,args)
        if name=='<init>' and owner in BOXED and len(args)>1:
            return box(boxed_value(owner,args[1]))
        if name=='<init>' and (owner.startswith('Landroid/') or owner in ('Ljava/lang/Object;','Ljava/lang/StringBuilder;')):
            return
        if name=='valueOf' and owner=='Ljava/lang/String;' and params[:1]==('C',):
            return chr(args[0]&0xffff)
        if name=='getIntent':
            self.accepts_intent = True
            return self.intent
        if name=='getExtras':
            return self.extras or 0
        if name=='getString' and owner=='Landroid/os/Bundle;':
            return obj.get(args[1],args[2] if len(args)>2 else 0)
        if name=='parseColor' and owner=='Landroid/graphics/Color;':
            return java.color(obj)
        if name=='getWindow':
            return self.window
        if name=='getDecorView':
            return self.root
        if name=='getAttributes':
            return self.attributes
        if name in ('setAttributes','setSystemUiVisibility','addFlags'):
            return
        if name=='getSystemService' and args[1]=='power':
            return Widget('PowerManager')
        if name=='newWakeLock':
            return Widget('WakeLock')
        if name=='requestWindowFeature':
            return 1
        if name=='getResources':
            return Widget('Resources')
        if name in ('getString','getText','getColor','getInteger','getBoolean') and len(args)>1 and isinstance(args[1],int):
            from .resources import resource
            if name=='getColor':
                from .android_xml import color
                return color(self.read,self.read('resources.arsc'),args[1])
            value = resource(self.read('resources.arsc'),args[1])
            if len(args)>2 and name=='getString':
                return java.invoke('Ljava/lang/String;','format',[value,args[2]])
            return value
        if name=='setBackgroundColor':
            obj.background = f'#{args[1]&0xffffff:06x}'
            return
        if name=='setVisibility':
            obj.visible = args[1]==0
            obj.fields['visibility'] = args[1]
            return
        if name=='setOnTouchListener':
            obj.touch = args[1]
            if self.gestures:
                self.touch = obj
            return
        if name=='onTouchEvent' and owner=='Landroid/view/GestureDetector;':
            listener = obj.fields['listener']
            event = args[1].fields
            start,end = event['start'],event['end']
            velocity = [1000*(b-a)/max(1,event['ms']) for a,b in zip(start,end)]
            return self.execute(self.names[listener.kind,'onFling'],[listener,start,end,*velocity],depth+1)
        if name in ('getX','getY') and owner=='Landroid/view/MotionEvent;':
            return float(obj[int(name=='getY')])
        if name=='setImeOptions':
            obj.fields['ime'] = args[1]
            return
        if name=='setOnEditorActionListener':
            obj.fields['editor'] = args[1]
            return
        if name=='setAdapter':
            obj.fields['adapter'] = args[1]
            obj.fields['items'] = args[1].fields.get('items',args[1]) if args[1] else Widget('ListView')
            return
        if name in ('setStackFromBottom','setTranscriptMode','setSelection'):
            return
        if owner in ('Ljava/lang/Double;','Ljava/lang/Long;','Ljava/lang/Math;'):
            return java.invoke(owner,name,args)
        if name=='onCreate' and owner=='Landroid/app/Activity;':
            return
        if name=='parseInt' and owner=='Ljava/lang/Integer;':
            from .java_more import parse_integer
            return parse_integer(obj,args[1] if len(args)>1 else 10)
        if name=='isEmpty' and not owner.startswith('Ljava/util/'):
            return int(not obj)
        if name=='length':
            return len(obj.text if isinstance(obj,Widget) else obj)
        if name=='toString':
            return obj.text if isinstance(obj,Widget) else str(obj)
        if name=='append' and owner=='Ljava/lang/StringBuilder;':
            if len(obj.text)>1<<20:
                raise ValueError('String builder exceeds size limit')
            value = args[1]
            if params==('C',) and isinstance(value,int):
                value = chr(value&0xffff)  # append(char): the character, not its code.
            elif params==('Z',):
                value = 'true' if value else 'false'
            elif params in (('Ljava/lang/String;',),('Ljava/lang/CharSequence;',)) and value in (0,None):
                value = 'null'
            obj.text += value.text if isinstance(value,Widget) else str(value)
            return obj
        if owner.startswith('Ljava/'):
            return java.invoke(owner,name,args)
        if name=='setContentView':
            if isinstance(args[1], int):
                if not self.read:
                    raise ValueError('Compiled layouts require the full APK')
                self.root = self.inflate(args[1],depth)
            else:
                self.root = args[1]
        elif name=='findViewById':
            if isinstance(obj,Widget) and isinstance(obj.tag,int) and obj.tag==args[1]!=-1 and obj is not self.activity:
                return obj  # View.findViewById matches the view itself first.
            if isinstance(obj,Widget) and obj.children and args[1]!=-1:
                # View.findViewById searches the view's own subtree first.
                pending = [obj]
                for _ in range(4096):
                    if not pending:
                        break
                    view = pending.pop()
                    if view.tag==args[1] and isinstance(view.tag,int):
                        return view
                    pending.extend(reversed(view.children))
            # An activity under the visible one keeps its own views.
            root,ids = next(((entry[0],entry[1]) for entry in self.stack if entry[2] is obj),(self.root,self.ids))
            return root if args[1]==0x01020002 else ids.get(args[1],0)
        elif name=='addView':
            obj.children.append(args[1])
        elif name=='setText':
            if not isinstance(args[1],str):
                obj.text = self.text(args[1])
                return
            obj.text = args[1]
        elif name=='getText':
            return obj.text
        elif name=='setHint':
            obj.hint = args[1]
        elif name=='setInputType':
            obj.numeric = args[1] == 2
        elif name=='setId':
            obj.tag = args[1]
        elif name=='getId':
            return obj.tag
        elif name=='setOnClickListener':
            obj.handler = args[1]
        elif name=='setContentDescription':
            obj.identifier = args[1]
        elif name not in ('setPadding','setOrientation','setTextSize','setGravity'):
            from .android_more import platform_owner
            base = platform_owner(self,owner)
            if base!=owner:
                # A guest class inherits this method from the platform class it extends.
                return self.invoke((base,name,result,params),args,depth)
            return android_compat.fallback(self,idx,args)

    @property
    def guest_owners(self):
        owners = self.__dict__.get('_guest_owners')
        if owners is None:
            owners = self.__dict__['_guest_owners'] = {key[0] for key in self.code}
        return owners

    def execute(self,idx,args,depth=0):
        image,code = self.code[idx]
        size, inputs, _, handlers, _, count = unpack_from('<4HII',image.data,code)
        if inputs!=len(args) or size<inputs or size>1024 or count>32768 or depth>32:
            raise ValueError('Unsupported DEX method layout for '+idx[1])
        words = unpack_from(f'<{count}H',image.data,code+16)
        reg = [0]*(size-inputs)+args
        pc,result = 0,None
        while 0<=pc<count:
            self.step()
            ins = words[pc]
            op, a = ins & 255, ins >> 8
            lo,hi = a&15,a>>4
            step = 1
            if op==0:
                pass
            elif op in (1,4,7):
                reg[lo] = reg[hi]
            elif op in (2,5,8):
                reg[a] = reg[words[pc+1]]
                step = 2
            elif op in (3,6,9):
                reg[words[pc+1]] = reg[words[pc+2]]
                step = 3
            elif op in (10,11,12,13):
                reg[a] = result
            elif op==14:
                return
            elif op in (15,16,17):
                return reg[a]
            elif op==0x12:
                reg[lo] = signed(hi,4)
            elif op in (0x16,0x17,0x18,0x19):
                width = (1,2,4,1)[op-0x16]
                value = sum(words[pc+1+i]<<(i*16) for i in range(width))
                reg[a] = signed(value,16*width) << (48 if op==0x19 else 0)
                step = 1+width
            elif op==0x15:
                reg[a] = signed(words[pc+1]<<16)
                step = 2
            elif op in (0x1d,0x1e):
                pass  # A single-threaded guest always owns its monitor.
            elif op==0x1b:  # const-string/jumbo
                reg[a] = image.string(words[pc+1] | words[pc+2]<<16)
                step = 3
            elif op==0x1f:
                descriptor = image.typename(words[pc+1])
                expected = widget_kind(descriptor) if is_framework_class(descriptor) else descriptor.split('/')[-1][:-1]
                actual = 'String' if isinstance(reg[a],str) else getattr(reg[a],'kind',None)
                if actual in ('FrameLayout','LinearLayout','ScrollView','RelativeLayout','TableLayout',
                              'ListView','GridView','TableRow','HorizontalScrollView') and expected=='ViewGroup':
                    actual = expected
                if actual in ('Button','EditText','CheckBox','RadioButton','Switch','ToggleButton') and expected=='TextView':
                    actual = expected
                if actual=='String' and expected in ('CharSequence','Class'):
                    actual = expected  # Class objects are descriptor strings here.
                if isinstance(reg[a],(int,float)) and expected in ('Boolean','Integer','Float','Number','Long','Double','Short','Byte','Comparable','Character','Serializable'):
                    actual = expected
                if isinstance(reg[a],str) and len(reg[a])==1 and expected=='Character':
                    actual = expected  # A boxed char is a one-character string.
                if isinstance(reg[a],list) and descriptor.startswith('['):
                    actual = descriptor
                if isinstance(reg[a],list) and expected in ('List','Collection','Iterable','ArrayList','AbstractList','RandomAccess'):
                    actual = expected  # Arrays.asList and friends return host lists.
                if actual=='LayoutParams' and not is_framework_class(descriptor):
                    from .android_more import platform_owner
                    if platform_owner(self,descriptor).endswith('LayoutParams;'):
                        actual = expected  # Platform layout parameters stand in for a guest subclass.
                if (reg[a] and actual not in (expected,descriptor) and expected!='View'
                        and not self.is_kind(actual,descriptor)):
                    base = actual
                    for _ in range(32):  # A guest class is also every platform class it extends.
                        if base not in self.parents:
                            break
                        base = self.parents[base]
                    if not android_compat.cast_allowed(widget_kind(base) if isinstance(base,str) else base,expected):
                        raise ValueError('Unsupported Android cast to '+expected)
                step = 2
            elif op in (0x13,0x14,0x1a,0x22):
                value = words[pc+1]
                step = 2
                if op==0x22:
                    cls = image.typename(value)
                    reg[a] = Widget(widget_kind(cls))
                elif op==0x1a:
                    reg[a] = image.string(value)
                elif op==0x14:
                    reg[a] = signed(value | words[pc+2]<<16)
                    step = 3
                else:
                    reg[a] = signed(value,16)
            elif op==0x1c:
                reg[a] = image.typename(words[pc+1])
                step = 2
            elif op in (0x24,0x25):
                packed = words[pc+2]
                regs = ([(packed>>k)&15 for k in range(0,16,4)]+[lo])[:hi] if op==0x24 else range(packed,packed+a)
                result = [reg[i] for i in regs]
                step = 3
            elif op==0x26:
                data = pc+signed(words[pc+1] | words[pc+2]<<16)
                width,n = words[data+1],words[data+2] | words[data+3]<<16
                if data<0 or words[data]!=0x300 or n>len(reg[a]) or width not in (1,2,4,8) or data+4+(width*n+1)//2>count:
                    raise ValueError('Invalid DEX array data')
                fmt = {1:'b',2:'h',4:'i',8:'q'}[width]
                reg[a][:n] = unpack_from(f'<{n}{fmt}',image.data,code+16+2*(data+4))
                step = 3
            elif op==0x20:
                descriptor = image.typename(words[pc+1])
                value = reg[hi]
                kind = getattr(value,'kind',None)
                if isinstance(value,str):
                    matched = descriptor in STRING_TYPES
                elif isinstance(value,bool) or not isinstance(value,(int,float,list)):
                    matched = self.is_kind(kind,descriptor) or platform_widget_is(self,kind,descriptor)
                elif isinstance(value,list):
                    matched = descriptor.startswith('[') or descriptor in ('Ljava/util/Collection;','Ljava/lang/Object;')
                else:
                    # A register holds a primitive or its box. 0 is also null, which matches nothing.
                    matched = value!=0 and descriptor in (FLOAT_TYPES if isinstance(value,float) else INTEGER_TYPES)
                reg[lo] = int(matched)
                step = 2
            elif op==0x21:
                if not isinstance(reg[hi],(list,str)):
                    raise GuestException('Ljava/lang/NullPointerException;','Array length of a null object')
                reg[lo] = len(reg[hi])
            elif op==0x23:
                # One array may be large (audio and image buffers). Each step has a total allowance.
                self.heap = getattr(self,'heap',0)+max(reg[hi],0)
                if not 0<=reg[hi]<=1<<20 or self.heap>1<<22:
                    raise ValueError('Unsupported guest array length')
                reg[lo] = [0]*reg[hi]
                step = 2
            elif 0x44<=op<=0x51:
                array,index = reg[words[pc+1]&255],reg[words[pc+1]>>8]
                if not isinstance(array,list):
                    if array in (0,None):
                        raise GuestException('Ljava/lang/NullPointerException;','Array access on a null object')
                    raise ValueError('Invalid guest array access')
                if not 0<=index<len(array):
                    raise GuestException('Ljava/lang/ArrayIndexOutOfBoundsException;',
                                         f'length={len(array)}; index={index}')
                if op<0x4b:
                    reg[a] = array[index]
                else:
                    array[index] = reg[a]
                step = 2
            elif op in (0x2b,0x2c):
                step = switch(words,pc,reg[a])
            elif op==0x31:
                x,y = reg[words[pc+1]&255],reg[words[pc+1]>>8]
                reg[a] = int(x>y)-int(x<y)
                step = 2
            elif op in (0x2f,0x30):
                x,y = java.wide(reg[words[pc+1]&255]),java.wide(reg[words[pc+1]>>8])
                reg[a] = int(x>y)-int(x<y)
                step = 2
            elif op in (0x2d,0x2e):
                x,y = as_float(reg[words[pc+1]&255]),as_float(reg[words[pc+1]>>8])
                reg[a] = int(x>y)-int(x<y)
                step = 2
            elif op==0x2a:
                step = signed(words[pc+1] | words[pc+2]<<16)
            elif op in (0x28,0x29):
                step = signed(a,8) if op==0x28 else signed(words[pc+1],16)
            elif 0x32<=op<=0x3d:
                x,y = (reg[lo],reg[hi]) if op<0x38 else (reg[a],0)
                if op in (0x38,0x39) and isinstance(x,BoxedZero):
                    x = 1  # if-eqz/if-nez on a boxed zero: a reference, not null.
                cond = (op-0x32)%6
                take = (x==y if cond==0 else x!=y if cond==1 else x<y if cond==2 else
                        x>=y if cond==3 else x>y if cond==4 else x<=y)
                step = signed(words[pc+1],16) if take else 2
            elif 0x52<=op<=0x5f:
                if not isinstance(reg[hi],Widget):
                    owner,field_name,field_type = image.field(words[pc+1])
                    kind = null_call((owner,field_name,field_type,()))
                    described = kind[kind.index("'")+1:kind.index('(')]  # 'type owner.name' in Java names
                    verb = 'read from' if op<0x59 else 'write to'
                    raise GuestException('Ljava/lang/NullPointerException;',
                                         f"Attempt to {verb} field '{described}' on a null object reference")
                fields = reg[hi].fields
                index = image.field(words[pc+1])
                if op<0x59:
                    reg[lo] = fields.get(index,0)
                else:
                    fields[index] = reg[lo]
                step = 2
            elif 0x60<=op<=0x6d:
                index = image.field(words[pc+1])
                if index[0] in self.parents:
                    self.initialize(index[0],depth)
                if op<0x67:
                    if index not in self.statics:
                        self.static_field(index,depth)
                    reg[a] = self.statics[index]
                else:
                    self.statics[index] = reg[a]
                step = 2
            elif op==0x27 or 0x6e<=op<=0x72 or 0x74<=op<=0x78:
                try:
                    if op==0x27:
                        if not reg[a]:
                            raise GuestException('Ljava/lang/NullPointerException;')
                        raise GuestException(reg[a].kind,reg[a].text,reg[a])
                    packed = words[pc+2]
                    indices = ([(packed>>k)&15 for k in range(0,16,4)]+[lo])[:hi] if op<0x74 else range(packed,packed+a)
                    method = image.method(words[pc+1])
                    values = [reg[i] for i in indices]
                    try:
                        result = self.invoke(method,values,depth,op in (0x6e,0x72,0x74,0x78))
                    except ValueError as error:
                        # A platform call no handler takes, on a null receiver: Java throws before any lookup.
                        if op in (0x6e,0x72,0x74,0x78) and values and values[0] in (0,None) and str(error) in (
                                'Unsupported Android method '+method[0]+'.'+method[1],
                                'Unsupported Java method '+method[0]+'.'+method[1]):
                            raise GuestException('Ljava/lang/NullPointerException;',null_call(method)) from None
                        raise
                    if method[1]=='<init>' and (isinstance(result,str) and method[0]=='Ljava/lang/String;'
                                                or method[0] in BOXED and result is not None):
                        # Strings and boxed values are host values, so the constructed value replaces its receiver.
                        receiver = reg[indices[0]]
                        reg = [result if value is receiver else value for value in reg]
                    step = 3
                except GuestException as error:
                    target = catch_target(self,image,code,count,handlers,pc,error.value)
                    if target is None or target>=count:
                        raise
                    result,pc = error.value,target
                    continue
            elif op in (0x8d,0x8e,0x8f):
                reg[lo] = reg[hi]&65535 if op==0x8e else signed(reg[hi],8 if op==0x8d else 16)
            elif op in (0x81,0x84):
                reg[lo] = signed(reg[hi])
            elif op==0x7c:
                reg[lo] = signed(~reg[hi])
            elif op==0x7e:
                reg[lo] = signed(~reg[hi],64)
            elif op==0x7d:
                reg[lo] = signed(-reg[hi],64)
            elif op==0x7b:
                reg[lo] = signed(-reg[hi])
            elif op==0x80:
                reg[lo] = -java.wide(reg[hi])
            elif op==0x7f:
                reg[lo] = -as_float(reg[hi])
            elif op in (0x82,0x85):
                reg[lo] = float(reg[hi])
            elif op in (0x87,0x88):
                reg[lo] = to_integer(as_float(reg[hi]),32 if op==0x87 else 64)
            elif op==0x89:
                reg[lo] = as_float(reg[hi])
            elif op==0x8c:
                reg[lo] = java.wide(reg[hi])
            elif op==0x8f:
                reg[lo] = signed(reg[hi],16)
            elif op in (0x83,0x86):
                reg[lo] = float(reg[hi])
            elif op in (0x8a,0x8b):
                reg[lo] = to_integer(java.wide(reg[hi]),32 if op==0x8a else 64)
            elif op==0x8e:
                reg[lo] = reg[hi]&65535
            elif 0xa6<=op<=0xaa or 0xc6<=op<=0xca:
                if op>=0xc6:
                    dest,x,y = lo,reg[lo],reg[hi]
                else:
                    dest,x,y = a,reg[words[pc+1]&255],reg[words[pc+1]>>8]
                    step = 2
                reg[dest] = java.calculate((op&15)+5,as_float(x),as_float(y))
            elif 0xab<=op<=0xaf or 0xcb<=op<=0xcf:
                if op>=0xcb:
                    dest,x,y = lo,reg[lo],reg[hi]
                else:
                    dest,x,y = a,reg[words[pc+1]&255],reg[words[pc+1]>>8]
                    step = 2
                x,y = java.wide(x),java.wide(y)
                kind = op&15
                reg[dest] = java.calculate(kind,x,y)
            elif op in range(0x9b,0xa0) or op in range(0xbb,0xc0):
                if op>=0xbb:
                    dest,x,y = lo,reg[lo],reg[hi]
                else:
                    dest,x,y = a,reg[words[pc+1]&255],reg[words[pc+1]>>8]
                    step = 2
                kind = op&15
                reg[dest] = signed(x+y if kind==11 else x-y if kind==12 else x*y if kind==13 else
                                   divide(x,y) if kind==14 else x-divide(x,y)*y,64)
            elif 0xd0<=op<=0xd7:
                x,y = reg[hi],signed(words[pc+1],16)
                reg[lo] = signed(x+y if op==0xd0 else y-x if op==0xd1 else x*y if op==0xd2 else
                                 divide(x,y) if op==0xd3 else x-divide(x,y)*y if op==0xd4 else
                                 x&y if op==0xd5 else x|y if op==0xd6 else x^y)
                step = 2
            elif (0x95<=op<=0x9a or 0xa0<=op<=0xa5 or 0xb5<=op<=0xba or
                  0xc0<=op<=0xc5 or 0xdd<=op<=0xe2):
                if op>=0xdd:
                    dest,x,y = a,reg[words[pc+1]&255],signed(words[pc+1]>>8,8)
                    kind,bits = op-0xdd,32
                    step = 2
                else:
                    if op>=0xb5:
                        dest,x,y = lo,reg[lo],reg[hi]
                    else:
                        dest,x,y = a,reg[words[pc+1]&255],reg[words[pc+1]>>8]
                        step = 2
                    codepoint = op-0x20 if op>=0xb5 else op
                    kind,bits = (codepoint-0xa0,64) if codepoint>=0xa0 else (codepoint-0x95,32)
                shift = y & (bits-1)
                x = signed(x,bits)
                reg[dest] = signed(x&y if kind==0 else x|y if kind==1 else x^y if kind==2 else
                                   x<<shift if kind==3 else x>>shift if kind==4 else
                                   (x&((1<<bits)-1))>>shift,bits)
            elif op in range(0x90,0x95) or op in range(0xb0,0xb5) or op in range(0xd8,0xdd):
                if op>=0xd8:
                    dest,x,y,kind = a,reg[words[pc+1]&255],signed(words[pc+1]>>8,8),op-0xd8
                    step = 2
                elif op>=0xb0:
                    dest,x,y,kind = lo,reg[lo],reg[hi],op-0xb0
                else:
                    dest,x,y,kind = a,reg[words[pc+1]&255],reg[words[pc+1]>>8],op-0x90
                    step = 2
                if not isinstance(x,int) or not isinstance(y,int):
                    raise ValueError('Expected integer operands')
                reg[dest] = signed(x+y if kind==0 else y-x if op==0xd9 else x-y if kind==1 else
                                   x*y if kind==2 else divide(x,y) if kind==3 else x-divide(x,y)*y)
            else:
                raise ValueError(f'Unsupported DEX opcode {op:#x} in {idx[1]} at {pc}')
            pc += step
        raise ValueError('Missing return in DEX method')
