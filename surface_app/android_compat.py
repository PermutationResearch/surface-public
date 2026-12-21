"""Framework calls found missing by the compatibility laboratory. Guest-local state only."""
import re

from .native import Widget
from . import android_fragments, android_sqlite
from .android_dispatch import override

SERVICE = 'Landroid/app/Service;'
ACTIVITY = 'Landroid/app/Activity;'
APPLICATION = 'Landroid/app/Application;'
ACTIVITIES = {
    'Landroid/app/ListActivity;':ACTIVITY,'Landroid/app/TabActivity;':'Landroid/app/ActivityGroup;',
    'Landroid/app/ActivityGroup;':ACTIVITY,'Landroid/app/ExpandableListActivity;':ACTIVITY,
    'Landroid/accounts/AccountAuthenticatorActivity;':ACTIVITY,
}
FRAMEWORK_PARENTS = {
    **android_fragments.PARENTS,
    APPLICATION:'Landroid/content/ContextWrapper;',SERVICE:'Landroid/content/ContextWrapper;',
    'Landroid/content/ContextWrapper;':'Landroid/content/Context;',
    'Landroid/app/IntentService;':SERVICE,'Landroid/net/VpnService;':SERVICE,
    'Landroid/accessibilityservice/AccessibilityService;':SERVICE,
    'Landroid/service/notification/NotificationListenerService;':SERVICE,
    'Landroid/service/quicksettings/TileService;':SERVICE,'Landroid/app/job/JobService;':SERVICE,
    'Landroid/inputmethodservice/InputMethodService;':SERVICE,'Landroid/service/wallpaper/WallpaperService;':SERVICE,
    'Landroid/service/dreams/DreamService;':SERVICE,'Landroid/nfc/cardemulation/HostApduService;':SERVICE,
    'Landroid/widget/RemoteViewsService;':SERVICE,
}
# Platform widget classes, child to parent, for checked casts.
WIDGET_PARENTS = {
    'Button':'TextView','EditText':'TextView','CheckedTextView':'TextView','Chronometer':'TextView',
    'TextClock':'TextView','DigitalClock':'TextView','AutoCompleteTextView':'EditText',
    'MultiAutoCompleteTextView':'AutoCompleteTextView','CompoundButton':'Button','CheckBox':'CompoundButton',
    'RadioButton':'CompoundButton','Switch':'CompoundButton','ToggleButton':'CompoundButton',
    'ImageButton':'ImageView','ImageView':'View','TextView':'View','ProgressBar':'View','AbsSeekBar':'ProgressBar',
    'SeekBar':'AbsSeekBar','RatingBar':'AbsSeekBar','Space':'View','SurfaceView':'View','TextureView':'View',
    'VideoView':'SurfaceView','ViewStub':'View','AnalogClock':'View',
    'ViewGroup':'View','FrameLayout':'ViewGroup','LinearLayout':'ViewGroup','RelativeLayout':'ViewGroup',
    'GridLayout':'ViewGroup','AbsoluteLayout':'ViewGroup','AdapterView':'ViewGroup','AbsListView':'AdapterView',
    'ListView':'AbsListView','GridView':'AbsListView','ExpandableListView':'ListView','AbsSpinner':'AdapterView',
    'Spinner':'AbsSpinner','Gallery':'AbsSpinner','TableLayout':'LinearLayout','TableRow':'LinearLayout',
    'RadioGroup':'LinearLayout','NumberPicker':'LinearLayout','TabWidget':'LinearLayout','ZoomControls':'LinearLayout',
    'SearchView':'LinearLayout','ScrollView':'FrameLayout','HorizontalScrollView':'FrameLayout',
    'TabHost':'FrameLayout','DatePicker':'FrameLayout','TimePicker':'FrameLayout','CalendarView':'FrameLayout',
    'ViewAnimator':'FrameLayout','ViewSwitcher':'ViewAnimator','ViewFlipper':'ViewAnimator',
    'ImageSwitcher':'ViewSwitcher','TextSwitcher':'ViewSwitcher','Toolbar':'ViewGroup','WebView':'AbsoluteLayout',
    'SlidingDrawer':'ViewGroup',
}
# Surface-backed views draw pixels the row layout cannot present, so their tags stay unsupported.
LAYOUT_TAGS = frozenset(WIDGET_PARENTS)-{'ViewGroup','AdapterView','AbsListView','AbsSpinner','AbsSeekBar','CompoundButton',
                                         'SurfaceView','TextureView'}
ACTION_BAR_ID = 0x0102fff0  # Stands in for the platform's internal action_bar view ID.
TEXT_ENTRY = ('EditText','AutoCompleteTextView','MultiAutoCompleteTextView')
BUILD = {'MODEL':'Surface','BRAND':'Surface','DEVICE':'Surface','MANUFACTURER':'Surface','PRODUCT':'Surface',
         'HARDWARE':'surface','BOARD':'surface','ID':'SURFACE','DISPLAY':'SURFACE','TYPE':'user','TAGS':'release-keys',
         'FINGERPRINT':'Surface/Surface/Surface:9/SURFACE/1:user/release-keys','HOST':'localhost','USER':'surface',
         'SERIAL':'unknown','BOOTLOADER':'unknown','RADIO':'unknown','CPU_ABI':'arm64-v8a','CPU_ABI2':'','TIME':0}
