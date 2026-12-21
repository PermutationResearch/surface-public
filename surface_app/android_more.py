"""Further platform calls for the wider compatibility corpus. Reached from android_compat."""
from .native import Widget
from .android_compat import widget_is

SERVICE = 'Landroid/app/Service;'
UPDATERS = tuple(f'Ljava/util/concurrent/atomic/Atomic{kind}FieldUpdater;' for kind in ('Reference','Integer','Long'))
# Objects whose effects are never presented: every call on them is accepted and returns nothing.
INERT = {
    'Landroid/animation/LayoutTransition;','Landroid/view/WindowInsetsController;','Landroid/net/nsd/NsdManager;',
    'Landroid/content/pm/LauncherApps;','Landroid/net/http/HttpResponseCache;','Landroid/graphics/Path;',
    'Landroid/graphics/Matrix;','Landroid/view/WindowInsetsAnimationController;','Landroid/app/StatusBarManager;',
    'Landroid/os/StrictMode;',
}
INSET_TYPES = {'statusBars':1,'navigationBars':2,'captionBar':4,'systemBars':7,'ime':8,'systemGestures':16,
               'mandatorySystemGestures':32,'tappableElement':64,'displayCutout':128}
PAINT_DEFAULTS = {'getAlpha':255,'getColor':-16777216,'getTextSize':12.0,'getStrokeWidth':0.0,'getFlags':1,
                  'getTextScaleX':1.0,'isAntiAlias':0,'getStyle':'FILL','getTypeface':0,'getShader':0,'getTextAlign':'LEFT'}