VERSION = {'RELEASE':'9','CODENAME':'REL','INCREMENTAL':'1','SECURITY_PATCH':'2019-01-01','BASE_OS':'','PREVIEW_SDK_INT':0}
ACTIVITY_LIFECYCLE = ('onStart','onRestart','onPause','onStop','onDestroy','onPostCreate','onPostResume',
                      'onAttachedToWindow','onDetachedFromWindow','onUserInteraction','onLowMemory')
ACTIVITY_KINDS = {'Landroid/app/Activity;','Landroid/app/Application;','Landroid/app/Service;','Activity','Application'}
COLLECTION = ('Collection','Iterable')
ADAPTER_KINDS = ('Adapter','ListAdapter','SpinnerAdapter','BaseAdapter','Filterable','ThemedSpinnerAdapter')
MODIFIER_BITS = {'isPublic':0x1,'isPrivate':0x2,'isProtected':0x4,'isStatic':0x8,'isFinal':0x10,'isSynchronized':0x20,
                 'isVolatile':0x40,'isTransient':0x80,'isNative':0x100,'isInterface':0x200,'isAbstract':0x400,
                 'isStrict':0x800}
MODIFIER_WORDS = (('public',0x1),('protected',0x4),('private',0x2),('abstract',0x400),('static',0x8),('final',0x10),
                  ('transient',0x80),('volatile',0x40),('synchronized',0x20),('native',0x100),('strictfp',0x800),
                  ('interface',0x200))  # Modifier.toString's order.
JAVA_KINDS = {
    'Ljava/util/ArrayList;':('List','AbstractList',*COLLECTION),'Ljava/util/LinkedList;':('List','Deque','Queue',*COLLECTION),
    'Ljava/util/List;':('ArrayList',*COLLECTION),'Ljava/util/Stack;':('List','Vector',*COLLECTION),
    'Ljava/util/Vector;':('List',*COLLECTION),'Ljava/util/HashSet;':('Set',*COLLECTION),
    'SqlCursor':('Cursor','CrossProcessCursor','AbstractCursor','AbstractWindowedCursor','SQLiteCursor','Closeable',
                 'AutoCloseable'),  # What a SQLiteDatabase query returns.
    'Ljava/util/PriorityQueue;':('Queue','AbstractQueue',*COLLECTION),
    'Ljava/util/concurrent/PriorityBlockingQueue;':('BlockingQueue','Queue','AbstractQueue',*COLLECTION),
    'Ljava/util/LinkedHashSet;':('Set','HashSet',*COLLECTION),'Ljava/util/TreeSet;':('Set','SortedSet',*COLLECTION),
    'Ljava/util/HashMap;':('Map','AbstractMap'),'Ljava/util/LinkedHashMap;':('Map','HashMap'),
    'Ljava/util/TreeMap;':('Map','SortedMap','NavigableMap'),'Ljava/util/concurrent/ConcurrentHashMap;':('Map','ConcurrentMap'),
    'Ljava/util/Hashtable;':('Map','Dictionary'),'Ljava/util/IdentityHashMap;':('Map','AbstractMap'),
    'Ljava/util/concurrent/locks/ReentrantLock;':('Lock','Serializable'),
    'Ljava/util/concurrent/locks/ReentrantReadWriteLock;':('ReadWriteLock','Serializable'),
    'Ljava/util/concurrent/locks/ReentrantReadWriteLock$ReadLock;':('Lock','Serializable'),
    'Ljava/util/concurrent/locks/ReentrantReadWriteLock$WriteLock;':('Lock','Serializable'),
    'Ljava/util/concurrent/FutureTask;':('Future','RunnableFuture','Runnable'),
    'Ljava/lang/StringBuilder;':('Appendable','CharSequence','AbstractStringBuilder'),
    'Ljava/lang/Long;':('Number','Comparable','Serializable'),
    'Ljava/lang/Integer;':('Number','Comparable','Serializable'),
    'Ljava/lang/Double;':('Number','Comparable','Serializable'),
    'ArrayAdapter':ADAPTER_KINDS, 'BaseAdapter':ADAPTER_KINDS, 'SimpleAdapter':ADAPTER_KINDS,
    'CursorAdapter':ADAPTER_KINDS, 'SimpleCursorAdapter':ADAPTER_KINDS,
    'Ljava/lang/StringBuffer;':('Appendable','CharSequence','AbstractStringBuilder'),
}
LISTENER_SUFFIXES = ('Listener','Callback','Callbacks','Observer','Watcher')


def widget_is(actual,expected):
    for _ in range(12):
        if actual==expected:
            return True
        if actual not in WIDGET_PARENTS:
            return False
        actual = WIDGET_PARENTS[actual]
    return False


def cast_allowed(actual,expected):
    """Casts between platform classes whose concrete type the guest does not model."""
    if not isinstance(actual,str):
        return False
    if widget_is(actual,expected):
        return True
    if actual in ('Drawable','ColorDrawable') and expected.endswith('Drawable'):
        return True
    if actual.endswith('Drawable') and expected=='Drawable':
        return True
    from .android_bitmaps import ANIMATED
    if actual in ANIMATED and expected in ('Animatable','Animatable2','Animatable2Compat'):
        return True
    if (actual=='LayoutParams' or actual.endswith('$LayoutParams')) and expected.endswith('LayoutParams'):
        return True
    if actual=='Landroid/app/AlertDialog$Builder;' and expected in ('AlertDialog','Dialog','DialogInterface'):
        return True  # The session's builder is also the dialog that create() and show() return.
    if expected in ('Context','ContextWrapper','ContextThemeWrapper') and (
            actual in ACTIVITY_KINDS or actual.endswith(('Activity;','Application;','Service;'))):
        return True
    return expected in JAVA_KINDS.get(actual,())


PRIMITIVE_TYPES = {'Ljava/lang/'+box+';':code for box,code in (('Integer','I'),('Long','J'),('Boolean','Z'),('Byte','B'),
                   ('Short','S'),('Character','C'),('Float','F'),('Double','D'),('Void','V'))}


def static_field(owner,name):
    if owner=='Landroid/os/Build;' and name in BUILD:
        return BUILD[name]
    if owner=='Landroid/os/Build$VERSION;' and name in VERSION:
        return VERSION[name]
    if owner.startswith(('Landroid/webkit/','Landroid/widget/','Landroid/view/')) and '$' in owner:
        return name  # Nested platform enums compare by identity.
    if owner=='Ljava/io/File;' and name in ('separator','separatorChar','pathSeparator','pathSeparatorChar'):
        return {'separator':'/','separatorChar':47,'pathSeparator':':','pathSeparatorChar':58}[name]
    if owner=='Ljava/math/BigDecimal;' and name in ('ZERO','ONE','TWO','TEN'):
        from decimal import Decimal
        from .java_more import boxed
        return boxed(Decimal({'ZERO':0,'ONE':1,'TWO':2,'TEN':10}[name]))
    if owner=='Ljava/lang/System;' and name in ('out','err'):
        return Widget('Ljava/io/PrintStream;',fields={'console':name})  # Logcat: output is discarded.
    if owner=='Ljava/lang/System;' and name=='in':
        return Widget('InputStream',fields={'data':b'','pos':0})  # Nothing is typed on standard input.
    if name=='TYPE' and owner in PRIMITIVE_TYPES:
        return PRIMITIVE_TYPES[owner]
    if owner.startswith(('Ljava/','Landroid/')) and re.fullmatch(r'[A-Z][A-Z0-9_]*',name):
        # Platform enum constants and singletons. Primitive constants are inlined by the compiler.
        return name
    return NotImplemented


def application_class(vm):
    """The manifest's <application android:name>, when the package defines that class."""
    from struct import unpack_from
    from .resources import chunks, strings
    try:
        data = vm.read('AndroidManifest.xml') if vm.read else b''
    except KeyError:
        return None
    if data[:2]!=bytes((3,0)):
        return None
    _,header,doc = next(chunks(memoryview(data)))
    package = pool = None
    for kind,h,item in chunks(doc,header):
        if kind==1:
            pool = strings(item)
        if kind!=0x102:
            continue
        tag,start,stride,count = unpack_from('<IHHH',item,h+4)
        if count>128 or stride<20:
            raise ValueError('Invalid manifest attribute count')
        attrs = {}
        for i in range(count):
            idx,typ,value = unpack_from('<I7xBI',item,h+start+stride*i+4)
            if typ==3:
                attrs[pool(idx)] = pool(value)
        if pool(tag)=='manifest':
            package = attrs.get('package','')
        elif pool(tag)=='application':
            name = attrs.get('name')
            if not name:
                return None
            if name.startswith('.') or '.' not in name:
                name = package+('' if name.startswith('.') else '.')+name
            return 'L'+name.replace('.','/')+';'
    return None


def start_application(vm):
    owner = application_class(vm)
    if not owner or owner not in vm.parents:
        return
    vm.initialize(owner,0)
    app = vm.application
    app.kind = owner
    if (owner,'<init>','V',()) in vm.code:
        vm.execute((owner,'<init>','V',()),[app],1)
    override(vm,app,'attachBaseContext','V',('Landroid/content/Context;',),[app],1)
    override(vm,app,'onCreate','V',(),[],1)