def bitset(obj, name, params, args):
    bits = obj.fields.get('bits',0) if isinstance(obj,Widget) else 0
    if name=='<init>':
        if len(args)>1 and args[1]<0:
            raise guest_error('java/lang/NegativeArraySizeException','nbits < 0: '+str(args[1]))
        obj.fields['bits'] = 0
        return
    if name=='get' and params==('I',):
        if args[1]<0:
            raise guest_error('java/lang/IndexOutOfBoundsException','bitIndex < 0: '+str(args[1]))
        return (bits>>args[1])&1
    if name in ('set','clear','flip'):
        indices = [value for value,kind in zip(args[1:],params) if kind=='I']
        flag = next((value for value,kind in zip(args[1:],params) if kind=='Z'),name=='set')
        if not indices:
            obj.fields['bits'] = 0  # clear()
            return
        lo = indices[0]
        hi = indices[1] if len(indices)>1 else lo+1
        if lo<0 or hi<lo or hi>1<<20:
            raise guest_error('java/lang/IndexOutOfBoundsException','fromIndex: '+str(lo)+', toIndex: '+str(hi))
        mask = ((1<<hi)-1)^((1<<lo)-1)
        if name=='flip':
            obj.fields['bits'] = bits^mask
        else:
            obj.fields['bits'] = bits|mask if flag else bits&~mask
        return
    if name=='cardinality':
        return bin(bits).count('1')
    if name=='length':
        return bits.bit_length()
    if name=='size':
        return max(64,(bits.bit_length()+63)//64*64)
    if name=='isEmpty':
        return int(bits==0)
    if name in ('nextSetBit','nextClearBit','previousSetBit','previousClearBit'):
        start = args[1]
        step = 1 if name.startswith('next') else -1
        want = 1 if 'Set' in name else 0
        index = start
        limit = max(bits.bit_length(),start)+1
        while 0<=index<=limit:
            if (bits>>index)&1==want:
                return index
            index += step
        return -1
    if name in ('or','and','andNot','xor'):
        other = args[1].fields.get('bits',0)
        obj.fields['bits'] = {'or':bits|other,'and':bits&other,'andNot':bits&~other,'xor':bits^other}[name]
        return
    if name=='intersects':
        return int(bool(bits&args[1].fields.get('bits',0)))
    if name=='equals':
        return int(isinstance(args[1],Widget) and args[1].fields.get('bits')==bits)
    if name=='clone':
        return Widget('Ljava/util/BitSet;',fields={'bits':bits})
    if name=='hashCode':
        return bits&0x7fffffff
    if name=='toString':
        return '{'+', '.join(str(i) for i in range(bits.bit_length()) if bits>>i&1)+'}'
    return NotImplemented

MAP_OWNERS = {'Ljava/util/Map;','Ljava/util/HashMap;','Ljava/util/TreeMap;','Ljava/util/LinkedHashMap;',
              'Ljava/util/concurrent/ConcurrentHashMap;','Ljava/util/concurrent/ConcurrentMap;','Ljava/util/WeakHashMap;',
              'Ljava/util/EnumMap;','Ljava/util/AbstractMap;','Ljava/util/SortedMap;','Ljava/util/NavigableMap;',
              'Ljava/util/Hashtable;','Ljava/util/IdentityHashMap;'}
MAP_DEFAULTS = {'getOrDefault','putIfAbsent','computeIfAbsent','computeIfPresent','compute','merge','replace','remove',
                'forEach','replaceAll','isEmpty','containsValue','putAll'}
THREAD_FIELDS = {'setDaemon':('daemon',0),'isDaemon':('daemon',0),'setName':('name',''),'getName':('name',''),
                 'setPriority':('priority',5),'getPriority':('priority',5),'interrupt':('interrupted',0),
                 'isInterrupted':('interrupted',0),'setUncaughtExceptionHandler':('handler',0),
                 'getUncaughtExceptionHandler':('handler',0),'setContextClassLoader':('loader',0),
                 'getContextClassLoader':('loader',0)}
URL_PARTS = {'getProtocol','getHost','getPort','getDefaultPort','getPath','getQuery','getRef','getAuthority',
             'getUserInfo','getFile','toExternalForm','toString'}
GEOMETRY = {'getTop','getLeft','getBottom','getRight','getX','getY','getZ','getTranslationX','getTranslationY',
            'getTranslationZ','getScrollX','getScrollY','getElevation','getRotation','getPivotX','getPivotY','getBaseline'}
FLOAT_GEOMETRY = {'getX','getY','getZ','getTranslationX','getTranslationY','getTranslationZ','getElevation','getRotation',
                  'getPivotX','getPivotY'}
SCROLLS = ('scrollTo','scrollBy','smoothScrollTo','smoothScrollBy','fling','arrowScroll','pageScroll','setSmoothScrollingEnabled')


def rect(owner,obj,name,args):
    kind = 'F' if owner.endswith('RectF;') else 'I'
    keys = [(owner,side,kind) for side in ('left','top','right','bottom')]
    get = lambda r: [r.fields.get(k,0) for k in keys] if isinstance(r,Widget) else [0,0,0,0]
    def put(values):
        for key,value in zip(keys,values):
            obj.fields[key] = float(value) if kind=='F' else int(value)
    left,top,right,bottom = get(obj)
    if name in ('set','union','intersect') and len(args) in (2,5):
        other = get(args[1]) if len(args)==2 else list(args[1:5])
        if name=='set':
            put(other)
            return
        if name=='union':
            put(other if left>=right or top>=bottom else [min(left,other[0]),min(top,other[1]),max(right,other[2]),max(bottom,other[3])])
            return
        overlap = [max(left,other[0]),max(top,other[1]),min(right,other[2]),min(bottom,other[3])]
        if overlap[0]<overlap[2] and overlap[1]<overlap[3]:
            put(overlap)
            return 1
        return 0
    if name in ('offset','inset') and len(args)==3:
        dx,dy = args[1:3]
        put([left+dx,top+dy,right+dx,bottom+dy] if name=='offset' else [left+dx,top+dy,right-dx,bottom-dy])
        return
    if name=='offsetTo':
        put([args[1],args[2],args[1]+right-left,args[2]+bottom-top])
        return
    if name=='setEmpty':
        put([0,0,0,0])
        return
    answers = {'width':right-left,'height':bottom-top,'centerX':(left+right)/2 if kind=='F' else (left+right)//2,
               'centerY':(top+bottom)/2 if kind=='F' else (top+bottom)//2,'isEmpty':int(left>=right or top>=bottom)}
    if name in answers:
        return answers[name]
    if name=='contains' and len(args)==3:
        return int(left<=args[1]<right and top<=args[2]<bottom)
    return NotImplemented


def bundle(obj,name,args):
    data = obj if isinstance(obj,dict) else obj.fields.setdefault('bundle',{})
    if name=='<init>':
        if len(args)>1 and isinstance(args[1],(dict,Widget)):
            data.update(args[1] if isinstance(args[1],dict) else args[1].fields.get('bundle',{}))
        return
    if name.startswith('put') and len(args)>=3:
        if name=='putAll':
            data.update(args[1] if isinstance(args[1],dict) else args[1].fields.get('bundle',{}))
        else:
            data[args[1]] = args[2]
        return
    if name.startswith('get') and len(args)>=2 and isinstance(args[1],str):
        defaults = {'getString':0,'getCharSequence':0,'getBundle':0,'getParcelable':0,'getSerializable':0,
                    'getStringArrayList':0,'getIntArray':0,'getStringArray':0,'getFloat':0.0,'getDouble':0.0}
        return data.get(args[1],args[2] if len(args)>2 else defaults.get(name,0))
    if name=='containsKey':
        return int(args[1] in data)
    if name in ('isEmpty','size'):
        return int(not data) if name=='isEmpty' else len(data)
    if name=='remove':
        data.pop(args[1],None)
        return
    if name=='clear':
        data.clear()
        return
    if name=='keySet':
        return Widget('Ljava/util/Set;',children=[Widget('TextView',key,fields={'value':key}) for key in data])
    return NotImplemented

INERT_PREFIXES = ('Ljavax/net/ssl/','Ljava/security/','Ljavax/crypto/','Ljavax/security/')


def guest_error(kind,message=''):
    from .dalvik import GuestException
    return GuestException('L'+kind+';',message)


def values(params,args):
    """Argument values without the second slot of each long or double."""
    out,i = [],0
    for kind in params:
        out.append(args[i] if i<len(args) else 0)
        i += 2 if kind in ('J','D') else 1
    return out


def platform_owner(vm,owner):
    """The nearest ancestor that guest code does not define."""
    for _ in range(32):
        if owner not in vm.guest_owners or owner not in vm.parents:
            return owner
        owner = vm.parents[owner]
    return owner


CONSTRUCTOR = 'Ljava/lang/reflect/Constructor;'


def construct(vm,key,given,depth):
    """new T(args) through reflection: the same steps as new-instance and invoke-direct."""
    vm.initialize(key[0],depth+1)
    instance = Widget(key[0])
    vm.invoke(key,[instance,*given],depth+1)
    return instance


def is_view(vm,owner):
    """A View class: the platform's own widgets by name, or an app class that extends one."""
    if owner=='Landroid/view/View;' or vm.is_kind(owner,'Landroid/view/View;'):
        return True
    return owner.startswith(('Landroid/widget/','Landroid/view/','Landroid/webkit/')) and widget_is(
        owner.rsplit('/',1)[1][:-1],'View')


def field_key(vm,obj,cls,name):
    key = next((k for k in obj.fields if isinstance(k,tuple) and len(k)==3 and k[1]==name),None)
    if key is None:
        for image in vm.images:
            for ref in image.field_refs.values():
                if ref[1]==name and (ref[0]==cls or vm.is_kind(obj.kind,ref[0])):
                    return tuple(ref)
        raise guest_error('java/lang/RuntimeException','No such field '+str(name))
    return key


def updater(vm,idx,args):
    owner,name,result,params = idx
    if name=='newUpdater':
        return Widget(owner,fields={'cls':args[0],'name':args[-1]})
    state,obj = args[0].fields,args[1]
    key = field_key(vm,obj,state['cls'],state['name'])
    rest = values(params[1:],args[2:])
    current = obj.fields.get(key,0)
    if name=='get':
        return current
    if name in ('set','lazySet'):
        obj.fields[key] = rest[0]
        return
    if name in ('compareAndSet','weakCompareAndSet'):
        same = current is rest[0] or (not isinstance(current,Widget) and current==rest[0])
        if same:
            obj.fields[key] = rest[1]
        return int(same)
    if name=='getAndSet':
        obj.fields[key] = rest[0]
        return current
    steps = {'getAndIncrement':1,'incrementAndGet':1,'getAndDecrement':-1,'decrementAndGet':-1,
             'getAndAdd':rest[0] if rest else 0,'addAndGet':rest[0] if rest else 0}
    if name in steps:
        obj.fields[key] = current+steps[name]
        return current if name.startswith('getAnd') else obj.fields[key]
    return NotImplemented


UNSAFE = 'Lsun/misc/Unsafe;'
ARRAY_BASE,ARRAY_SCALE,FIRST_OFFSET = 16,4,12  # The guest only ever combines the numbers it was given.


def unsafe(vm,idx,args):
    """sun.misc.Unsafe over guest objects: a field offset names a field, an array offset an element."""
    owner,name,result,params = idx
    state = vm.application.fields
    if name in ('getUnsafe','theUnsafe'):
        return state.setdefault(UNSAFE,Widget(UNSAFE))
    offsets = state.setdefault('unsafeOffsets',{})
    rest = values(params,args[1:])
    if name=='objectFieldOffset':
        field = rest[0]
        if not isinstance(field,Widget) or 'fname' not in field.fields:
            return NotImplemented
        named = field.fields['cls'],field.fields['fname']
        found = next((offset for offset,known in offsets.items() if known==named),None)
        if found is None:
            found = FIRST_OFFSET+4*len(offsets)
            offsets[found] = named
        return found
    if name=='arrayBaseOffset':
        return ARRAY_BASE
    if name=='arrayIndexScale':
        return ARRAY_SCALE
    if len(rest)<2 or not isinstance(rest[1],int):
        return NotImplemented
    target,offset,operands = rest[0],rest[1],rest[2:]
    if isinstance(target,list):
        index = (offset-ARRAY_BASE)//ARRAY_SCALE
        if not 0<=index<len(target):
            raise guest_error('java/lang/ArrayIndexOutOfBoundsException',str(index))
        read = lambda: target[index]
        def write(value):
            target[index] = value
    elif isinstance(target,Widget) and offset in offsets:
        key = field_key(vm,target,*offsets[offset])
        read = lambda: target.fields.get(key,0)
        def write(value):
            target.fields[key] = value
    else:
        return NotImplemented
    current = read()
    if name.startswith('get') and not name.startswith(('getAndAdd','getAndSet')):
        return current
    if name.startswith('put'):
        write(operands[0])
        return None
    if name.startswith(('compareAndSwap','compareAndSet')):
        same = current is operands[0] or (not isinstance(current,Widget) and current==operands[0])
        if same:
            write(operands[1])
        return int(same)
    if name.startswith('getAndAdd'):
        write(current+operands[0])
        return current
    if name.startswith('getAndSet'):
        write(operands[0])
        return current
    return NotImplemented


def reflect(vm,idx,args,depth):
    owner,name,result,params = idx
    obj = args[0] if args else None
    if owner=='Ljava/lang/Class;' and name in ('getMethod','getDeclaredMethod') and isinstance(obj,str):
        wanted = tuple(args[2]) if len(args)>2 and isinstance(args[2],list) else ()
        target = obj
        for _ in range(32):
            if target not in vm.guest_owners:
                break  # A platform class: the call itself decides whether it is supported.
            key = next((k for k in vm.code if k[0]==target and k[1]==args[1] and k[3]==wanted),None)
            if key:
                return Widget('Ljava/lang/reflect/Method;',args[1],fields={'key':key})
            if target not in vm.parents:
                raise guest_error('java/lang/NoSuchMethodException',str(args[1]))
            target = vm.parents[target]
        return Widget('Ljava/lang/reflect/Method;',args[1],fields={'key':(target,args[1],'V',wanted)})
    if owner=='Ljava/lang/Class;' and isinstance(obj,str) and name in ('getConstructor','getDeclaredConstructor',
                                                                     'getConstructors','getDeclaredConstructors','newInstance'):
        constructors = [key for key in vm.code if key[0]==obj and key[1]=='<init>']
        def constructor(key):
            return Widget(CONSTRUCTOR,obj,fields={'key':key})
        if name in ('getConstructors','getDeclaredConstructors'):
            if obj not in vm.guest_owners:
                return NotImplemented  # The platform's constructor list is not modelled.
            return [constructor(key) for key in constructors]
        wanted = tuple(args[1]) if len(args)>1 and isinstance(args[1],list) else ()
        key = obj,'<init>','V',wanted
        if obj in vm.guest_owners and key not in vm.code:
            raise guest_error('java/lang/NoSuchMethodException',obj[1:-1].replace('/','.')+'.<init>'+str(list(wanted)))
        if name=='newInstance':
            return construct(vm,key,[],depth)
        return constructor(key)
    if owner==CONSTRUCTOR and isinstance(obj,Widget) and 'key' in obj.fields:
        key = obj.fields['key']
        if name=='newInstance':
            given = args[1] if len(args)>1 and isinstance(args[1],list) else []
            if len(given)!=len(key[3]):
                raise guest_error('java/lang/IllegalArgumentException','Wrong number of arguments')
            return construct(vm,key,given,depth)
        if name in ('getParameterTypes','getGenericParameterTypes'):
            return list(key[3])
        if name=='getParameterCount':
            return len(key[3])
        if name=='getDeclaringClass':
            return key[0]
        if name=='getName':
            return key[0][1:-1].replace('/','.')
        if name in ('setAccessible','isAccessible','getModifiers'):
            return None if name=='setAccessible' else 0 if name=='isAccessible' else 1
    if owner=='Ljava/lang/Class;' and name in ('getDeclaredField','getField') and isinstance(obj,str) and obj in vm.guest_owners:
        return Widget('Ljava/lang/reflect/Field;',args[1],fields={'cls':obj,'fname':args[1]})
    if owner=='Ljava/lang/reflect/Field;' and isinstance(obj,Widget) and 'fname' in obj.fields:
        cls,fname = obj.fields['cls'],obj.fields['fname']
        if name in ('setAccessible',):
            return
        if name=='getName':
            return fname
        target = args[1] if len(args)>1 else 0
        if isinstance(target,Widget):
            key = field_key(vm,target,cls,fname)
            store = target.fields
        else:
            vm.initialize(cls,depth+1)
            key = next((k for k in vm.statics if k[0]==cls and k[1]==fname),None)
            if key is None:
                key = next((tuple(ref) for image in vm.images for ref in image.field_refs.values()
                            if ref[0]==cls and ref[1]==fname),(cls,fname,'Ljava/lang/Object;'))
            store = vm.statics
        if name.startswith('get'):
            return store.get(key,0)
        if name.startswith('set'):
            store[key] = args[2]
            return
    if owner=='Ljava/lang/reflect/Method;' and isinstance(obj,Widget) and 'key' in obj.fields:
        if name=='invoke':
            key = obj.fields['key']
            given = args[2] if len(args)>2 and isinstance(args[2],list) else []
            receiver = [args[1]] if args[1] or key not in vm.code else []
            return vm.invoke(key,[*receiver,*given],depth+1,bool(receiver))
        if name=='getName':
            return obj.text
        if name in ('setAccessible','isAccessible'):
            return 0 if name=='isAccessible' else None
    return NotImplemented


def bind(vm,args,depth):
    from .android_device import control
    from .android_dispatch import override
    intent,connection = args[1],args[2]
    target = intent.fields.get('target') if isinstance(intent,Widget) else None
    if not isinstance(target,str) or not vm.is_kind(target,SERVICE):
        return 0  # No other app's service exists in the session.
    component = control(vm,target,intent,True,depth,command=False)
    active = vm.application.fields['services'].get(target)
    if active is None or not isinstance(connection,Widget):
        return 0
    binder = override(vm,active,'onBind','Landroid/os/IBinder;',('Landroid/content/Intent;',),[intent],depth,0)
    if binder:
        override(vm,connection,'onServiceConnected','V',('Landroid/content/ComponentName;','Landroid/os/IBinder;'),
                 [component,binder],depth)
    return 1


def styled_attributes(args):
    """obtainStyledAttributes: each requested attribute's value from the view's XML, when it sets one.
    Theme and default-style values are not modelled, so an attribute the XML leaves out reads as unset."""
    ids = next((value for value in args if isinstance(value,list)),[])
    attributes = next((v.fields.get('attrs',{}) for v in args if isinstance(v,Widget) and v.kind=='AttributeSet'),{})
    return Widget('ResourceArray',fields={'ids':ids,'entries':[attributes.get(ident) for ident in ids]})


def typed_array(vm,obj,name,args):
    entries = obj.fields.get('entries',[])
    if name=='length':
        return len(entries)
    if name=='recycle':
        return
    if name in ('getIndexCount','getIndex'):
        present = [i for i,entry in enumerate(entries) if entry is not None]  # Only attributes that have a value.
        if name=='getIndexCount':
            return len(present)
        return present[args[1]] if 0<=args[1]<len(present) else 0
    index = args[1] if len(args)>1 else -1
    default = args[2] if len(args)>2 else 0
    if name in ('hasValue','hasValueOrEmpty'):
        return int(isinstance(index,int) and 0<=index<len(entries) and entries[index] is not None)
    if not isinstance(index,int) or not 0<=index<len(entries) or entries[index] is None:
        return default  # An unset attribute: null for getString and getText, the default otherwise.
    dtype,value = entries[index]
    if name=='getResourceId':
        return value if dtype==1 else default
    if name in ('getString','getText','getNonResourceString'):
        return value if dtype==3 else vm.text(value) if dtype==1 else str(value)
    if name in ('getDimension','getDimensionPixelSize','getDimensionPixelOffset','getLayoutDimension') and dtype==5:
        from .resources import complex_value, UNITS
        pixels = complex_value(value)*UNITS.get(value&15,1.0)
        if name=='getDimension':
            return pixels
        return int(pixels+0.5) if name!='getDimensionPixelOffset' else int(pixels)
    if name in ('getInt','getInteger','getColor','getBoolean','getDimensionPixelSize','getDimensionPixelOffset'):
        if dtype==1:
            value = vm.text(value)
        return value if isinstance(value,int) else default
    if name in ('getFloat','getDimension'):
        return float(value) if isinstance(value,(int,float)) else default
    if name=='getDrawable':
        if dtype==1:
            from .android_bitmaps import drawable_for
            return drawable_for(vm,value)
        return Widget('ColorDrawable',fields={'color':value}) if 28<=dtype<=31 else 0
    if name in ('hasValue','peekValue'):
        return 1 if name=='hasValue' else 0
    return NotImplemented


def open_database(vm,path,create=True):
    from . import android_sqlite
    return android_sqlite.open_store(vm,path,create)[0]


def tabs(vm,idx,args,depth):
    """TabHost: a row of tab buttons above the content of the current tab."""
    owner,name,result,params = idx
    obj = args[0] if args else None
    if name=='getTabHost' and vm.is_kind(owner,'Landroid/app/Activity;'):
        host = obj.fields.get('tabHost')
        if host is None:
            host = obj.fields['tabHost'] = vm.ids.get(0x01020012) or Widget('TabHost')
            host.kind = 'TabHost'
            if vm.root is None or not vm.root.children and vm.root is not host:
                vm.root = host
        return host
    if name=='getTabWidget' and vm.is_kind(owner,'Landroid/app/Activity;'):
        return tabs(vm,(owner,'getTabHost',result,()),args[:1],depth).fields.setdefault('strip',Widget('TabWidget'))
    if not isinstance(obj,Widget):
        return NotImplemented
    if obj.kind=='TabSpec':
        if name=='setIndicator':
            label = next((vm.text(v) for v in args[1:] if isinstance(v,(str,int)) and v),'')
            if isinstance(args[1],Widget):
                label = args[1].text or next((c.text for c in args[1].children if c.text),'')
            obj.fields['label'] = label
            return obj
        if name=='setContent':
            obj.fields['content'] = args[1]
            return obj
        if name=='getTag':
            return obj.text
        return NotImplemented
    if obj.kind!='TabHost':
        return NotImplemented
    state = obj.fields
    specs = state.setdefault('tabs',[])
    if name=='setup':
        return
    if name=='newTabSpec':
        return Widget('TabSpec',args[1])
    if name=='addTab':
        if len(specs)>=16:
            raise ValueError('Too many guest tabs')
        specs.append(args[1])
        if len(specs)==1:
            show_tab(vm,obj,0,depth)
        else:
            draw_tabs(vm,obj)
        return
    if name in ('setCurrentTab','setCurrentTabByTag'):
        index = args[1] if name=='setCurrentTab' else next((i for i,s in enumerate(specs) if s.text==args[1]),-1)
        if 0<=index<len(specs):
            show_tab(vm,obj,index,depth)
        return
    if name in ('getCurrentTab','getCurrentTabTag'):
        index = state.get('current',-1)
        return index if name=='getCurrentTab' else specs[index].text if 0<=index<len(specs) else 0
    if name=='getTabWidget':
        return state.setdefault('strip',Widget('TabWidget'))
    if name=='getTabContentView':
        return state.setdefault('content',Widget('FrameLayout'))
    if name=='getCurrentView':
        return state.get('shown',0)
    if name=='clearAllTabs':
        specs.clear()
        obj.children.clear()
        return
    if name=='setOnTabChangedListener':
        state['listener'] = args[1]
        return
    return NotImplemented


def tab_content(vm,host,spec,depth):
    content = spec.fields.get('content')
    if 'view' in spec.fields:
        return spec.fields['view']
    view = 0
    if isinstance(content,int):
        view = vm.ids.get(content,0)
    elif isinstance(content,Widget) and content.kind=='Landroid/content/Intent;':
        # A tab that embeds another activity of the app shows that activity's own screen.
        target = content.fields.get('target')
        if (target,'onCreate') in vm.names:
            saved = vm.root,vm.ids,vm.activity,vm.intent
            vm.ids,vm.intent,vm.root = {},content,Widget('View')
            try:
                vm.launch(target,depth+1)
                view = vm.root
                spec.fields['activity'] = vm.activity
            finally:
                vm.root,vm.ids,vm.activity,vm.intent = saved
    elif isinstance(content,Widget):
        from .android_dispatch import override
        view = override(vm,content,'createTabContent','Landroid/view/View;',('Ljava/lang/String;',),[spec.text],depth,0)
    spec.fields['view'] = view
    return view


def draw_tabs(vm,host):
    state = host.fields
    specs = state.get('tabs',[])
    strip = Widget('TableRow')
    for index,spec in enumerate(specs):
        label = spec.fields.get('label') or spec.text or 'Tab '+str(index+1)
        strip.children.append(Widget('Button',('• ' if index==state.get('current') else '')+label,handler=True,
                                     fields={'tabHost':host,'tabIndex':index}))
    shown = state.get('shown')
    host.children[:] = [strip,*([shown] if isinstance(shown,Widget) else [])]


def show_tab(vm,host,index,depth):
    state = host.fields
    spec = state['tabs'][index]
    state['current'] = index
    state['shown'] = tab_content(vm,host,spec,depth)
    if isinstance(state['shown'],Widget):
        state['shown'].visible = True
    draw_tabs(vm,host)
    listener = state.get('listener')
    if isinstance(listener,Widget):
        from .android_dispatch import override
        override(vm,listener,'onTabChanged','V',('Ljava/lang/String;',),[spec.text],depth)


def animator(vm,idx,args,depth):
    """Animations jump to their end state: the session shows the settled frame, not the motion."""
    from .android_dispatch import override
    owner,name,result,params = idx
    obj = args[0] if args else None
    if name in ('ofFloat','ofInt','ofArgb','ofObject','ofPropertyValuesHolder'):
        values = next((v for v in reversed(args) if isinstance(v,list)),[])
        return Widget(owner,fields={'values':values,'target':obj if name!='ofInt' or isinstance(obj,Widget) else 0})
    if not isinstance(obj,Widget):
        return NotImplemented
    state = obj.fields
    if name=='<init>':
        return
    if name in ('setFloatValues','setIntValues','setObjectValues'):
        state['values'] = args[1]
        return
    if name=='getAnimatedValue':
        values = state.get('values') or [0]
        return values[-1]
    if name=='getAnimatedFraction':
        return 1.0
    if name=='start':
        state['running'] = False
        for listener in state.get(('listeners','addListener'),[]):
            override(vm,listener,'onAnimationStart','V',('Landroid/animation/Animator;',),[obj],depth)
        for listener in state.get(('listeners','addUpdateListener'),[]):
            override(vm,listener,'onAnimationUpdate','V',('Landroid/animation/ValueAnimator;',),[obj],depth)
        for listener in state.get(('listeners','addListener'),[]):
            override(vm,listener,'onAnimationEnd','V',('Landroid/animation/Animator;',),[obj],depth)
        return
    if name in ('addListener','addUpdateListener','addPauseListener'):
        state.setdefault(('listeners',name),[]).append(args[1])
        return
    if name in ('removeAllListeners','removeAllUpdateListeners','removeListener','removeUpdateListener'):
        state.pop(('listeners','addUpdateListener' if 'Update' in name else 'addListener'),None)
        return
    if name in ('isRunning','isStarted','isPaused'):
        return 0
    if name in ('cancel','end','pause','resume','reverse','setupStartValues','setupEndValues'):
        return
    if name.startswith('set') and params:
        state[name] = args[1]
        return obj if result!='V' else None
    if name.startswith('get') and not params:
        return state.get('set'+name[3:],0)
    return NotImplemented


STREAMS = ('Ljava/util/stream/Stream;','Ljava/util/stream/IntStream;','Ljava/util/stream/LongStream;',
           'Ljava/util/stream/DoubleStream;','Ljava/util/stream/BaseStream;')
FUNCTIONAL = {'apply','applyAsInt','applyAsLong','applyAsDouble','test','accept','get','getAsInt','compare','run','call'}


def functional(vm,fn,values,depth):
    """Call the single abstract method of a guest lambda or functional object."""
    from .android_dispatch import override
    if not isinstance(fn,Widget):
        raise guest_error('java/lang/NullPointerException','Null function')
    cache = vm.__dict__.setdefault('_functional',{})
    key = cache.get((fn.kind,len(values)))
    if key is None:
        owner = fn.kind
        for _ in range(32):
            key = next((k for k in vm.code if k[0]==owner and k[1] in FUNCTIONAL and len(k[3])==len(values)
                        and 'Ljava/lang/Object;' in (k[2],*k[3]) or k[0]==owner and k[1] in FUNCTIONAL and len(k[3])==len(values)),None)
            if key or owner not in vm.parents:
                break
            owner = vm.parents[owner]
        if key is None:
            raise ValueError('Unsupported Java functional object '+fn.kind)
        cache[fn.kind,len(values)] = key
    vm.initialize(key[0],depth+1)
    return vm.execute(key,[fn,*values],depth+1)


def stream_values(obj):
    from .java import array_value
    if isinstance(obj,list):
        return list(obj)
    if isinstance(obj,Widget):
        if obj.kind=='Stream':
            return list(obj.fields['items'])
        if obj.children:
            return [array_value(c) for c in obj.children]
        return [key for key in obj.fields if not isinstance(key,tuple)]
    return []


def stream(vm,idx,args,depth):
    owner,name,result,params = idx
    obj = args[0] if args else None
    make = lambda items: Widget('Stream',fields={'items':items})
    if name in ('stream','parallelStream') and (owner.startswith('Ljava/util/') and owner not in STREAMS or owner=='Ljava/util/Arrays;'):
        values = stream_values(obj)
        if owner=='Ljava/util/Arrays;' and len(args)==3:
            values = values[args[1]:args[2]]
        return make(values)
    if owner in STREAMS and name in ('of','empty','range','rangeClosed','iterate','generate','concat'):
        if name=='of':
            return make(list(obj) if len(args)==1 and isinstance(obj,list) else list(args))
        if name=='empty':
            return make([])
        if name in ('range','rangeClosed'):
            stop = args[-1]+(1 if name=='rangeClosed' else 0)
            if stop-args[0]>1<<16:
                raise ValueError('Java stream exceeds size limit')
            return make(list(range(args[0],stop)))
        if name=='concat':
            return make(stream_values(args[0])+stream_values(args[1]))
        return NotImplemented
    if owner=='Ljava/util/stream/Collectors;':
        return Widget('Collector',name,fields={'args':args})
    if owner=='Ljava/util/Optional;' or owner=='Ljava/util/OptionalInt;' or owner=='Ljava/util/OptionalLong;' or owner=='Ljava/util/OptionalDouble;':
        return optional(vm,owner,name,args,depth)
    if not (isinstance(obj,Widget) and obj.kind=='Stream'):
        return NotImplemented
    items = obj.fields['items']
    call = lambda fn,*values: functional(vm,fn,list(values),depth)
    if name in ('map','mapToInt','mapToLong','mapToDouble','mapToObj','flatMap'):
        mapped = [call(args[1],item) for item in items]
        if name=='flatMap':
            mapped = [value for inner in mapped for value in stream_values(inner)]
        return make(mapped)
    if name in ('boxed','sequential','parallel','unordered','onClose','asLongStream','asDoubleStream'):
        return make([float(v) for v in items] if name=='asDoubleStream' else items)
    if name=='filter':
        return make([item for item in items if call(args[1],item)])
    if name=='peek':
        for item in items:
            call(args[1],item)
        return obj
    if name=='distinct':
        seen,out = [],[]
        for item in items:
            if item not in seen:
                seen.append(item)
                out.append(item)
        return make(out)
    if name=='sorted':
        values = list(items)
        if len(args)>1:
            comparator_sort(vm,values,args[1],depth)
        else:
            values.sort(key=lambda v: v.text if isinstance(v,Widget) else v)
        return make(values)
    if name in ('limit','skip'):
        return make(items[:args[1]] if name=='limit' else items[args[1]:])
    if name in ('forEach','forEachOrdered'):
        for item in items:
            call(args[1],item)
        return
    if name=='count':
        return len(items)
    if name in ('anyMatch','allMatch','noneMatch'):
        hits = [bool(call(args[1],item)) for item in items]
        return int(any(hits) if name=='anyMatch' else all(hits) if name=='allMatch' else not any(hits))
    if name in ('findFirst','findAny'):
        return Widget('Ljava/util/Optional;',fields={'value':items[0]} if items else {})
    if name in ('sum','average'):
        total = sum(items)
        if name=='sum':
            return total
        return Widget('Ljava/util/OptionalDouble;',fields={'value':total/len(items)} if items else {})
    if name in ('max','min'):
        values = list(items)
        if len(args)>1:
            comparator_sort(vm,values,args[1],depth)
            pick = values[-1 if name=='max' else 0] if values else None
        else:
            pick = (max if name=='max' else min)(values) if values else None
        return Widget('Ljava/util/Optional;',fields={} if pick is None else {'value':pick})
    if name=='reduce':
        if len(args)==2:
            if not items:
                return Widget('Ljava/util/Optional;')
            acc = items[0]
            for item in items[1:]:
                acc = call(args[1],acc,item)
            return Widget('Ljava/util/Optional;',fields={'value':acc})
        acc = args[1]
        for item in items:
            acc = call(args[2],acc,item)
        return acc
    if name in ('toArray','toList'):
        from .java import array_item
        return list(items) if name=='toArray' else Widget('Ljava/util/List;',children=[array_item(v) for v in items])
    if name=='collect' and isinstance(args[1],Widget) and args[1].kind=='Collector':
        from .java import array_item
        kind,rest = args[1].text,args[1].fields['args']
        if kind in ('toList','toUnmodifiableList','toCollection'):
            return Widget('Ljava/util/ArrayList;',children=[array_item(v) for v in items])
        if kind in ('toSet','toUnmodifiableSet'):
            return Widget('Ljava/util/HashSet;',fields=dict.fromkeys(items,True))
        if kind=='joining':
            text = (rest[0] if rest else '').join(v.text if isinstance(v,Widget) else str(v) for v in items)
            return (rest[1] if len(rest)>1 else '')+text+(rest[2] if len(rest)>2 else '')
        if kind=='counting':
            return len(items)
        if kind in ('toMap','groupingBy'):
            table = Widget('Ljava/util/HashMap;')
            for item in items:
                key = call(rest[0],item)
                if kind=='toMap':
                    table.fields[key] = call(rest[1],item)
                else:
                    table.fields.setdefault(key,Widget('Ljava/util/ArrayList;')).children.append(array_item(item))
            return table
        raise ValueError('Unsupported Java collector '+kind)
    if name in ('close','iterator'):
        return items[::-1] if name=='iterator' else None
    return NotImplemented


def optional(vm,owner,name,args,depth):
    obj = args[0] if args else None
    if name in ('of','ofNullable','empty'):
        value = obj if name!='empty' else None
        if name=='of' and value in (0,None):
            raise guest_error('java/lang/NullPointerException','Optional.of null')
        return Widget(owner,fields={} if value in (0,None) else {'value':value})
    if not isinstance(obj,Widget):
        return NotImplemented
    present = 'value' in obj.fields
    value = obj.fields.get('value',0)
    if name in ('isPresent','isEmpty'):
        return int(present if name=='isPresent' else not present)
    if name in ('get','getAsInt','getAsLong','getAsDouble','orElseThrow'):
        if not present:
            if name=='orElseThrow' and len(args)>1:
                raise guest_error('java/util/NoSuchElementException','No value present')
            raise guest_error('java/util/NoSuchElementException','No value present')
        return value
    if name=='orElse':
        return value if present else args[1]
    if name=='orElseGet':
        return value if present else functional(vm,args[1],[],depth)
    if name=='ifPresent':
        if present:
            functional(vm,args[1],[value],depth)
        return
    if name in ('map','filter','flatMap'):
        if not present:
            return obj
        out = functional(vm,args[1],[value],depth)
        if name=='filter':
            return obj if out else Widget(owner)
        if name=='flatMap':
            return out
        return Widget(owner,fields={} if out in (0,None) else {'value':out})
    return NotImplemented


def comparator_sort(vm,values,comparator,depth):
    from functools import cmp_to_key
    from .android_dispatch import override
    from .java import array_value
    if len(values)>4096:
        raise ValueError('Java collection exceeds size limit')
    def compare(a,b):
        return override(vm,comparator,'compare','I',('Ljava/lang/Object;','Ljava/lang/Object;'),
                        [array_value(a) if isinstance(a,Widget) else a,array_value(b) if isinstance(b,Widget) else b],depth,0)
    values.sort(key=cmp_to_key(compare))


def thread_local(vm,obj,name,args,depth):
    from .android_dispatch import override
    state = obj.fields
    if name=='withInitial':
        return Widget('Ljava/lang/ThreadLocal;',fields={'supplier':obj})
    if name=='<init>':
        return
    if name=='get':
        if 'value' not in state:
            supplier = state.get('supplier')
            state['value'] = (override(vm,supplier,'get','Ljava/lang/Object;',(),[],depth,0) if supplier
                              else override(vm,obj,'initialValue','Ljava/lang/Object;',(),[],depth,0))
        return state['value']
    if name=='set':
        state['value'] = args[1]
        return
    if name=='remove':
        state.pop('value',None)
        return
    return NotImplemented


LOCAL_DATE_LIMITS = {'MAX':365241780471,'MIN':-365243219162}  # Epoch days of +999999999-12-31 and -999999999-01-01.


def local_epoch_day(value):
    from datetime import date
    if value in LOCAL_DATE_LIMITS:
        return LOCAL_DATE_LIMITS[value]
    return (value.fields['day']-date(1970,1,1)).days


def local_date(owner,obj,name,args):
    from datetime import date, timedelta
    if name=='now':
        from datetime import datetime, timezone
        return Widget(owner,fields={'day':datetime.now(timezone.utc).date()})
    if name=='of':
        try:
            return Widget(owner,fields={'day':date(args[0],args[1] if isinstance(args[1],int) else 1,args[2])})
        except ValueError:
            raise guest_error('java/time/DateTimeException','Invalid date') from None
    if name=='ofEpochDay':
        return Widget(owner,fields={'day':date(1970,1,1)+timedelta(days=args[0])})
    if obj in ('MAX','MIN') and name in ('toEpochDay','getYear','isAfter','isBefore','isEqual','compareTo','equals'):
        # LocalDate.MAX/MIN lie outside Python's calendar (years +-999999999); compare by epoch day.
        epoch = LOCAL_DATE_LIMITS[obj]
        if name=='toEpochDay':
            return epoch
        if name=='getYear':
            return 999999999 if obj=='MAX' else -999999999
        other = local_epoch_day(args[1])
        return {'isAfter':int(epoch>other),'isBefore':int(epoch<other),'isEqual':int(epoch==other),
                'equals':int(epoch==other),'compareTo':(epoch>other)-(epoch<other)}[name]
    if obj=='EPOCH':
        obj = Widget(owner,fields={'day':date(1970,1,1)})
    if not isinstance(obj,Widget) or 'day' not in obj.fields:
        return NotImplemented
    day = obj.fields['day']
    if name in ('isAfter','isBefore','isEqual') and args[1] in ('MAX','MIN'):
        mine,other = (day-date(1970,1,1)).days,LOCAL_DATE_LIMITS[args[1]]
        return {'isAfter':int(mine>other),'isBefore':int(mine<other),'isEqual':0}[name]
    if name=='format' and isinstance(args[1],Widget) and args[1].kind=='DateTimeFormatter':
        from .java_dates import date_time_formatter
        return date_time_formatter('format',[args[1],obj])
    answers = {'getYear':day.year,'getMonthValue':day.month,'getDayOfMonth':day.day,'getDayOfYear':day.timetuple().tm_yday,
               'toEpochDay':(day-date(1970,1,1)).days,'toString':day.isoformat(),'lengthOfMonth':__import__('calendar').monthrange(day.year,day.month)[1],
               'isLeapYear':int(__import__('calendar').isleap(day.year))}
    if name in answers:
        return answers[name]
    if name=='getDayOfWeek':
        names = ('MONDAY','TUESDAY','WEDNESDAY','THURSDAY','FRIDAY','SATURDAY','SUNDAY')
        return Widget('Ljava/time/DayOfWeek;',names[day.weekday()],fields={'ordinal':day.weekday()})
    steps = {'plusDays':1,'minusDays':-1,'plusWeeks':7,'minusWeeks':-7}
    if name in steps:
        return Widget(owner,fields={'day':day+timedelta(days=steps[name]*args[1])})
    if name in ('plusMonths','minusMonths','plusYears','minusYears'):
        months = args[1]*(12 if 'Years' in name else 1)*(1 if name.startswith('plus') else -1)
        year,month = divmod(day.month-1+months,12)
        year += day.year
        import calendar
        return Widget(owner,fields={'day':day.replace(year=year,month=month+1,day=min(day.day,calendar.monthrange(year,month+1)[1]))})
    if name in ('isBefore','isAfter','isEqual','equals','compareTo'):
        other = args[1].fields.get('day') if isinstance(args[1],Widget) else None
        if other is None:
            return 0
        return {'isBefore':int(day<other),'isAfter':int(day>other),'isEqual':int(day==other),'equals':int(day==other),
                'compareTo':(day>other)-(day<other)}[name]
    if name in ('withDayOfMonth','withMonth','withYear'):
        try:
            return Widget(owner,fields={'day':day.replace(**{{'withDayOfMonth':'day','withMonth':'month','withYear':'year'}[name]:args[1]})})
        except ValueError:
            raise guest_error('java/time/DateTimeException','Invalid date') from None
    return NotImplemented


def decimal_format(vm,obj,name,args):
    from .java_more import number_format
    if name in ('<init>','applyPattern'):
        pattern = args[1] if len(args)>1 and isinstance(args[1],str) else '#,##0.###'
        main = pattern.split(';')[0]
        whole,_,fraction = main.partition('.')
        digits = fraction.rstrip('%‰¤\'')
        obj.fields.update(style='percent' if '%' in main else 'number',group=int(',' in whole),
                          min=digits.count('0'),max=sum(digits.count(c) for c in '0#'),
                          int=max(1,whole.count('0')),prefix=whole.split('#')[0].split('0')[0].replace(',','') if whole[:1] not in '#0,' else '')
        return
    if name in ('setDecimalFormatSymbols','setRoundingMode','setParseBigDecimal','setPositivePrefix','setNegativePrefix',
                'setPositiveSuffix','setDecimalSeparatorAlwaysShown','setMultiplier','setGroupingSize'):
        return
    if name=='toPattern':
        return '#,##0.'+'0'*obj.fields.get('min',0) if obj.fields.get('group') else '0.'+'0'*obj.fields.get('min',0)
    obj.kind = 'Ljava/text/NumberFormat;'
    try:
        value = number_format('Ljava/text/NumberFormat;',obj,name,args)
    finally:
        obj.kind = 'Ljava/text/DecimalFormat;'
    if isinstance(value,str) and obj.fields.get('prefix'):
        value = obj.fields['prefix']+value
    return value


def invoke(vm,idx,args,depth):
    owner,name,result,params = idx
    obj = args[0] if args else None
    kind = obj.kind if isinstance(obj,Widget) else None
    if owner=='Ljava/util/Collections;' and name=='sort' and len(args)==2 and args[1] and isinstance(obj,Widget):
        comparator_sort(vm,obj.children,args[1],depth)
        return
    if name=='sort' and owner in ('Ljava/util/List;','Ljava/util/ArrayList;') and len(args)==2 and isinstance(obj,Widget):
        if args[1]:
            comparator_sort(vm,obj.children,args[1],depth)
        else:
            from .java import invoke as java_invoke
            java_invoke('Ljava/util/Collections;','sort',[obj])
        return
    if owner=='Ljava/util/Arrays;' and name=='sort' and len(args)==2 and args[1] and isinstance(obj,list):
        comparator_sort(vm,obj,args[1],depth)
        return
    if owner=='Ljava/lang/ThreadLocal;' and (isinstance(obj,Widget) or name=='withInitial'):
        value = thread_local(vm,obj,name,args,depth)
        if value is not NotImplemented:
            return value
    if owner=='Ljava/time/LocalDate;':
        value = local_date(owner,obj,name,args)
        if value is not NotImplemented:
            return value
    if owner=='Ljava/text/DecimalFormat;' and isinstance(obj,Widget):
        return decimal_format(vm,obj,name,args)
    if owner=='Ljava/lang/StringBuffer;':
        return vm.invoke(('Ljava/lang/StringBuilder;',name,result.replace('StringBuffer','StringBuilder'),params),args,depth)
    if owner=='Ljava/io/StringReader;' and name=='<init>':
        obj.fields['text'] = args[1] if isinstance(args[1],str) else ''
        return
    if owner=='Ljava/io/BufferedInputStream;' and name=='<init>' and isinstance(args[1],Widget) and args[1].kind=='InputStream':
        obj.kind = 'InputStream'
        obj.fields.update(args[1].fields)
        return
    if owner=='Ljava/util/concurrent/atomic/AtomicReferenceArray;' and isinstance(obj,Widget):
        cells = obj.fields.setdefault('cells',[])
        if name=='<init>':
            size = args[1] if isinstance(args[1],int) else len(args[1])
            if not 0<=size<=1<<16:
                raise ValueError('Unsupported guest array length')
            cells[:] = [0]*size if isinstance(args[1],int) else list(args[1])
            return
        if name=='length':
            return len(cells)
        if not 0<=args[1]<len(cells):
            raise guest_error('java/lang/IndexOutOfBoundsException','index '+str(args[1]))
        if name in ('get','getAcquire','getPlain','getVolatile'):
            return cells[args[1]]
        if name in ('set','lazySet','setRelease','setPlain'):
            cells[args[1]] = args[2]
            return
        if name in ('compareAndSet','weakCompareAndSet'):
            same = cells[args[1]] is args[2] or (not isinstance(args[2],Widget) and cells[args[1]]==args[2])
            if same:
                cells[args[1]] = args[3]
            return int(same)
        if name=='getAndSet':
            cells[args[1]],old = args[2],cells[args[1]]
            return old
    if owner=='Ljava/lang/reflect/Array;' and name=='newInstance':
        dims = [args[1]] if isinstance(args[1],int) else args[1] if isinstance(args[1],list) else []
        if not 1<=len(dims)<=255 or not all(isinstance(d,int) for d in dims):
            raise guest_error('java/lang/IllegalArgumentException','Invalid array dimensions')
        if any(d<0 for d in dims):
            raise guest_error('java/lang/NegativeArraySizeException',str(min(dims)))
        cells = 0
        width = 1
        for d in dims:
            width *= d
            cells += width
        # The same allowance as the new-array instruction: one array up to 1<<20, each step 1<<22 in all.
        vm.heap = getattr(vm,'heap',0)+cells
        if max(dims)>1<<20 or vm.heap>1<<22:
            raise ValueError('Unsupported guest array length')
        def build(level):
            return [0]*dims[level] if level==len(dims)-1 else [build(level+1) for _ in range(dims[level])]
        return build(0)
    if owner=='Ljava/lang/Class;' and isinstance(obj,str) and name in ('getCanonicalName','getTypeName'):
        return obj[1:-1].replace('/','.').replace('$','.') if obj.startswith('L') else obj
    if owner in UPDATERS:
        return updater(vm,idx,args)
    if owner==UNSAFE:
        return unsafe(vm,idx,args)
    if owner=='Ljava/lang/Class;' and name in ('getDeclaredField','getField') and obj==UNSAFE and args[1]=='theUnsafe':
        return Widget('Ljava/lang/reflect/Field;','theUnsafe',fields={'unsafeField':True})
    if owner=='Ljava/lang/reflect/Field;' and isinstance(obj,Widget) and obj.fields.get('unsafeField'):
        if name=='setAccessible':
            return None
        if name=='get':
            return unsafe(vm,(UNSAFE,'theUnsafe',UNSAFE,()),[])
    if name in ('stream','parallelStream') or owner in STREAMS or owner.startswith(('Ljava/util/stream/','Ljava/util/Optional')) or kind=='Stream':
        value = stream(vm,idx,args,depth)
        if value is not NotImplemented:
            return value
    value = reflect(vm,idx,args,depth)
    if value is not NotImplemented:
        return value
    if owner=='Ljava/lang/Enum;' and name=='valueOf' and isinstance(obj,str):
        vm.initialize(obj,depth+1)
        for key,item in vm.statics.items():
            if key[0]==obj and key[1]==args[1] and isinstance(item,Widget):
                return item
        found = next((item for key,item in vm.statics.items() if key[0]==obj and isinstance(item,Widget)
                      and item.text==args[1] and 'ordinal' in item.fields),None)
        if found is None:
            raise guest_error('java/lang/IllegalArgumentException','No enum constant '+str(args[1]))
        return found
    if name in ('getTabHost','getTabWidget') or kind in ('TabHost','TabSpec'):
        value = tabs(vm,idx,args,depth)
        if value is not NotImplemented:
            return value
    if owner=='Landroid/graphics/Paint;' and isinstance(obj,Widget) and name in ('ascent','descent','getFontMetrics',
                                                                                 'getFontMetricsInt','getTextBounds','getFontSpacing'):
        size = obj.fields.get('setTextSize',12.0)
        if name in ('ascent','descent','getFontSpacing'):
            return {'ascent':-0.928*size,'descent':0.244*size,'getFontSpacing':1.172*size}[name]
        if name=='getTextBounds':
            text = args[1] if isinstance(args[1],str) else ''.join(chr(c) for c in args[1])
            width = (args[3]-args[2])*size*0.55
            target = args[4]
            if isinstance(target,Widget):
                for side,value in (('left',0),('top',round(-0.72*size)),('right',round(width)),('bottom',0)):
                    target.fields['Landroid/graphics/Rect;',side,'I'] = value
            return
        integer = name.endswith('Int')
        cls = 'Landroid/graphics/Paint$FontMetrics'+('Int;' if integer else ';')
        metrics = {'ascent':-0.928*size,'descent':0.244*size,'top':-1.056*size,'bottom':0.271*size,'leading':0.0}
        target = args[1] if len(args)>1 and isinstance(args[1],Widget) else Widget(cls)
        for key,value in metrics.items():
            target.fields[cls,key,'I' if integer else 'F'] = round(value) if integer else value
        return target if len(args)==1 else (round(metrics['descent']-metrics['ascent']) if integer else metrics['descent']-metrics['ascent'])
    if name in ('invalidateSelf','scheduleSelf','unscheduleSelf','invalidateDrawable','scheduleDrawable','unscheduleDrawable',
                'jumpToCurrentState','setCallback') and isinstance(obj,Widget):
        return
    if owner=='Landroid/util/AttributeSet;' and isinstance(obj,Widget) and obj.kind=='AttributeSet':
        value = attribute_set_call(obj,name,args)
        if value is not NotImplemented:
            return value
    if owner in ('Landroid/content/res/XmlResourceParser;','Lorg/xmlpull/v1/XmlPullParser;','Landroid/util/AttributeSet;') \
            and isinstance(obj,Widget) and 'events' in obj.fields:
        from . import android_xml
        value = android_xml.invoke(vm,name,params,args)
        if value is not NotImplemented:
            return value
    if owner=='Landroid/content/res/AssetManager;' and name in ('getCookieName','openXmlResourceParser'):
        from . import android_xml
        return android_xml.assets(vm,name,args)
    if owner=='Landroid/content/res/Resources;' and name in ('getXml','getLayout','getAnimation'):
        from . import android_xml
        return android_xml.parser(vm.read,vm.read('resources.arsc'),args[1])
    if owner=='Landroid/content/Intent;' and name=='getComponent' and isinstance(obj,Widget):
        target = obj.fields.get('target')
        if not target:
            return 0
        package = vm.package if hasattr(vm,'package') else ''
        return Widget('Landroid/content/ComponentName;',fields={'package':package,'class':target[1:-1].replace('/','.')})
    if owner=='Landroid/content/ComponentName;' and isinstance(obj,Widget) and 'class' in obj.fields:
        if name in ('getClassName','getShortClassName'):
            return obj.fields['class']
        if name=='getPackageName':
            return obj.fields['package']
        if name=='flattenToString':
            return obj.fields['package']+'/'+obj.fields['class']
    if owner=='Ljava/util/Collections;' and name=='newSetFromMap':
        return Widget('Ljava/util/HashSet;')
    if owner=='Landroid/content/pm/PackageManager;' and name in ('getInstalledPackages','getInstalledApplications'):
        # The session's phone holds this app alone, and an app always sees its own package.
        from .android_services import package_info
        own = package_info(vm,'PackageInfo' if name=='getInstalledPackages' else 'ApplicationInfo')
        return Widget('Ljava/util/List;',children=[own])
    if name=='updateConfiguration' and owner=='Landroid/content/res/Resources;':
        config = args[1]
        if isinstance(config,Widget):
            locale = next((value for key,value in config.fields.items()
                           if isinstance(key,tuple) and key[1]=='locale'),0)
            text = locale.text if isinstance(locale,Widget) else locale
            if text not in (0,None,'','US') and not str(text).lower().startswith('en'):
                raise ValueError('Unsupported Android locale change')  # Resources resolve in English only.
            if config is not vm.config:
                vm.config.fields.update(config.fields)
        return None
    if owner=='Landroid/content/res/Configuration;' and name=='getLocales':
        return Widget('Landroid/os/LocaleList;')
    if owner=='Landroid/os/LocaleList;':
        if name in ('get','getFirstMatch'):
            return Widget('Ljava/util/Locale;','en_US')
        if name=='size':
            return 1
        if name=='isEmpty':
            return 0
        if name in ('toLanguageTags','toString'):
            return 'en-US'
        if name=='getDefault':
            return Widget('Landroid/os/LocaleList;')
    if owner=='Ljava/nio/charset/Charset;':
        canonical = {'utf-8':'UTF-8','utf8':'UTF-8','us-ascii':'US-ASCII','ascii':'US-ASCII','iso-8859-1':'ISO-8859-1',
                     'latin1':'ISO-8859-1','utf-16':'UTF-16','utf-16le':'UTF-16LE','utf-16be':'UTF-16BE'}
        if name=='availableCharsets':
            # A sorted map of the charsets forName accepts, by canonical name.
            names = sorted(set(canonical.values()),key=str.lower)
            return Widget('Ljava/util/TreeMap;',fields={n:Widget('Ljava/nio/charset/Charset;',n) for n in names})
        if name=='isSupported':
            return int(str(obj).lower() in canonical)
        if name=='forName':
            name_ = canonical.get(str(obj).lower())
            if name_ is None:
                raise guest_error('java/nio/charset/UnsupportedCharsetException',str(obj))
            return Widget('Ljava/nio/charset/Charset;',name_)
        if name=='defaultCharset':
            return Widget('Ljava/nio/charset/Charset;','UTF-8')
        if name in ('name','displayName','toString') and isinstance(obj,Widget):
            return obj.text
    if owner=='Ljava/util/EnumSet;' and name in ('allOf','of','range','copyOf','complementOf'):
        def constants(cls):
            vm.initialize(cls,depth+1)
            key = next((k for k in vm.code if k[0]==cls and k[1]=='values' and not k[3]),None)
            if key is None:
                raise ValueError('Unsupported EnumSet class '+str(cls))
            return list(vm.execute(key,[],depth+1))
        if name=='allOf':
            values = constants(obj)
        elif name=='of':
            values = list(args[0]) if len(args)==1 and isinstance(args[0],list) else [*args[:-1],*args[-1]] \
                if params and params[-1].startswith('[') else list(args)
        elif name=='range':
            every = constants(obj.kind)
            values = [v for v in every if obj.fields['ordinal']<=v.fields['ordinal']<=args[1].fields['ordinal']]
        else:
            from .java import items
            source = items(obj)
            if name=='complementOf':
                if not source:
                    raise ValueError('Unsupported EnumSet.complementOf of an empty set')
                values = [v for v in constants(source[0].kind) if v not in source]
            else:
                values = source
        return Widget('Ljava/util/EnumSet;',fields=dict.fromkeys(values,True))
    if owner=='Landroid/app/ProgressDialog;' and name=='show':
        if len(args)==1 and isinstance(obj,Widget):
            dialog = obj  # dialog.show() on one the app built: its title and message are already set.
            dialog.children = dialog.children or [Widget('ProgressBar')]
        else:
            # ProgressDialog.show(context, title, message, ...): a dialog with a spinner and no buttons.
            fields = {'setTitle':args[1] or '','setMessage':args[2] if len(args)>2 else ''}
            dialog = Widget('Landroid/app/ProgressDialog;',children=[Widget('ProgressBar')],fields=fields)
        vm.custom_ui = True
        vm.dialog = dialog
        vm.back = vm.back_stack
        return dialog if len(args)>1 else None
    if owner=='Landroid/animation/ValueAnimator;' and name=='areAnimatorsEnabled':
        return 1
    if owner=='Landroid/webkit/WebView;' and name=='getContext':
        return vm.activity
    if owner=='Landroid/content/pm/PackageManager;' and name=='getPermissionInfo':
        from .android_services import DANGEROUS
        info = Widget('Landroid/content/pm/PermissionInfo;',args[1])
        level = 1 if args[1] in DANGEROUS else 0
        info.fields[('Landroid/content/pm/PermissionInfo;','protectionLevel','I')] = level
        info.fields[('Landroid/content/pm/PackageItemInfo;','name','Ljava/lang/String;')] = args[1]
        return info
    if owner=='Landroid/content/pm/PermissionInfo;' and isinstance(obj,Widget):
        if name in ('getProtection','getProtectionFlags'):
            return obj.fields.get(('Landroid/content/pm/PermissionInfo;','protectionLevel','I'),0) if name=='getProtection' else 0
        if name=='loadLabel':
            return obj.text
    if owner=='Ljava/net/URL;' and isinstance(obj,Widget) and obj.text and name in URL_PARTS:
        from urllib.parse import urlsplit
        part = urlsplit(obj.text)
        values = {'getProtocol':part.scheme,'getHost':part.hostname or '','getPort':part.port or -1,
                  'getDefaultPort':{'http':80,'https':443}.get(part.scheme,-1),'getPath':part.path,
                  'getQuery':part.query or 0,'getRef':part.fragment or 0,'getAuthority':part.netloc,
                  'getUserInfo':part.netloc.rpartition('@')[0] if '@' in part.netloc else 0,
                  'getFile':part.path+('?'+part.query if part.query else ''),'toExternalForm':obj.text,'toString':obj.text}
        return values[name]
    if name=='getWindowInsetsController' and isinstance(obj,Widget):
        return Widget('Landroid/view/WindowInsetsController;')
    if owner=='Ljava/net/IDN;' and name in ('toASCII','toUnicode'):
        try:
            return obj.encode('idna').decode('ascii') if name=='toASCII' else obj.encode('ascii').decode('idna')
        except (UnicodeError,ValueError):
            raise guest_error('java/lang/IllegalArgumentException','Invalid domain name') from None
    if owner=='Landroid/os/PowerManager;' and name in ('isInteractive','isScreenOn'):
        return 1
    if owner=='Landroid/os/PowerManager;' and name in ('isPowerSaveMode','isDeviceIdleMode','isIgnoringBatteryOptimizations'):
        return 0
    if owner=='Landroid/view/inputmethod/InputMethodManager;' and name in ('getEnabledInputMethodList','getInputMethodList'):
        return Widget('Ljava/util/List;')
    if owner=='Landroid/graphics/RenderEffect;':
        return Widget('Landroid/graphics/RenderEffect;')
    if name=='setRenderEffect' and isinstance(obj,Widget):
        return
    if name=='listIterator' and owner.startswith('Ljava/util/') and isinstance(obj,(Widget,list)):
        from .java import items
        values = items(obj)
        start = args[1] if len(args)>1 else 0
        if not 0<=start<=len(values):
            raise guest_error('java/lang/IndexOutOfBoundsException','Index: '+str(start))
        return Widget('Ljava/util/ListIterator;',fields={'values':values,'cursor':start,'source':obj})
    if owner=='Landroid/app/AppOpsManager;' and name in ('checkOpNoThrow','unsafeCheckOpNoThrow','checkOp',
                                                         'unsafeCheckOp','noteOpNoThrow','unsafeCheckOpRaw'):
        return 1  # MODE_IGNORED: special app-op access is not granted in the session.
    if owner=='Landroid/os/Handler;' and name=='getLooper':
        from .android_handler import main_looper
        return obj.fields.get('looper') or main_looper(vm) if isinstance(obj,Widget) else main_looper(vm)
    if owner=='Ljava/net/InetSocketAddress;' and isinstance(obj,Widget):
        if name=='<init>':
            host = args[1] if isinstance(args[1],str) else 'localhost' if len(args)>2 else '0.0.0.0'
            port = args[-1]
            if not 0<=port<=65535:
                raise guest_error('java/lang/IllegalArgumentException','port out of range:'+str(port))
            obj.fields.update(host=host,port=port)
            obj.text = host+':'+str(port)
            return
        if name in ('getHostName','getHostString'):
            return obj.fields['host']
        if name=='getPort':
            return obj.fields['port']
        if name=='isUnresolved':
            return 1  # The session has no DNS.
        if name=='getAddress':
            return 0
        if name=='toString':
            return obj.text
    if owner=='Ljava/net/InetSocketAddress;' and name=='createUnresolved':
        return Widget('Ljava/net/InetSocketAddress;',obj+':'+str(args[1]),fields={'host':obj,'port':args[1]})
    if name in ('listIterator','iterator') and isinstance(obj,Widget) and obj.kind=='Ljava/util/ListIterator;':
        return obj
    if isinstance(obj,Widget) and obj.kind=='Ljava/util/ListIterator;':
        values,cursor = obj.fields['values'],obj.fields['cursor']
        if name=='hasNext':
            return int(cursor<len(values))
        if name=='hasPrevious':
            return int(cursor>0)
        if name in ('nextIndex','previousIndex'):
            return cursor if name=='nextIndex' else cursor-1
        if name in ('next','previous'):
            index = cursor if name=='next' else cursor-1
            if not 0<=index<len(values):
                raise guest_error('java/util/NoSuchElementException')
            obj.fields['cursor'] = index+1 if name=='next' else index
            obj.fields['last'] = index
            return values[index]
        source = obj.fields['source']
        last = obj.fields.get('last',-1)
        if name in ('remove','set'):
            if last<0:
                raise guest_error('java/lang/IllegalStateException')
            if name=='remove':
                del values[last]
                if isinstance(source,Widget) and source.children:
                    del source.children[last]
                elif isinstance(source,list):
                    del source[last]
                obj.fields['cursor'] = last
                obj.fields['last'] = -1
            else:
                from .java import array_item
                values[last] = args[1]
                if isinstance(source,Widget):
                    source.children[last] = array_item(args[1])
                else:
                    source[last] = args[1]
            return
        if name=='add':
            from .java import array_item
            values.insert(cursor,args[1])
            if isinstance(source,Widget):
                source.children.insert(cursor,array_item(args[1]))
            else:
                source.insert(cursor,args[1])
            obj.fields['cursor'] = cursor+1
            obj.fields['last'] = -1
            return
    if isinstance(obj,Widget) and obj.kind=='Landroid/app/ProgressDialog;':
        if name in ('dismiss','cancel','hide'):
            if vm.dialog is obj:
                vm.dialog = None
            return
        if name in ('setMessage','setTitle'):
            obj.fields[name] = args[1]
            return
        if name in ('setProgress','setMax','setIndeterminate','setCancelable','setCanceledOnTouchOutside','setProgressStyle'):
            return
        if name=='isShowing':
            return int(vm.dialog is obj)
    if owner=='Ljava/util/BitSet;':
        return bitset(obj,name,params,args)
    if owner=='Ljava/lang/Thread;' and isinstance(obj,Widget) and name in THREAD_FIELDS:
        field,default = THREAD_FIELDS[name]
        if name.startswith(('set','interrupt')):
            obj.fields[field] = args[1] if len(args)>1 else 1
            return
        return obj.fields.get(field,obj.text or 'Thread-0' if field=='name' else default)
    if owner in MAP_OWNERS and isinstance(obj,Widget) and name in MAP_DEFAULTS and not obj.children:
        table = obj.fields
        present = lambda key: key in table and table[key] not in (0,None)
        if name=='getOrDefault':
            return table[args[1]] if args[1] in table else args[2]
        if name=='putIfAbsent':
            if present(args[1]):
                return table[args[1]]
            table[args[1]] = args[2]
            return 0
        if name=='computeIfAbsent':
            if present(args[1]):
                return table[args[1]]
            value = functional(vm,args[2],[args[1]],depth)
            if value not in (0,None):
                table[args[1]] = value
            return value
        if name in ('computeIfPresent','compute'):
            if name=='computeIfPresent' and not present(args[1]):
                return 0
            value = functional(vm,args[2],[args[1],table.get(args[1],0)],depth)
            if value in (0,None):
                table.pop(args[1],None)
            else:
                table[args[1]] = value
            return value
        if name=='merge':
            value = args[2] if not present(args[1]) else functional(vm,args[3],[table[args[1]],args[2]],depth)
            if value in (0,None):
                table.pop(args[1],None)
            else:
                table[args[1]] = value
            return value
        if name=='replace':
            if len(args)==4:
                if table.get(args[1])==args[2]:
                    table[args[1]] = args[3]
                    return 1
                return 0
            if args[1] in table:
                previous,table[args[1]] = table[args[1]],args[2]
                return previous
            return 0
        if name=='remove' and len(args)==3:
            if args[1] in table and table[args[1]]==args[2]:
                del table[args[1]]
                return 1
            return 0
        if name=='forEach':
            for key,value in list(table.items()):
                functional(vm,args[1],[key,value],depth)
            return
        if name=='replaceAll':
            for key in list(table):
                table[key] = functional(vm,args[1],[key,table[key]],depth)
            return
        if name in ('isEmpty','containsValue','putAll'):
            if name=='isEmpty':
                return int(not table)
            if name=='containsValue':
                return int(args[1] in table.values())
            table.update(args[1].fields)
            return
    if owner=='Ljava/util/Collections;' and name in ('singleton','emptySet','emptyList','emptyMap','singletonMap',
                                                       'emptyIterator','emptySortedSet','emptyNavigableMap'):
        from .java import array_item
        if name=='singleton':
            return Widget('Ljava/util/HashSet;',fields={obj:True})
        if name=='singletonMap':
            return Widget('Ljava/util/HashMap;',fields={obj:args[1]})
        if name in ('emptySet','emptySortedSet'):
            return Widget('Ljava/util/HashSet;')
        if name in ('emptyMap','emptyNavigableMap'):
            return Widget('Ljava/util/HashMap;')
        if name=='emptyIterator':
            return []
        return Widget('Ljava/util/List;')
    if owner=='Ljava/util/concurrent/locks/LockSupport;' and name in ('park','parkNanos','parkUntil','unpark'):
        return  # Threads are time-sliced, so a park simply yields.
    if owner=='Ljava/lang/Thread;' and name=='interrupted':
        return 0
    if owner=='Ljava/lang/Thread;' and name=='isAlive' and isinstance(obj,Widget):
        return int(any(entry[1] is obj.fields.get('task') for entry in vm.pending))
    if name=='getComponentName' and isinstance(obj,Widget) and vm.is_kind(obj.kind,'Landroid/app/Activity;'):
        from .android_services import manifest_identity
        return Widget('Landroid/content/ComponentName;',
                      fields={'package':manifest_identity(vm)['package'],'class':obj.kind[1:-1].replace('/','.')})
    if owner=='Landroid/view/Gravity;' and name=='getAbsoluteGravity':
        gravity = obj
        # Left-to-right layout: START is LEFT and END is RIGHT.
        if gravity & 0x00800003==0x00800003:
            gravity = gravity & ~0x00800003 | 0x03
        if gravity & 0x00800005==0x00800005:
            gravity = gravity & ~0x00800005 | 0x05
        return gravity
    if name=='getSplashScreen':
        return Widget('Landroid/window/SplashScreen;')
    if owner=='Landroid/window/SplashScreen;':
        return None if name.startswith(('set','clear')) else NotImplemented
    if name=='getContext' and isinstance(obj,Widget) and vm.is_kind(owner,'Landroid/view/View;'):
        return vm.activity
    if name in ('startAnimation','cancelLongPress','cancelPendingInputEvents') and isinstance(obj,Widget):
        return
    if name in ('offsetTopAndBottom','offsetLeftAndRight') and isinstance(obj,Widget):
        return
    if name=='hasOnClickListeners' and isinstance(obj,Widget):
        return int(bool(obj.handler))
    if name in ('focusableViewAvailable','requestChildFocus','clearChildFocus') and isinstance(obj,Widget):
        return  # Focus moves only with a keyboard, which the session does not have.
    if name in ('bringToFront','setLinksClickable','setTextIsSelectable') and isinstance(obj,Widget):
        return
    if name=='getLinksClickable' and isinstance(obj,Widget):
        return 1
    if name in GEOMETRY and not params and isinstance(obj,Widget) and is_view(vm,owner):
        # Before a layout pass every view sits at the origin.
        stored = obj.fields.get('set'+name[3:])
        return stored if stored is not None else (0.0 if name in FLOAT_GEOMETRY else 0)
    if name=='getMovementMethod' and isinstance(obj,Widget):
        return obj.fields.get('setMovementMethod',0)
    if owner=='Ljava/lang/Appendable;' and isinstance(obj,Widget) and obj.kind in ('Ljava/lang/StringBuilder;','Ljava/lang/StringBuffer;'):
        return vm.invoke(('Ljava/lang/StringBuilder;',name,'Ljava/lang/StringBuilder;',params),args,depth)
    if owner=='Landroid/content/pm/PackageManager;' and name in ('resolveActivity','resolveService'):
        from .android_resolve import query
        intent,flags = (args[1] if len(args)>1 else None),(args[2] if len(args)>2 and isinstance(args[2],int) else 0)
        if name=='resolveService':
            found = query(vm,'queryIntentServices',intent,flags)
            return found[0] if found else 0
        from .android_resolve import resolve_activity
        return resolve_activity(vm,intent,flags)

    if owner=='Landroid/webkit/WebView;' and name=='getWebViewClassLoader':
        return Widget('Ljava/lang/ClassLoader;')
    if name in ('getLineCount','getLineHeight') and isinstance(obj,Widget):
        return max(1,len(obj.text.splitlines())) if name=='getLineCount' else 29
    if name in ('addViewInLayout','attachViewToParent') and isinstance(obj,Widget) and isinstance(args[1],Widget):
        obj.children.append(args[1])
        return 1 if result=='Z' else None
    if owner=='Landroid/net/ConnectivityManager;' and name in ('getNetworkCapabilities','getActiveNetwork','getLinkProperties',
                                                              'getBoundNetworkForProcess','getNetworkInfo','getActiveNetworkInfo'):
        return 0  # The session has no network.
    if owner=='Landroid/net/ConnectivityManager;' and name=='getAllNetworks':
        return []
    if owner=='Landroid/view/Window;' and name=='peekDecorView':
        return vm.root if isinstance(vm.root,Widget) else 0
    if owner=='Landroid/accounts/AccountManager;' and name=='newChooseAccountIntent':
        return Widget('Landroid/content/Intent;',fields={'action':'android.accounts.action.CHOOSE_ACCOUNT'})
    if owner=='Landroid/webkit/WebView;' and name in ('clearCache','clearHistory','clearFormData','clearMatches','clearSslPreferences',
                                                     'pauseTimers','resumeTimers','setInitialScale','freeMemory'):
        return
    if owner=='Landroid/telephony/TelephonyManager;' and name in ('listen','registerTelephonyCallback','unregisterTelephonyCallback'):
        return
    if owner=='Landroid/view/ViewConfiguration;' and name=='getScrollFriction':
        return 0.015
    if owner in ('Ljava/text/NumberFormat;','Ljava/text/DecimalFormat;') and kind=='Ljava/text/DecimalFormat;':
        return decimal_format(vm,obj,name,args)
    if name=='getExpandableListView' and vm.is_kind(owner,'Landroid/app/Activity;'):
        from .android_compat import list_activity
        return list_activity(vm,'getListView',args)
    if name in ('getIntrinsicWidth','getIntrinsicHeight','getMinimumWidth','getMinimumHeight') and isinstance(obj,Widget):
        if obj.kind in ('ColorDrawable','Landroid/graphics/drawable/ColorDrawable;','GradientDrawable','Landroid/graphics/drawable/GradientDrawable;'):
            return -1 if name.startswith('getIntrinsic') else 0
        return obj.fields.get('width' if 'Width' in name else 'height',48)
    if owner=='Landroid/graphics/drawable/StateListDrawable;' and isinstance(obj,Widget):
        value = state_list(obj,name,args)
        if value is not NotImplemented:
            return value
    if owner=='Landroid/os/Handler;' and name in ('createAsync','getMain'):
        return Widget('Landroid/os/Handler;')
    if owner in ('Landroid/animation/ValueAnimator;','Landroid/animation/ObjectAnimator;','Landroid/animation/AnimatorSet;') or kind in (
            'Landroid/animation/ValueAnimator;','Landroid/animation/ObjectAnimator;'):
        value = animator(vm,idx,args,depth)
        if value is not NotImplemented:
            return value
    if owner=='Ljava/time/temporal/TemporalAdjusters;':
        return Widget('TemporalAdjuster',name,fields={'day':obj})
    if owner=='Ljava/time/LocalDate;' and name=='with' and isinstance(obj,Widget) and isinstance(args[1],Widget) and args[1].kind=='TemporalAdjuster':
        from datetime import timedelta
        import calendar
        day,rule,target = obj.fields['day'],args[1].text,args[1].fields.get('day')
        wanted = target.fields.get('ordinal',0) if isinstance(target,Widget) else 0
        shift = (wanted-day.weekday())%7
        result_day = {'nextOrSame':day+timedelta(days=shift),'next':day+timedelta(days=shift or 7),
                      'previousOrSame':day-timedelta(days=(day.weekday()-wanted)%7),
                      'previous':day-timedelta(days=(day.weekday()-wanted)%7 or 7),
                      'firstDayOfMonth':day.replace(day=1),
                      'lastDayOfMonth':day.replace(day=calendar.monthrange(day.year,day.month)[1]),
                      'firstDayOfYear':day.replace(month=1,day=1),'lastDayOfYear':day.replace(month=12,day=31)}.get(rule)
        if result_day is None:
            raise ValueError('Unsupported Java temporal adjuster '+rule)
        return Widget(obj.kind,fields={'day':result_day})
    if owner=='Landroid/media/AudioTrack;' and isinstance(obj,Widget) and name in ('getSampleRate','getPlayState','getState',
                                                                                   'getChannelCount','getAudioFormat'):
        return obj.fields.get(name,{'getSampleRate':44100,'getPlayState':1,'getState':1,'getChannelCount':1,'getAudioFormat':2}[name])
    if name in ('cancelPendingInputEvents','dispatchWindowVisibilityChanged','requestApplyInsets','setSystemGestureExclusionRects'):
        return
    if owner=='Landroid/view/WindowInsets$Type;' and name in INSET_TYPES:
        return INSET_TYPES[name]
    if owner=='Landroid/net/ConnectivityManager;' and name=='from':
        return Widget(owner)
    if owner in ('Landroid/graphics/Rect;','Landroid/graphics/RectF;') and isinstance(obj,Widget):
        value = rect(owner,obj,name,args)
        if value is not NotImplemented:
            return value
    if owner in ('Landroid/os/Bundle;','Landroid/os/BaseBundle;','Landroid/os/PersistableBundle;') and isinstance(obj,(dict,Widget)):
        value = bundle(obj,name,args)
        if value is not NotImplemented:
            return value
    if owner=='Landroid/graphics/Paint;' and isinstance(obj,Widget):
        stored = 'set'+name[3 if name.startswith('get') else 2:]
        if name in PAINT_DEFAULTS:
            return obj.fields.get(stored,PAINT_DEFAULTS[name])
        if name=='measureText':
            text = args[1] if isinstance(args[1],str) else ''.join(chr(c) for c in args[1]) if isinstance(args[1],list) else ''
            if len(args)>3:
                text = text[args[2]:args[3]] if isinstance(args[1],str) else text[args[2]:args[2]+args[3]]
            return len(text)*obj.fields.get('setTextSize',12.0)*0.55
    if owner=='Landroid/graphics/Bitmap;' and name in ('createBitmap','createScaledBitmap','copy'):
        size = [v for v in args if isinstance(v,int) and not isinstance(v,bool)][:2] if name=='createBitmap' else args[1:3] if name=='createScaledBitmap' else []
        source = obj if isinstance(obj,Widget) and name!='createBitmap' else None
        fields = dict(source.fields) if source else {}
        if len(size)==2:
            fields.update(width=size[0],height=size[1])
        return Widget('Bitmap',fields=fields)
    if kind=='Bitmap' or owner=='Landroid/graphics/Bitmap;' and isinstance(obj,Widget):
        if name in ('getWidth','getHeight'):
            return obj.fields.get('width' if name=='getWidth' else 'height',1)
        if name in ('recycle','eraseColor','setPixel','setPixels','setHasAlpha','prepareToDraw','setDensity'):
            return
        if name in ('isRecycled','hasAlpha','isMutable'):
            return int(name=='isMutable')
        if name=='getPixel':
            return 0
    if name in SCROLLS and isinstance(obj,Widget):
        return 1 if result=='Z' else None
    if owner=='Landroid/app/ActivityManager;' and name in ('isLowRamDevice','isUserAMonkey','isRunningInTestHarness'):
        return 0
    if owner=='Landroid/accounts/AccountManager;':
        if name=='get':
            return Widget(owner)
        if name.startswith('getAccounts'):
            return []
    if name in ('post','postDelayed','postOnAnimation','postOnAnimationDelayed') and isinstance(obj,Widget) and (
            is_view(vm,owner)):
        if len(vm.pending)>=128:
            raise ValueError('Too many guest callbacks')
        vm.advance = vm.drain
        delay = args[2] if name.endswith('Delayed') and len(args)>2 else 0
        vm.pending.append((vm.clock+max(0,delay),args[1],False))
        return 1 if result=='Z' else None
    if owner=='Landroid/text/format/DateFormat;' and name in ('getTimeFormat','getDateFormat','getMediumDateFormat','getLongDateFormat'):
        return Widget('Ljava/text/SimpleDateFormat;',fields={'pattern':{'getTimeFormat':'%I:%M %p','getDateFormat':'%m/%d/%Y',
                      'getMediumDateFormat':'%b %d, %Y','getLongDateFormat':'%B %d, %Y'}[name]})
    if owner=='Ljava/lang/Class;' and name=='isInstance' and isinstance(obj,str):
        value = args[1]
        kind_of = 'Ljava/lang/String;' if isinstance(value,str) else value.kind if isinstance(value,Widget) else None
        return int(kind_of is not None and (kind_of==obj or vm.is_kind(kind_of,obj) or obj=='Ljava/lang/Object;'))
    if name=='createPreferenceScreen':
        return Widget('Landroid/preference/PreferenceScreen;',fields={'type':'PreferenceScreen'})
    if name=='setPreferenceScreen' and isinstance(args[1] if len(args)>1 else None,Widget):
        from .android_preferences import _render
        vm.activity.fields['prefScreen'] = args[1]
        _render(vm)
        return
    if owner in INERT or kind in INERT or owner.startswith(INERT_PREFIXES):
        if name in ('getDefaultAlgorithm','getDefaultType','getAlgorithm'):
            return 'PKIX'
        if result=='V' or name=='<init>':
            return
        if result=='Ljava/util/List;':
            return Widget('Ljava/util/List;')
        if result.startswith('['):
            return []
        if result.startswith('L') and result!='Ljava/lang/String;':
            return obj if isinstance(obj,Widget) and vm.is_kind(obj.kind,result) and name.startswith('set') else Widget(result)
        return '' if result=='Ljava/lang/String;' else 0
    if owner=='Landroid/graphics/Canvas;' and name.startswith(('draw','clip','save','restore','translate','scale','rotate','concat','set')):
        return 0 if result in ('I','Z') else None  # Offscreen drawing has no presented output.
    if name=='draw' and isinstance(obj,Widget) and owner.startswith('Landroid/graphics/drawable/') and len(args)==2:
        return None  # A drawable drawn into an offscreen canvas: no presented output, as above.
    if vm.is_kind(owner,'Landroid/widget/ArrayAdapter;') and name=='addAll' and isinstance(obj,Widget):
        from .java import array_item, array_value
        source = args[1] if len(args)>1 else []
        items = source if isinstance(source,list) else [array_value(c) for c in source.children] if isinstance(source,Widget) else []
        obj.fields.setdefault('items',Widget('ListView')).children.extend(array_item(v) for v in items)
        return
    if name in ('getSelectedItemPosition','getSelectedItemId') and isinstance(obj,Widget):
        return obj.fields.get('selection',0)
    if name=='getSelectedItem' and isinstance(obj,Widget):
        from .java import array_value
        items = obj.fields.get('items',obj)
        rows = items.children if isinstance(items,Widget) else []
        index = obj.fields.get('selection',0)
        return array_value(rows[index]) if 0<=index<len(rows) else 0
    if owner=='Landroid/provider/DocumentsContract;' and name.startswith('build') and args and isinstance(args[0],str):
        parts = [str(part.text if isinstance(part,Widget) else part) for part in args[1:]]
        kind_path = {'buildRootsUri':'root','buildRootUri':'root','buildDocumentUri':'document',
                     'buildTreeDocumentUri':'tree','buildChildDocumentsUri':'document',
                     'buildRecentDocumentsUri':'root','buildSearchDocumentsUri':'root'}.get(name)
        if kind_path:
            return Widget('Uri','/'.join(['content:/',args[0],kind_path,*parts[:1]]))
    if owner=='Landroid/net/Uri;' and name=='fromFile':
        return Widget('Uri','file://'+(obj.text if isinstance(obj,Widget) and obj.text else '/guest-cache'))
    if owner=='Landroid/net/ConnectivityManager;' and name in ('bindProcessToNetwork','requestNetwork','registerNetworkCallback',
                                                             'registerDefaultNetworkCallback','unregisterNetworkCallback','reportNetworkConnectivity'):
        return 0 if result=='Z' else None
    if owner=='Landroid/hardware/Camera;' and name=='getNumberOfCameras':
        return 0
    if owner=='Landroid/media/AudioRecord;' and name=='getMinBufferSize':
        return -2  # ERROR_BAD_VALUE: the session has no audio input.
    if name in ('invalidateOptionsMenu','startManagingCursor','stopManagingCursor','supportInvalidateOptionsMenu',
                'overridePendingTransition','setProgressBarIndeterminateVisibility','unbindService','reportFullyDrawn'):
        return
    if kind=='ActionBar' and name=='getThemedContext':
        return vm.activity
    if owner=='Landroid/view/Window;' and name in ('getInsetsController','getWindowInsetsController'):
        return obj.fields.setdefault('insets',Widget('Landroid/view/WindowInsetsController;'))
    if owner=='Landroid/webkit/WebSettings;' and name=='getTextZoom':
        return obj.fields.get('setTextZoom',100)
    if name=='bindService' and len(args)>2:
        return bind(vm,args,depth)
    if owner=='Landroid/database/sqlite/SQLiteDatabase;' and name in ('openDatabase','openOrCreateDatabase') and not isinstance(obj,Widget) or (
            owner=='Landroid/database/sqlite/SQLiteDatabase;' and name in ('openDatabase','openOrCreateDatabase') and obj.kind=='Ljava/io/File;'):
        flags = next((value for value in reversed(args[1:]) if isinstance(value,int)),0)
        create = name=='openOrCreateDatabase' or bool(flags&0x10000000)
        return open_database(vm,obj,create)
    if name=='openOrCreateDatabase' and len(args)>1 and isinstance(args[1],str):
        return open_database(vm,args[1])
    if name in ('deleteDatabase','getDatabasePath') and len(args)>1 and isinstance(args[1],str):
        from .android_sqlite import store_key
        if name=='deleteDatabase':
            return int(vm.application.fields.get('databases',{}).pop(store_key(args[1]),None) is not None)
        from .android_services import data_dir
        return Widget('Ljava/io/File;',data_dir(vm)+'/databases/'+args[1])
    if name=='getPreferenceManager' and isinstance(obj,Widget):
        return obj.fields.setdefault('preferenceManager',Widget('Landroid/preference/PreferenceManager;'))
    if name=='obtainTypedArray' and len(args)>1:
        from . import resources
        return Widget('ResourceArray',fields={'entries':resources.resource(vm.read('resources.arsc'),args[1],typed=True)})
    if kind=='ResourceArray':
        value = typed_array(vm,obj,name,args)
        if value is not NotImplemented:
            return value
    return NotImplemented


# A view at rest is enabled and in a focused window; android.R.attr.state_enabled, state_window_focused.
REST_STATES = frozenset((0x0101009e,0x0101009d))


def state_list(obj, name, args):
    """StateListDrawable: the drawable shown is the first whose state set the view's state satisfies."""
    states = obj.fields.setdefault('states',[])
    if name=='addState':
        states.append((list(args[1]) if isinstance(args[1],list) else [],args[2]))
        return None
    if name=='getStateCount':
        return len(states)
    if name in ('getStateDrawable','getStateSet'):
        index = args[1]
        if not 0<=index<len(states):
            return 0
        return states[index][1] if name=='getStateDrawable' else states[index][0]
    if name=='getCurrent':
        for wanted,drawable in states:
            if all((state in REST_STATES) if state>0 else (-state not in REST_STATES) for state in wanted):
                return drawable
        return 0
    return NotImplemented


ANDROID_ATTRIBUTES = {'id':0x010100d0,'tag':0x010100d1,'name':0x01010003}


def attribute_set_call(obj, name, args):
    """An inflated element's AttributeSet: values the layout gives, by name or by resource ID."""
    attrs,values = obj.fields.get('attrs',{}),obj.fields.get('values',{})
    if name=='getAttributeValue' and len(args)==3:
        label = args[2]
        if label in values:
            return values[label]
        entry = attrs.get(ANDROID_ATTRIBUTES.get(label))
        if entry is None:
            return 0
        dtype,value = entry
        return value if isinstance(value,str) else ('@'+str(value) if dtype==1 else str(value))
    if name=='getIdAttributeResourceValue':
        entry = attrs.get(ANDROID_ATTRIBUTES['id'])
        return entry[1] if entry else args[1]
    if name=='getAttributeCount':
        return len(attrs)+len(values)
    if name in ('getPositionDescription',):
        return 'Binary XML file'
    return NotImplemented