def async_task(vm,name,args,depth):
    task = args[0]
    if name in ('execute','executeOnExecutor'):
        params = args[-1] if isinstance(args[-1],list) else []
        if task.fields.get('status','PENDING')!='PENDING':
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/IllegalStateException;','Task already executed')
        task.fields['status'] = 'RUNNING'

        def call(method,result,param,values):
            return override(vm,task,method,result,param,values,depth,0 if result!='V' else None)
        call('onPreExecute','V',(),[])

        def finish():
            value = call('doInBackground','Ljava/lang/Object;',('[Ljava/lang/Object;',),[params])
            task.fields.update(result=value,status='FINISHED')
            if task.fields.get('cancelled'):
                call('onCancelled','V',('Ljava/lang/Object;',),[value])
            else:
                call('onPostExecute','V',('Ljava/lang/Object;',),[value])
        if getattr(vm,'launching',0):
            # On a device the background work starts after onCreate returns.
            vm.after_launch.append(finish)
        else:
            finish()
        return task
    if name in ('onPreExecute','onPostExecute','onProgressUpdate','onCancelled','<init>'):
        return
    if name=='publishProgress':
        override(vm,task,'onProgressUpdate','V',('[Ljava/lang/Object;',),[args[1]],depth)
        return
    if name=='cancel':
        done = task.fields.get('status')=='FINISHED'
        task.fields['cancelled'] = not done
        return int(not done)
    if name=='isCancelled':
        return int(task.fields.get('cancelled',False))
    if name=='get':
        return task.fields.get('result',0)
    if name=='getStatus':
        return task.fields.get('status','PENDING')
    return NotImplemented


def list_activity(vm,name,args):
    activity = args[0]
    if name in ('getListView','setListAdapter','getListAdapter'):
        view = vm.ids.get(0x0102000a)
        if not view:
            view = vm.ids[0x0102000a] = Widget('ListView')
            vm.root = view
            vm.custom_ui = True
        view.fields.setdefault('listOwner',activity)  # Row taps reach onListItemClick.
        if name=='getListView':
            return view
        if name=='getListAdapter':
            return view.fields.get('adapter',0)
        view.fields['adapter'] = args[1]
        view.fields['items'] = args[1].fields.get('items',args[1]) if args[1] else Widget('ListView')
        activity.fields['listAdapter'] = args[1]
        return
    return NotImplemented


def uri_matcher(obj,name,args):
    if name=='<init>':
        obj.fields['rules'] = []
        return
    if name=='addURI':
        if len(obj.fields['rules'])>=256:
            raise ValueError('Too many guest URI rules')
        obj.fields['rules'].append((args[1],[part for part in (args[2] or '').split('/') if part],args[3]))
        return
    if name=='match':
        text = getattr(args[1],'text','')
        authority,_,path = text.partition('://')[2].partition('/')
        parts = [part for part in path.split('/') if part]
        for rule,pattern,code in obj.fields['rules']:
            if rule==authority and len(parts)==len(pattern) and all(
                    want=='*' or (want=='#' and have.isdigit()) or want==have for want,have in zip(pattern,parts)):
                return code
        return -1
    return NotImplemented


def uri(obj,name,args):
    from urllib.parse import quote, urlsplit, parse_qs
    if name=='buildUpon':
        return Widget('Landroid/net/Uri$Builder;',obj.text)
    if name=='<init>':
        return
    if name=='build':
        return Widget('Uri',obj.text)
    if name=='toString':
        return obj.text
    text = getattr(obj,'text','')
    if getattr(obj,'kind',None)=='Landroid/net/Uri$Builder;':
        if len(text)>4096:
            raise ValueError('Guest URI exceeds size limit')
        if name=='scheme':
            obj.text = args[1]+':'+text.partition(':')[2]
        elif name in ('authority','encodedAuthority'):
            obj.text = text.partition(':')[0]+'://'+args[1]
        elif name in ('path','encodedPath','appendPath','appendEncodedPath'):
            part = args[1] if 'ncoded' in name else quote(args[1],safe='/' if name=='path' else '')
            base = text if name.startswith('append') else text.partition('://')[0]+'://'+text.partition('://')[2].split('/')[0]
            obj.text = base.rstrip('/')+'/'+part.lstrip('/')
        elif name=='appendQueryParameter':
            obj.text = text+('&' if '?' in text else '?')+quote(str(args[1]),safe='')+'='+quote(str(args[2] or ''),safe='')
        elif name in ('fragment','encodedFragment'):
            obj.text = text.partition('#')[0]+'#'+args[1]
        else:
            return NotImplemented
        return obj
    parts = urlsplit(text)
    if name in ('getHost','getAuthority'):
        return (parts.hostname if name=='getHost' else parts.netloc) or 0
    if name in ('getPath','getEncodedPath'):
        return parts.path or 0
    if name=='getLastPathSegment':
        return parts.path.rstrip('/').rpartition('/')[2] or 0
    if name=='getQueryParameter':
        return parse_qs(parts.query).get(args[1],[0])[0]
    if name=='getQuery':
        return parts.query or 0
    if name=='getFragment':
        return parts.fragment or 0
    if name=='getPort':
        return parts.port or -1
    if name=='getSchemeSpecificPart':
        return text.partition(':')[2]
    return NotImplemented


def sparse(obj,name,args):
    data = obj.fields
    if name=='clear':
        data.clear()
        return
    if name in ('remove','delete'):
        data.pop(args[1],None)
        return
    if name=='indexOfKey':
        return sorted(data).index(args[1]) if args[1] in data else -1
    if name in ('keyAt','valueAt'):
        keys = sorted(data)
        if not 0<=args[1]<len(keys):
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/ArrayIndexOutOfBoundsException;','Sparse array index')
        return keys[args[1]] if name=='keyAt' else data[keys[args[1]]]
    return NotImplemented


def path_bounds(path,rect):
    from .dalvik import as_float
    points = [as_float(v) for _,values in path.fields.get('path',[]) for v in values if isinstance(v,(int,float))]
    xs,ys = points[0::2] or [0.],points[1::2] or [0.]
    owner = 'Landroid/graphics/RectF;'
    for key,value in (('left',min(xs)),('top',min(ys)),('right',max(xs)),('bottom',max(ys))):
        rect.fields[owner,key,'F'] = value


def resource_names(vm):
    if not hasattr(vm,'resource_names'):
        from .resources import names
        vm.resource_names = names(vm.read('resources.arsc'))
    return vm.resource_names


def invoke(vm,idx,args,depth):
    owner,name,result,params = idx
    obj = args[0] if args else None
    kind = getattr(obj,'kind',None)
    value = android_sqlite.invoke(vm,owner,name,args,depth)
    if value is not NotImplemented:
        return value
    value = android_fragments.invoke(vm,owner,name,args,depth)
    if value is not NotImplemented:
        return value
    if isinstance(kind,str) and vm.is_kind(kind,'Landroid/os/AsyncTask;'):
        value = async_task(vm,name,args,depth)
        if value is not NotImplemented:
            return value
    if obj is getattr(vm,'activity',None) and obj is not None:
        value = list_activity(vm,name,args)
        if value is not NotImplemented:
            return value
    if owner in (APPLICATION,'Landroid/content/ContextWrapper;') and name in (
            '<init>','onCreate','attachBaseContext','onTerminate','onLowMemory','onTrimMemory','onConfigurationChanged'):
        return
    if FRAMEWORK_PARENTS.get(owner)==SERVICE and name in ('<init>','onCreate','onDestroy'):
        return
    if name=='findViewById' and args[1]==ACTION_BAR_ID:
        return vm.window.fields.setdefault('toolbar',Widget('Toolbar'))
    if owner=='Ljava/lang/Class;' and name in ('getInterfaces','getGenericInterfaces') and isinstance(obj,str) and (
            obj in vm.parents or obj in vm.interfaces or obj=='Ljava/lang/Object;'):
        return list(vm.interfaces.get(obj,()))  # Only a guest class's own list is known.
    if owner=='Ljava/lang/Class;' and name=='getSuperclass' and isinstance(obj,str):
        return vm.parents.get(obj,0 if obj=='Ljava/lang/Object;' else 'Ljava/lang/Object;')
    if name in ('getMessage','getLocalizedMessage') and isinstance(obj,Widget) and len(args)==1:
        return obj.text or 0
    if name in ('getCause','initCause','addSuppressed','getSuppressed') and isinstance(obj,Widget) and owner.endswith(
            ('Exception;','Error;','Throwable;')):
        if name=='initCause':
            obj.fields['cause'] = args[1]
            return obj
        if name=='addSuppressed':
            if args[1] is obj:
                from .dalvik import GuestException
                raise GuestException('Ljava/lang/IllegalArgumentException;','Self-suppression not permitted')
            obj.fields.setdefault('suppressed',[]).append(args[1])
            return None
        if name=='getSuppressed':
            return list(obj.fields.get('suppressed',()))
        return obj.fields.get('cause',0)
    if owner=='Landroid/net/Uri$Builder;' or (owner=='Landroid/net/Uri;' and name!='parse'):
        value = uri(obj,name,args)
        if value is not NotImplemented:
            return value
    if owner=='Landroid/content/Intent;' and name=='resolveActivity':
        target = obj.fields.get('target')
        return Widget('ComponentName',target[1:-1].replace('/','.')) if (target,'onCreate') in vm.names else 0
    if name in ('forceLayout','fullScroll','shouldShowRequestPermissionRationale','getLayoutTransition') and isinstance(obj,Widget):
        return None if name=='forceLayout' else 0
    if name in ACTIVITY_LIFECYCLE and (owner=='Landroid/app/Activity;' or vm.is_kind(owner,'Landroid/app/Activity;')):
        return  # Platform base implementations.
    if name=='isTaskRoot':
        return int(not vm.stack)
    if name in ('getExternalFilesDirs','getExternalCacheDirs','getExternalMediaDirs'):
        base = 'getExternalCacheDir' if 'Cache' in name else 'getExternalFilesDir'
        return [vm.bridge(owner,base,[obj,0],depth)]
    if name=='finishAndRemoveTask':
        return vm.bridge('Landroid/app/Activity;','finish',args,depth)
    if kind=='ActionBar' and name in ('hide','show','isShowing','getHeight','getCustomView','getTitle','getSubtitle'):
        if name in ('hide','show'):
            obj.fields['showing'] = name=='show'
            return
        return {'isShowing':int(obj.fields.get('showing',True)),'getHeight':56}.get(
            name,obj.fields.get('set'+name[3:],0))
    if kind=='ActionBar' and name=='setCustomView' and isinstance(args[1],int):
        obj.fields[name] = vm.inflate(args[1],depth)
        return
    if owner=='Landroid/graphics/BitmapFactory;' and name.startswith('decode'):
        from . import android_bitmaps
        value = android_bitmaps.invoke(vm,name,args)
        if value is not NotImplemented:
            return value
    if owner=='Landroid/graphics/drawable/Icon;' and name.startswith('createWith'):
        return Widget('Icon')
    if name=='getMainExecutor':
        return Widget('Ljava/util/concurrent/Executor;')
    if owner=='Landroid/os/Looper;' and name=='myLooper':
        from .android_handler import main_looper
        return main_looper(vm)  # Guest code runs on the main thread's looper.
    if owner=='Landroid/os/UserManager;' and name=='isUserUnlocked':
        return 1
    if owner=='Landroid/app/AlarmManager;' and name=='canScheduleExactAlarms':
        return 1
    if owner=='Landroid/app/AlertDialog;' and name=='getButton':
        for child in obj.children:
            if child.kind=='Button' and child.fields.get('which')==args[1]:
                return child
        return 0
    if owner=='Landroid/webkit/WebView;' and name=='setWebContentsDebuggingEnabled':
        return
    if name=='getPaint' and isinstance(obj,Widget):
        return obj.fields.setdefault('paint',Widget('Landroid/graphics/Paint;'))
    if owner=='Landroid/widget/ArrayAdapter;' and name=='createFromResource':
        from .java import array_item
        values = vm.text(args[1])
        if not isinstance(values,list):
            raise ValueError('Expected an Android string array')
        return Widget(owner,fields={'items':Widget('ListView',children=[array_item(v) for v in values])})
    if owner=='Landroid/util/SparseArray;':
        value = sparse(obj,name,args)
        if value is not NotImplemented:
            return value
    if owner=='Landroid/app/KeyguardManager;' and name in ('isKeyguardSecure','isKeyguardLocked','isDeviceSecure','isDeviceLocked'):
        return 0
    if owner=='Landroid/os/ext/SdkExtensions;' and name in ('getExtensionVersion','getAllExtensionVersions'):
        # The session phone is Android 9, which has no SDK extensions.
        return 0 if name=='getExtensionVersion' else Widget('Ljava/util/HashMap;')
    if owner=='Landroid/app/KeyguardManager;' and name=='requestDismissKeyguard':
        callback = args[2] if len(args)>2 else 0
        if isinstance(callback,Widget):
            # The session's screen is never locked, so there is no keyguard to dismiss: onDismissError.
            from .android_dispatch import override
            def answer():
                override(vm,callback,'onDismissError','V',(),[],0)
            if getattr(vm,'launching',0):
                vm.after_launch.append(answer)
            else:
                answer()
        return None
    if owner in ('Landroid/provider/Settings$Global;','Landroid/provider/Settings$System;') and name in ('getString','getInt','getLong','getFloat'):
        if name=='getString':
            return 0
        if len(args)==3:
            return args[2]
        from .dalvik import GuestException
        raise GuestException('Landroid/provider/Settings$SettingNotFoundException;',str(args[1]))
    if name=='openRawResource' and isinstance(args[1],int):
        asset = vm.text(args[1])
        if not isinstance(asset,str) or not asset.startswith('res/'):
            raise ValueError('Expected a raw APK resource')
        return Widget('InputStream',fields={'data':vm.read(asset),'pos':0})
    if owner=='Landroid/os/StrictMode;' and name=='setVmPolicy':
        vm.application.fields['vm_policy'] = obj
        return
    if owner=='Landroid/content/UriMatcher;':
        return uri_matcher(obj,name,args)
    if name=='getClassLoader' and (owner.startswith('Landroid/') or vm.is_kind(owner,'Landroid/content/Context;')):
        return vm.application.fields.setdefault('classLoader',Widget('Ljava/lang/ClassLoader;'))  # The app's loader.
    if owner=='Ljava/net/URLClassLoader;' and name=='<init>' and args[1]==[]:
        # Empty classpaths only. Resolution stays inside the guest DEX and framework.
        obj.fields['parent'] = args[2] if len(args)>2 else vm.application.fields.get('classLoader',0)
        return
    if name=='loadClass' and owner.endswith('ClassLoader;') and isinstance(obj,Widget) and len(args)>1 \
            and isinstance(args[1],str):
        owner,name,obj = 'Ljava/lang/Class;','forName',args[1]  # Same lookup as Class.forName.
    if owner=='Ljava/lang/reflect/Modifier;' and name in MODIFIER_BITS:
        return int(bool(obj&MODIFIER_BITS[name]))
    if owner=='Ljava/lang/reflect/Modifier;' and name=='toString':
        return ' '.join(word for word,bit in MODIFIER_WORDS if obj&bit)
    if owner=='Ljava/lang/Class;' and name=='getModifiers' and isinstance(obj,str):
        found = getattr(vm,'class_defs',{}).get(obj)
        if found is None:
            if len(obj)==1 or obj.startswith('['):
                return 0x411  # Primitive and array classes: public final abstract.
            return 1  # A platform class: public; its other modifiers are not modelled.
        image,offset = found
        inner = image.inner_class_flags(offset)
        return (image.word(offset+4) if inner is None else inner)&0xffff  # ART reads member classes' InnerClass flags.
    if owner=='Ljava/lang/Class;' and name=='forName' and isinstance(obj,str):
        descriptor = 'L'+obj.replace('.','/')+';'
        if descriptor in vm.parents or descriptor in vm.interfaces or descriptor==ACTIVITY:
            return descriptor
        if obj.startswith(('android.','java.','javax.')) and '..' not in obj and len(obj)<160:
            return descriptor  # A platform class of the API level the session reports.
        from .dalvik import GuestException
        raise GuestException('Ljava/lang/ClassNotFoundException;',obj)
    if owner=='Ljava/util/Observable;':
        watchers = obj.fields.setdefault('observers',[])
        if name=='<init>':
            return
        if name=='addObserver':
            if args[1] not in watchers:
                watchers.append(args[1])
            return
        if name=='deleteObserver':
            if args[1] in watchers:
                watchers.remove(args[1])
            return
        if name in ('setChanged','clearChanged'):
            obj.fields['changed'] = name=='setChanged'
            return
        if name=='hasChanged':
            return int(obj.fields.get('changed',False))
        if name=='countObservers':
            return len(watchers)
        if name=='notifyObservers':
            if obj.fields.pop('changed',False):
                for watcher in watchers[:]:
                    key = watcher.kind,'update','V',('Ljava/util/Observable;','Ljava/lang/Object;')
                    vm.invoke(key,[watcher,obj,args[1] if len(args)>1 else 0],depth+1,virtual=True)
            return
    if owner=='Landroid/content/res/Resources;':
        if name=='getIdentifier':
            label,group = args[1],args[2]
            if not isinstance(label,str):
                return 0
            if args[3]=='android' or label.startswith('android:'):
                if '/' in label:
                    group,label = label.rpartition(':')[2].split('/',1)
                from .android_search import identifier
                if group!='id':
                    return 0
                return ACTION_BAR_ID if label=='action_bar' else identifier(label)
            if '/' in label:
                group,label = label.rpartition(':')[2].split('/',1)
            return resource_names(vm)[0].get((group,label),0)
        if name in ('getResourceName','getResourceEntryName','getResourceTypeName'):
            found = resource_names(vm)[1].get(args[1])
            if not found:
                from .dalvik import GuestException
                raise GuestException('Landroid/content/res/Resources$NotFoundException;',hex(args[1]))
            from .android_services import manifest_identity
            return {'getResourceEntryName':found[1],'getResourceTypeName':found[0]}.get(
                name,f"{manifest_identity(vm)['package']}:{found[0]}/{found[1]}")
        if name=='getTextArray':
            return vm.text(args[1])
    if name=='getVisibility' and isinstance(obj,Widget):
        return obj.fields.get('visibility',0 if obj.visible else 8)
    if owner=='Landroid/os/Environment;':
        if name in ('getExternalStorageDirectory','getExternalStoragePublicDirectory','getDataDirectory',
                    'getDownloadCacheDirectory','getRootDirectory'):
            return Widget('Ljava/io/File;','guest-'+name[3:].lower())
        if name=='getExternalStorageState':
            return 'removed'  # No external volume is mounted in a session.
    if name=='openFileInput':
        # Like FileInputStream: session storage keeps no files, so a first launch finds none.
        from .dalvik import GuestException
        raise GuestException('Ljava/io/FileNotFoundException;','/data/user/0/app/files/'+str(args[1])+' (No such file or directory)')
    if name=='fileList':
        return []
    if name=='getFileStreamPath':
        return Widget('Ljava/io/File;','guest-files/'+str(args[1]))
    if name in ('createDeviceProtectedStorageContext','createConfigurationContext'):
        return obj
    if owner=='Landroid/app/job/JobScheduler;':
        if name in ('cancel','cancelAll'):
            return
        if name=='schedule':
            return 0  # RESULT_FAILURE. Background jobs never run in a session.
        if name=='getAllPendingJobs':
            return Widget('Ljava/util/List;')
        if name=='getPendingJob':
            return 0
    if owner=='Landroid/app/role/RoleManager;' and name=='createRequestRoleIntent':
        return Widget('Intent',fields={'action':'android.app.role.action.REQUEST_ROLE','extras':{'role':args[1]}})
    if owner=='Landroid/util/Base64;':
        from base64 import b64encode, b64decode, urlsafe_b64encode, urlsafe_b64decode
        from .java_more import raw_bytes
        flags = args[-1] if isinstance(args[-1],int) else 0
        if name in ('encodeToString','encode'):
            data = raw_bytes(obj)
            if len(args)==4:
                data = data[args[1]:args[1]+args[2]]
            text = (urlsafe_b64encode if flags&8 else b64encode)(data).decode()
            if flags&1:
                text = text.rstrip('=')
            if not flags&2:
                text += '\n'
            return text if name=='encodeToString' else list(text.encode())
        if name=='decode':
            raw = obj if isinstance(obj,str) else raw_bytes(obj).decode('ascii','ignore')
            raw = ''.join(raw.split())
            try:
                data = (urlsafe_b64decode if flags&8 else b64decode)(raw+'='*(-len(raw)%4))
            except ValueError:
                from .dalvik import GuestException
                raise GuestException('Ljava/lang/IllegalArgumentException;','bad base-64') from None
            return [b if b<128 else b-256 for b in data]
    if owner=='Landroid/content/ContentResolver;':
        from .android_providers import resolve
        value = resolve(vm,name,args,depth)
        if value is not NotImplemented:
            return value
        if name=='bulkInsert':
            return 0  # No provider in the session owns the authority.
        if name in ('delete','update'):
            return 0  # No content provider owns guest rows.
        if name=='query':
            # No content provider owns rows in a session: an empty result.
            columns = [c for c in args[2] if isinstance(c,str)] if len(args)>2 and isinstance(args[2],list) else []
            return Widget('SqlCursor',fields={'rows':[],'columns':columns,'pos':-1})
        if name=='insert':
            return 0
    if owner=='Landroid/text/format/DateFormat;' and name=='is24HourFormat':
        return 0
    if name=='obtainStyledAttributes':
        from .android_more import styled_attributes
        return styled_attributes(args)
    if name=='getHolder' and isinstance(obj,Widget):
        return obj.fields.setdefault('holder',Widget('SurfaceHolder'))
    if owner=='Lkotlin/jvm/internal/Intrinsics;' and name.startswith('throw'):
        from .dalvik import GuestException
        raise GuestException('Lkotlin/'+name[5:]+';',str(obj) if isinstance(obj,str) else '')
    if name=='getConstantState' and isinstance(obj,Widget):
        return Widget('ConstantState',fields={'drawable':obj})
    if name=='newDrawable' and kind=='ConstantState':
        return obj.fields['drawable']
    if owner.startswith('Landroid/provider/Settings$') and name=='getUriFor':
        return Widget('Uri','content://settings/'+owner[27:-1].lower()+'/'+str(obj))
    if owner=='Landroid/graphics/Path;' and name=='computeBounds':
        path_bounds(obj,args[1])
        return
    if owner=='Landroid/webkit/CookieManager;' and name=='getInstance':
        return vm.application.fields.setdefault(owner,Widget(owner))
    if name=='getSystemService' and len(args)>1 and args[1]=='jobscheduler':
        cls = 'Landroid/app/job/JobScheduler;'
        return vm.application.fields.setdefault(cls,Widget(cls))
    from . import android_more
    return android_more.invoke(vm,idx,args,depth)


def fallback(vm,idx,args):
    """Properties of platform objects the guest stores without presenting them."""
    owner,name,result,params = idx
    obj = args[0] if args else None
    slots = sum(2 if kind in ('J','D') else 1 for kind in params)
    if isinstance(obj,Widget) and len(args)==slots+1:
        own = result==owner or (result.startswith('L') and vm.is_kind(obj.kind,result))
        if name.startswith('set') and name[3:4].isupper() and params:
            obj.fields[name] = args[1] if len(args)==2 else tuple(args[1:])
            return obj if own else 0 if result=='Z' else None
        if not params and name.startswith(('get','is')):
            stored = 'set'+name[3 if name.startswith('get') else 2:]
            if stored in obj.fields:
                return obj.fields[stored]
        if result=='V' and name.endswith(LISTENER_SUFFIXES):
            if name.startswith(('add','register')):
                obj.fields.setdefault(('listeners',name),[]).append(args[1])
                return
            if name.startswith(('remove','unregister')):
                return
        if obj.kind.endswith('$Builder;'):
            if own and params:
                obj.fields[name] = tuple(args[1:])
                return obj
            if name=='build' and not params:
                return Widget(obj.kind.removesuffix('$Builder;')+';',fields=obj.fields.copy())
    raise ValueError('Unsupported Android method '+owner+'.'+name)
