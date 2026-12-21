"""Session-local Android framework objects for the bounded DEX interpreter."""
from .native import Widget, signed
from . import android_compat, android_intents, android_compose, android_documents, android_services, resources


ACTIVITY = 'Landroid/app/Activity;'
ACTIVITY_BASES = {
    'Landroid/preference/PreferenceActivity;': ACTIVITY,
    'Landroidx/activity/ComponentActivity;': ACTIVITY,
    'Landroidx/core/app/ComponentActivity;': ACTIVITY,
    'Landroidx/fragment/app/FragmentActivity;': 'Landroidx/activity/ComponentActivity;',
    'Landroidx/appcompat/app/AppCompatActivity;': 'Landroidx/fragment/app/FragmentActivity;',
    'Landroid/support/v4/app/FragmentActivity;': ACTIVITY,
    'Landroid/support/v7/app/AppCompatActivity;': 'Landroid/support/v4/app/FragmentActivity;',
    **android_compat.ACTIVITIES,
}
from .java_exceptions import PARENTS as THROWABLE_PARENTS
from . import java_futures, android_bitmaps, java_priority

WIDGETS = {f'Landroidx/appcompat/widget/AppCompat{name};':name
           for name in ('TextView','Button','EditText','CheckBox','ImageView','RadioButton','SeekBar')}
WIDGETS['Lcom/google/android/material/button/MaterialButton;'] = 'Button'
INTRINSICS = 'Lkotlin/jvm/internal/Intrinsics;'


def is_framework_class(owner):
    return owner in ACTIVITY_BASES or owner in WIDGETS or owner==INTRINSICS


def widget_kind(owner):
    if owner.startswith('Landroid/widget/'):
        return owner.split('/')[-1][:-1]
    return WIDGETS.get(owner,owner)


# DisplayMetrics of the session's mdpi phone: 160 dpi, so one dp is one pixel.
METRICS = {'density':1.,'scaledDensity':1.,'densityDpi':160,'xdpi':160.,'ydpi':160.,'heightPixels':844,'widthPixels':390}
REFLECTION = {'getDeclaredMethods','getMethods','getDeclaredFields','getFields','getType','getGenericType','getAnnotation','getDeclaredAnnotation','isAnnotationPresent','getAnnotations',
              'getDeclaredAnnotations','getModifiers','getName','getParameterTypes','getGenericParameterTypes',
              'getParameterCount','getReturnType','getGenericReturnType','getDeclaringClass','isBridge','isSynthetic',
              'isVarArgs','setAccessible'}
TEXT1,TEXT2 = 0x01020014,0x01020015  # android.R.id.text1, text2
# android.R.layout list items: (kind of the text view, two lines). Their XML lives in the platform, not the APK.
PLATFORM_LAYOUTS = {0x01090003:('TextView',False),0x01090004:('TextView',True),0x01090005:('CheckedTextView',False),
                    0x01090008:('TextView',False),0x01090009:('CheckedTextView',False),0x0109000a:('TextView',False),
                    0x0109000f:('CheckedTextView',False),0x01090010:('CheckedTextView',False),
                    0x01090011:('TextView',False),0x01090015:('TextView',False),0x01090016:('TextView',False),
                    0x01090017:('TextView',True)}


def platform_layout(key):
    """A platform list-item layout: text1, and text2 under it for the two-line ones."""
    if key not in PLATFORM_LAYOUTS:
        raise ValueError(f'Unsupported platform layout {key:#x}')
    kind,two_lines = PLATFORM_LAYOUTS[key]
    first = Widget(kind,tag=TEXT1)
    if kind=='CheckedTextView':
        first.fields['checked'] = 0
    if not two_lines:
        return first
    return Widget('LinearLayout',children=[first,Widget('TextView',tag=TEXT2)],fields={'orientation':1})


class ThreadBlocked(Exception):
    """A background thread called Object.wait; its slice ends and the thread stays blocked."""


class Framework:
    def spec(self):
        # A splash can consist entirely of an image. Allow the main looper to
        # deliver the next scheduled frame before declaring the screen empty.
        deadline = self.clock + 2000
        for attempt in range(5):
            try:
                spec = super().spec()
            except ValueError as error:
                if str(error)!='No supported controls attached':
                    raise
                spec = None
            if spec:
                pending = [spec['screens']['main']['body']]
                while pending:
                    node = pending.pop()
                    if node.get('text') or node.get('type') in ('Button','TextInput'):
                        return spec
                    pending.extend(node.get('children',[]))
            due = min((t for t,_,frame in self.pending if not frame and t<=deadline),default=None)
            if due is None or attempt==4:
                if spec:
                    return spec
                raise ValueError('No supported controls attached')
            self.drain(max(0,due-self.clock))

    def layout(self):
        if not self.custom_ui and not self.dialog:
            try:
                body = super().layout()
            except ValueError as error:
                if not self.toast or str(error)!='No supported controls attached':
                    raise
                from .android_layout import layout
                body = layout(self)  # A toast is the only visible content.
        else:
            from .android_layout import layout
            body = layout(self)
        if self.text_percent!=100:
            pending = [body]
            while pending:
                node = pending.pop()
                pending.extend(node.get('children',[]))
                style = node.get('style',{})
                if 'fontSize' in style:
                    style['fontSize'] = round(style['fontSize']*self.text_percent/100)
                    if 'height' in style:
                        style['height'] = max(style['height'],style['fontSize']+6)
        return body

    def setup(self):
        self.preferences = {}
        self.application = Widget('Landroid/app/Application;')
        self.intent = Widget('Intent',fields={'extras':self.extras})
        self.parents = {**android_compat.FRAMEWORK_PARENTS,**ACTIVITY_BASES}
        self.initialized = set()
        self.gestures = False
        self.dialog = self.toast = None
        self.layout_observers = set()
        self.media_volume = 7
        self.location = False
        self.text_percent = 100
        self.clock = 100000
        self.pending = []
        self.stack = []
        self.requests = {}
        self.custom_ui = False
        self.metrics = Widget('DisplayMetrics')
        self.config = Widget('Configuration')
        self.audio_owners = set()

    def setup_fields(self,image):
        for i in range(min(image.word(80),65536)):
            key = image.field(i)
            owner,name,field_type = key
            if field_type=='Landroid/media/SoundPool;':
                self.audio_owners.add(owner)
            if owner=='Landroid/content/res/Configuration;':
                self.config.fields[key] = {'orientation':1,'screenWidthDp':390,'screenHeightDp':844,
                                           'densityDpi':160,'fontScale':1.,'uiMode':17}.get(name,0)
            if owner=='Landroid/util/DisplayMetrics;':
                self.metrics.fields[key] = METRICS.get(name,0)

    def initialize(self,owner,depth):
        if owner not in self.initialized:
            if depth>32:
                raise ValueError('DEX class initialization depth exceeded')
            self.initialized.add(owner)
            if owner in self.parents:
                self.initialize(self.parents[owner],depth+1)
            idx = self.names.get((owner,'<clinit>'))
            if idx is not None:
                self.execute(idx,[],depth+1)

    def static_field(self,index,depth):
        owner,name,_ = index
        if owner==android_compose.UNIT and (name=='INSTANCE' or name.startswith('INSTANCE$')):
            # kotlin.Unit is one object; R8 can leave numbered references to the same instance.
            if not hasattr(self,'unit'):
                self.unit = Widget(owner)
            self.statics[index] = self.unit
        elif (owner,name)==(android_compose.MODIFIER,'Companion'):
            self.statics[index] = Widget(owner)
        elif owner=='Landroid/provider/Settings$System;' and name=='DEFAULT_RINGTONE_URI':
            self.statics[index] = Widget('Uri','content://settings/system/ringtone')
        elif owner=='Ljava/util/Collections;' and name in ('EMPTY_LIST','EMPTY_MAP','EMPTY_SET'):
            self.statics[index] = Widget('Ljava/util/'+name.split('_')[1].title()+';')
        elif owner=='Ljava/lang/Boolean;' and name in ('TRUE','FALSE'):
            from .native import box
            self.statics[index] = box(int(name=='TRUE'))  # Boolean.FALSE is a reference, not null.
        elif owner=='Ljava/util/concurrent/TimeUnit;':
            self.statics[index] = name
        elif owner=='Landroid/os/Build;' and name in ('MODEL','BRAND','DEVICE','MANUFACTURER'):
            self.statics[index] = 'Surface'
        elif owner=='Landroid/os/Build;' and name=='SUPPORTED_ABIS':
            self.statics[index] = ['arm64-v8a']
        elif owner=='Landroid/provider/Telephony$Sms;' and name=='CONTENT_URI':
            self.statics[index] = Widget('Uri','content://sms')
        elif owner=='Landroid/os/Build$VERSION;' and name=='SDK_INT':
            self.statics[index] = 28
        elif owner.startswith(('Landroid/graphics/','Ljava/util/Locale;','Ljava/nio/','Landroid/text/')):
            self.statics[index] = name
        elif owner in self.parents:
            self.initialize(owner,depth)
            self.statics.setdefault(index,0)
        else:
            value = android_compat.static_field(owner,name)
            if value is NotImplemented:
                raise ValueError('Unresolved DEX static field '+owner+'.'+name)
            self.statics[index] = value

    def is_kind(self,kind,descriptor):
        # Walk superclasses and every interface they implement, including superinterfaces.
        pending,seen = [kind],set()
        while pending and len(seen)<256:
            kind = pending.pop()
            if kind==descriptor:
                return True
            if kind in seen:
                continue
            seen.add(kind)
            pending.extend(self.interfaces.get(kind,()))
            if kind in self.parents:
                pending.append(self.parents[kind])
            elif kind in THROWABLE_PARENTS:
                pending.append(THROWABLE_PARENTS[kind])  # The platform's exception tree.
        return False

    def resume(self,depth=0):
        idx = self.names.get((self.activity.kind,'onResume'))
        if idx is not None:
            self.execute(idx,[self.activity],depth+1)

    def back_stack(self):
        if self.dialog:
            if self.dialog.kind=='SystemPanel':
                return android_intents.command(self,'close')
            if self.dialog.kind=='FolderPicker':
                return android_documents.complete(self,False)
            if self.dialog.fields.get('setCancelable',1):
                self.dialog = None
        elif self.activity.fields.get('fragmentManager') and self.activity.fields['fragmentManager'].fields.get('backStack'):
            from .android_fragments import pop
            pop(self,0)  # Back pops the activity's fragment back stack first.
        elif self.stack:
            finished = self.activity
            finished.fields['destroyed'] = True
            request = self.requests.pop(len(self.stack),None)
            self.root,self.ids,self.activity,self.intent,self.name = self.stack.pop()
            if request is not None and request>=0:
                code,data = (*finished.fields.get('result',(0,)),0)[:2]
                from .android_dispatch import override
                override(self,self.activity,'onActivityResult','V',('I','I','Landroid/content/Intent;'),
                         [request,code,data],0)
            self.resume()

    def text(self,value):
        if isinstance(value,str):
            return value
        if isinstance(value,Widget):
            return value.text  # A CharSequence object such as a spannable string.
        if value==0:
            return ''
        if value in (0x1040000,0x104000a):
            return 'Cancel' if value==0x1040000 else 'OK'
        return resources.resource(self.read('resources.arsc'),value)

    def inflate(self,key,depth):
        if isinstance(key,int) and key>>16==0x0109:
            return platform_layout(key)
        def construct(view):
            if view.kind=='fragment':
                from . import android_fragments
                return android_fragments.inline(self,view,depth)
            if view.kind=='Landroid/opengl/GLSurfaceView;':
                # Platform views have no DEX constructor in the app.
                view.fields['renderMode'] = 1
                return
            if view.kind in WIDGETS:
                view.kind = WIDGETS[view.kind]
                return
            self.custom_ui = True
            constructor = view.kind,'<init>','V',('Landroid/content/Context;','Landroid/util/AttributeSet;')
            attributes = Widget('AttributeSet',fields={'attrs':view.fields.pop('attributes',{})})
            self.execute(constructor,[view,self.activity,attributes],depth+1)
        wrapper,ids = resources.inflate(self.read,key,construct)
        self.ids.update(ids)
        from .android_views import settle_views
        settle_views(self,wrapper)
        if (any(v.handler for v in wrapper.children)
                or any(v.kind in ('Switch','ToggleButton','SeekBar','CheckBox','ProgressBar','ImageButton','RadioButton') for v in ids.values())
                or wrapper.children[0].kind in ('RelativeLayout','TableLayout')):
            self.custom_ui = True
        return wrapper.children[0]

    def dispatch(self,view,receiver):
        self.toast = None
        if 'listRow' in view.fields:
            from . import android_lists
            return android_lists.tap(self,view)
        if 'panelCommand' in view.fields:
            return android_intents.command(self,view.fields['panelCommand'])
        if 'tabHost' in view.fields:
            from .android_more import show_tab
            return show_tab(self,view.fields['tabHost'],view.fields['tabIndex'],0)
        if 'menuItem' in view.fields or 'menuOverflow' in view.fields:
            from . import android_menu
            return android_menu.tap(self,view)
        if view.fields.get('preferenceTap'):
            from . import android_preferences
            return android_preferences.tap(self,view)
        if isinstance(receiver,str):
            self.execute(self.names[self.activity.kind,receiver],[self.activity,view])
        elif 'chooseFolder' in view.fields:
            android_documents.complete(self,view.fields['chooseFolder'])
        elif 'which' in view.fields:
            dialog,self.dialog = self.dialog,None
            if receiver is not True:
                key = receiver.kind,'onClick','V',('Landroid/content/DialogInterface;','I')
                self.invoke(key,[receiver,dialog,view.fields['which']],0,virtual=True)
        elif 'seek' in view.fields:
            slider = view.fields['seek']
            value = max(0,min(slider.fields.get('setMax',100),slider.fields.get('setProgress',0)+view.fields['step']))
            slider.fields['setProgress'] = value
            self.execute(self.names[receiver.kind,'onProgressChanged'],[receiver,slider,value,1])
        elif 'checkedListener' in view.fields:
            view.fields['checked'] = 1-view.fields.get('checked',0)
            self.execute(self.names[receiver.kind,'onCheckedChanged'],[receiver,view,view.fields['checked']])
        else:
            key = receiver.kind,'onClick','V',('Landroid/view/View;',)
            self.invoke(key,[receiver,view],0,virtual=True)

    def long_press(self,view):
        listener = view.fields.get('long')
        if listener:
            self.execute(self.names[listener.kind,'onLongClick'],[listener,view])
        elif view.handler:
            self.click(view)

    def method(self,kind,name):
        """A guest method by name, found on the class or the nearest superclass that defines it."""
        found = self.find_method(kind,name)
        if found is None:
            raise ValueError('Guest class has no method '+name)
        return found

    def run_job(self,job,depth=0):
        """Run a queued Runnable: its own run(), or a platform FutureTask's."""
        if job.kind=='AnimationEnd':
            from . import android_animation
            return android_animation.finish(self,job,depth)
        found = self.find_method(job.kind,'run')
        if found is None and java_futures.is_task(self,job):
            return java_futures.run(self,job,depth)
        self.execute(self.method(job.kind,'run') if found is None else found,[job],depth)

    def find_method(self,kind,name):
        """Like method, but None when no guest class in the chain defines it."""
        for _ in range(32):
            if (kind,name) in self.names:
                return self.names[kind,name]
            if kind not in self.parents:
                break
            kind = self.parents[kind]
        return None

    def drain(self,ms):
        """Deliver Handler ticks at guest time. Coalesce animation callbacks to the sampled frame."""
        end = self.clock + ms
        for _ in range(128):
            due = min((entry for entry in self.pending if entry[0]<=end or entry[2]),
                      key=lambda e: (e[2],e[0]),default=None)
            if due is None:
                break
            self.pending.remove(due)
            time,callback,frame = due
            self.clock = end if frame else max(time,self.clock)
            timer = callback.fields.get('timer')
            if timer and (timer.fields.get('cancelled') or callback.fields.get('cancelled')):
                continue
            if callback.kind=='MessageDelivery':
                from .android_handler import deliver
                deliver(self,callback.fields['handler'],callback.fields['message'],0)
            elif callback.fields.get('background'):
                self.time_slice(callback)
            else:
                self.run_job(callback)
            if timer and callback.fields.get('period'):
                period = callback.fields['period']
                base = time if callback.fields['fixedRate'] else self.clock
                self.pending.append((base+period,callback,False))
            if frame:
                break
        self.clock = end

    def block(self,ready,timeout=None):
        """A blocking wait (CountDownLatch.await, BlockingQueue.take). ready() says whether it may return.

        A background thread stops here, as Object.wait does. The main thread lets due background threads run,
        since on a phone they keep running while it waits; its own Handler messages cannot run until it returns.
        With no timeout and nothing left that could satisfy it, the wait would never end on a phone either.
        """
        if ready():
            return True
        if getattr(self,'threads_running',0):
            raise ThreadBlocked()
        deadline = self.clock+min(timeout,60000) if timeout is not None else None
        if not getattr(self,'main_waiting',False):
            self.main_waiting = True
            try:
                for _ in range(64):
                    due = [entry for entry in self.pending if isinstance(entry[1],Widget)
                           and entry[1].fields.get('background') and (deadline is None or entry[0]<=deadline)]
                    if not due:
                        break
                    entry = min(due,key=lambda e:e[0])
                    self.pending.remove(entry)
                    self.clock = max(self.clock,entry[0])
                    self.time_slice(entry[1])
                    if ready():
                        return True
            finally:
                self.main_waiting = False
        if deadline is None:
            raise ValueError('Guest main thread waits without a timeout')
        self.clock = max(self.clock,deadline)
        return False

    def time_slice(self,callback):
        """Run a background thread's body for a bounded share of the step.

        A thread that loops for as long as the app lives cannot finish inside one step. It is
        left suspended where its share ran out, and the main thread's work carries on.
        """
        saved = self.budget
        share = min(60000,saved//2)
        self.budget = share
        self.threads_running = getattr(self,'threads_running',0)+1
        try:
            self.run_job(callback)
        except (ValueError,ThreadBlocked) as error:
            if not isinstance(error,ThreadBlocked) and str(error)!='Native instruction budget exceeded':
                raise
            callback.fields['suspended'] = True
            self.suspended_threads = getattr(self,'suspended_threads',0)+1
        finally:
            self.threads_running -= 1
            self.budget = saved-(share-max(self.budget,0))

    def bridge(self,owner,name,args,depth):
        if owner=='Ljava/security/AccessController;' and name=='doPrivileged' and len(args)==1:
            # Only call the object's interpreted method. No privilege or context change.
            return self.invoke((args[0].kind,'run','Ljava/lang/Object;',()),[args[0]],depth+1,virtual=True)
        if owner=='Landroid/opengl/GLSurfaceView;':
            from .android_glview import invoke
            value = invoke(self,name,args)
            if value is not NotImplemented:
                return value
        if owner=='Landroid/opengl/Matrix;' and name=='setIdentityM':
            matrix,start = args
            if not 0<=start<=len(matrix)-16:
                raise ValueError('Invalid identity matrix range')
            matrix[start:start+16] = [float(i%5==0) for i in range(16)]
            return
        if owner.startswith('Landroid/webkit/') or self.is_kind(owner,'Landroid/webkit/WebView;'):
            from .android_webview import bridge
            return bridge(self,owner if owner.startswith('Landroid/webkit/') else 'Landroid/webkit/WebView;',name,args)
        obj = args[0] if args else None
        if isinstance(args[0] if args else None,Widget) and args[0].kind in java_priority.OWNERS and (
                owner in java_priority.OWNERS or owner.startswith(('Ljava/util/','Ljava/lang/Iterable;'))):
            value = java_priority.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        if owner.startswith('Landroid/view/animation/') or name in ('startAnimation','clearAnimation','getAnimation') \
                and isinstance(args[0] if args else None,Widget):
            from . import android_animation
            obj = args[0] if args else None
            if name=='startAnimation' and isinstance(args[1],Widget) and args[1].kind in android_animation.KINDS.values():
                return android_animation.start(self,obj,args[1],depth)
            if name=='clearAnimation':
                running = obj.fields.pop('animation',None)
                if isinstance(running,Widget):
                    android_animation.cancel(self,running,depth)
                return None
            if name=='getAnimation' and owner.startswith('Landroid/view/'):
                return obj.fields.get('animation',0)
            value = android_animation.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        if owner in ('Landroid/widget/CursorAdapter;','Landroid/widget/ResourceCursorAdapter;','Landroid/widget/SimpleCursorAdapter;'):
            from . import android_cursors
            value = android_cursors.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        if owner in ('Ljava/lang/Class;','Ljava/lang/reflect/Method;','Ljava/lang/reflect/Field;') and name in REFLECTION or (
                args and isinstance(args[0],Widget) and 'annotationType' in args[0].fields):
            from . import java_annotations
            value = java_annotations.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        if owner=='Ljava/util/concurrent/CountDownLatch;':
            from . import java_sync
            value = java_sync.invoke(self,name,args)
            if value is not NotImplemented:
                return value
        if owner.startswith(('Ljavax/xml/parsers/','Lorg/w3c/dom/')):
            from . import java_dom
            value = java_dom.invoke(self,owner,name,args)
            if value is not NotImplemented:
                return value
        if owner.startswith('Landroid/icu/'):
            from . import android_icu
            value = android_icu.invoke(self,owner,name,args)
            if value is not NotImplemented:
                return value
        if owner.startswith('Landroid/hardware/biometrics/'):
            from . import android_biometric
            value = android_biometric.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        if name in android_bitmaps.DRAWABLE_CALLS:
            value = android_bitmaps.drawable_call(self,owner,name,args)
            if value is not NotImplemented:
                return value
        if owner=='Landroid/widget/SearchView;' and isinstance(obj,Widget) and obj.kind=='SearchView':
            from . import android_search
            value = android_search.invoke(self,name,args)
            if value is not NotImplemented:
                return value
        from . import android_handler
        if owner in android_handler.OWNERS or self.is_kind(owner,android_handler.HANDLER):
            value = android_handler.invoke(self,owner if owner==android_handler.MESSAGE else android_handler.HANDLER,
                                           name,args,depth)
            if value is not NotImplemented:
                return value
        from . import android_loaders
        if 'Loader' in owner or name in android_loaders.ENTRY or isinstance(obj,Widget) and 'callbacks' in obj.fields:
            value = android_loaders.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        from . import android_lists
        if name in android_lists.NAMES:
            value = android_lists.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        from . import java_files
        if owner in java_futures.OWNERS or java_futures.is_task(self,obj):
            value = java_futures.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        if owner.startswith(('Ljava/io/','Ljava/nio/channels/')) or name in java_files.CONTEXT_CALLS:
            value = java_files.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        from . import android_menu
        if owner in android_menu.OWNERS or name in android_menu.ENTRY:
            value = android_menu.invoke(self,owner,name,args,depth)
            if value is not NotImplemented:
                return value
        if owner=='Ljava/lang/Object;' and name in ('wait','notify','notifyAll'):
            if name!='wait':
                return None  # A thread blocked in wait cannot be resumed here, so there is no one to wake.
            if getattr(self,'threads_running',0):
                raise ThreadBlocked()  # The background thread stops here, as it would until notified.
            timeout = args[1] if len(args)>1 else 0
            if not timeout:
                raise ValueError('Guest main thread waits without a timeout')
            self.clock += min(timeout,60000)
            return None
        if owner=='Ljava/lang/System;' and name=='nanoTime':
            return self.clock*1000000
        if (owner=='Ljava/lang/Thread;' or owner=='Landroid/os/SystemClock;') and name=='sleep' and 0<=obj<=60000:
            self.clock += obj
            return
        if owner=='Ljava/util/Timer;' and name in ('schedule','scheduleAtFixedRate') and isinstance(args[2],int):
            task,delay = args[1:3]
            period = args[4] if len(args)>4 else 0
            if len(self.pending)>=128 or obj.fields.get('cancelled') or task.fields.get('scheduled') or delay<0 or (len(args)>4 and period<=0):
                raise ValueError('Invalid guest timer schedule')
            task.fields.update(timer=obj,scheduled=True,period=period,fixedRate=name=='scheduleAtFixedRate')
            self.advance = self.drain
            self.pending.append((self.clock+delay,task,False))
            return
        if owner=='Landroid/media/AudioManager;':
            if name=='getRingerMode':
                return obj.fields.get('ringer',2)
            if name=='setRingerMode' and args[1] in (0,1,2):
                obj.fields['ringer'] = args[1]
                return
        if name=='getExternalCacheDir':
            return 0
        if name=='getSystemService' and args[1]=='audio':
            return self.application.fields.setdefault('audio',Widget('AudioManager'))
        if owner=='Landroid/media/AudioManager;' and len(args)>1 and args[1]==3:
            if name=='getStreamVolume':
                return self.media_volume
            if name=='getStreamMaxVolume':
                return 15
            if name=='setStreamVolume':
                self.media_volume = max(0,min(15,args[2]))
                return
        if owner=='Landroid/location/LocationManager;' and name=='isLocationEnabled':
            return int(self.location)
        if name=='create' and owner=='Landroid/util/Pair;':
            return Widget(owner,fields={(owner,key,'Ljava/lang/Object;'):arg
                                        for key,arg in zip(('first','second'),args)})
        if name=='isAssignableFrom' and owner=='Ljava/lang/Class;':
            return int(self.is_kind(args[1],obj))
        if name=='valueOf' and owner=='Ljava/lang/Enum;':
            self.initialize(obj,depth+1)
            key = obj,args[1],obj
            if key in self.statics:
                return self.statics[key]
        from . import android_views
        value = android_views.invoke(self,owner,name,args,depth)
        if value is not NotImplemented:
            return value
        from . import android_preferences
        value = android_preferences.invoke(self,owner,name,args,depth)
        if value is not NotImplemented:
            return value
        value = android_services.service(self,owner,name,args,depth)
        if value is not NotImplemented:
            return value
        if owner in ACTIVITY_BASES and name in ('<init>','onCreate','onStart','onResume'):
            return
        if owner in WIDGETS and name=='<init>':
            return
        if owner==INTRINSICS:
            if name in ('checkNotNull','checkNotNullParameter','checkParameterIsNotNull',
                        'checkNotNullExpressionValue','checkExpressionValueIsNotNull'):
                if obj is None or obj==0:
                    raise ValueError('Kotlin null check failed')
                return
            if name=='areEqual':
                return int(obj==args[1])
            if name=='stringPlus':
                return str(obj)+str(args[1])
        if name in ('setMax','setProgress','setOnSeekBarChangeListener'):
            obj.fields[name] = args[1]
            return
        if name in ('stop','stopService','release'):
            return 0
        if name=='getTheme':
            return Widget('Theme')
        if name=='getDrawable':
            return Widget('Drawable')
        if name=='resolveAttribute':
            return 0
        if name=='getAdapter':
            return obj.fields['adapter']
        if name in ('notifyDataSetChanged','notifyDataSetInvalidated'):
            return  # Adapter-backed lists are read again on every frame.
        if name=='getViewTreeObserver':
            return Widget('Observer')
        if name in ('addOnPreDrawListener','removeOnPreDrawListener'):
            return
        if name in ('removeCallbacks','removeCallbacksAndMessages'):
            # Messages of other handlers stay queued; android_handler removed this handler's own.
            self.pending = [entry for entry in self.pending
                            if entry[1].kind=='MessageDelivery' or args[1] and entry[1]!=args[1]]
            return 1
        if name in ('post','postAtTime','postOnAnimation'):
            self.advance = self.drain
            if len(self.pending)>=128:
                raise ValueError('Too many guest callbacks')
            self.pending.append((args[2] if name=='postAtTime' else self.clock,args[1],name=='postOnAnimation'))
            return 1
        if name=='ordinal':
            return obj.fields['ordinal']
        if owner.startswith('Lorg/json/'):
            from . import android_json
            value = android_json.invoke(owner,name,args)
            if value is not NotImplemented:
                return value
        if name=='getInstance' and owner=='Landroid/text/method/LinkMovementMethod;':
            return Widget('LinkMovementMethod')
        if name=='clone' and isinstance(obj,list):
            return obj[:]
        if name=='getConfiguration' and owner=='Landroid/content/res/Resources;':
            return self.config
        if name=='isChecked':
            return obj.fields.get('checked',0)
        if owner=='Landroid/content/Intent;' and name in ('getType','setType'):
            if name=='getType':
                return obj.fields.get('type',0)
            obj.fields['type'] = args[1]
            return obj
        if owner=='Landroid/util/Log;' and name in ('v','i','w','e','d','wtf','println'):
            # Discard guest log text instead of forwarding it to the host.
            return 0
        if owner=='Landroid/util/Log;' and name=='isLoggable':
            return int(args[1]>=4)  # No log.tag property is set: INFO and above.
        if owner=='Landroid/util/Log;' and name=='getStackTraceString':
            error = args[0]
            if not isinstance(error,Widget):
                return ''
            message = error.text if isinstance(error.text,str) and error.text else ''
            return error.kind[1:-1].replace('/','.')+(': '+message if message else '')+'\n'  # No frames are kept.
        if name=='setFlags' and owner=='Landroid/view/Window;':
            obj.fields['flags'] = obj.fields.get('flags',0)&~args[2] | args[1]&args[2]
            return
        if name=='setFitsSystemWindows':
            obj.fields['fitsSystemWindows'] = args[1]
            return
        if name=='getDefaultSharedPreferences' and owner in (
                'Landroid/preference/PreferenceManager;', 'Landroidx/preference/PreferenceManager;'):
            return self.preferences.setdefault(None,Widget('SharedPreferences'))
        if name=='getAction' and owner=='Landroid/content/Intent;':
            return obj.fields.get('action','android.intent.action.MAIN')
        if name=='setAction' and owner=='Landroid/content/Intent;':
            obj.fields['action'] = args[1]
            return obj
        if name in ('rgb','argb') and owner=='Landroid/graphics/Color;':
            a,r,g,b = ([255]+list(args) if name=='rgb' else args)
            value = (a<<24 | r<<16 | g<<8 | b) & 0xffffffff
            return value - (1<<32) if value >= 1<<31 else value
        if name=='getSharedPreferences':
            return self.preferences.setdefault(args[1],Widget('SharedPreferences'))
        if owner.startswith('Landroid/content/SharedPreferences'):
            if name=='contains':
                return int(args[1] in obj.fields)
            if name=='edit':
                return Widget('Editor',fields={'target':obj,'updates':{}})
            if name=='remove':
                obj.fields['updates'][args[1]] = None
                return obj
            if name=='clear':
                obj.fields['clear'] = True
                return obj
            if name=='getAll':
                # A copy of every stored preference; listeners are kept under tuple keys.
                return Widget('Ljava/util/HashMap;',fields={k:v for k,v in obj.fields.items() if isinstance(k,str)})
            if name.startswith('get'):
                if len(args)<3:  # A getter with no default value: null when the key is absent.
                    return obj.fields.get(args[1],0) if len(args)==2 else 0
                return obj.fields.get(args[1],args[2])
            if name.startswith('put'):
                obj.fields['updates'][args[1]] = args[2]
                return obj
            if name in ('apply','commit'):
                target = obj.fields['target'].fields
                if obj.fields.pop('clear',False):
                    target.clear()
                for key,value in obj.fields['updates'].items():
                    if value is None:
                        target.pop(key,None)
                    else:
                        target[key] = value
                obj.fields['updates'].clear()
                return 1 if name=='commit' else None
        if name=='getStringArray':
            return self.text(args[1])
        if name=='getLayoutInflater' or owner=='Landroid/view/LayoutInflater;' and name=='from':
            return Widget('LayoutInflater')
        if owner=='Landroid/view/LayoutInflater;' and isinstance(obj,Widget):
            if name=='cloneInContext':
                return Widget('LayoutInflater',fields={'context':args[1],**{k:v for k,v in obj.fields.items() if k!='context'}})
            if name in ('setFactory','setFactory2'):
                # Kept for getFactory. Inflation builds the platform widget kinds itself, so a factory that swaps
                # in compat subclasses is not consulted; <fragment> tags still reach the activity's hook.
                if 'factory' in obj.fields:
                    from .dalvik import GuestException
                    raise GuestException('Ljava/lang/IllegalStateException;','A factory has already been set on this LayoutInflater')
                obj.fields['factory'] = args[1]
                return None
            if name in ('getFactory','getFactory2'):
                return obj.fields.get('factory',0)
            if name=='getContext':
                return obj.fields.get('context',self.activity)
        if name=='inflate':
            view = self.inflate(args[1],depth)
            if args[2] and (len(args)==3 or args[3]):
                args[2].children.append(view)
                return args[2]
            return view
        if name=='getContext':
            return self.activity
        if name=='setTag':
            if len(args)==3:  # setTag(int key, Object value): a separate tag per resource ID
                obj.fields.setdefault('keyedTags',{})[args[1]] = args[2]
            else:
                obj.fields['tag'] = args[1]
            return
        if name=='getTag':
            if len(args)==2:
                return obj.fields.get('keyedTags',{}).get(args[1],0)
            return obj.fields.get('tag',0)
        if name=='getContentDescription':
            return obj.identifier or 0
        if name=='setContentDescription' and (obj.kind,'onDraw') in self.names:
            self.custom_ui = True
            return NotImplemented
        if name=='setOnLongClickListener':
            self.custom_ui = True
            obj.fields['long'] = args[1]
            return
        if name=='setTextColor':
            color = args[1].fields.get('default',0) if isinstance(args[1],Widget) else args[1]
            if isinstance(color,str):
                from . import java
                color = java.color(color)  # Color resources resolve to text.
            obj.fields['color'] = f'#{color&0xffffff:06x}'
            return
        if name=='setOrientation':
            obj.fields['orientation'] = args[1]
            return
        if name=='getDisplayMetrics':
            return self.metrics
        if name=='applyDimension':
            from .dalvik import as_float
            return as_float(args[1])
        if name=='create' and owner=='Landroid/graphics/Typeface;':
            return Widget('Typeface')
        if name=='createBitmap':
            return Widget('Bitmap')
        if name=='argb':
            return signed(sum((x&255)<<(24-i*8) for i,x in enumerate(args)))
        if name=='uptimeMillis':
            return self.clock
        if name=='newPlainText':
            return args[1]
        if name=='setPrimaryClip':
            self.clipboard = args[1]
            return
        if name=='getSystemService' and args[1]=='clipboard':
            return Widget('Landroid/content/ClipboardManager;')
        if name=='getSystemService' and args[1]!='power':
            return 0
        if name=='getMainLooper':
            from .android_handler import main_looper
            return main_looper(self)
        if name=='createChooser' and owner=='Landroid/content/Intent;':
            target = args[0]
            extras = {'android.intent.extra.INTENT':target,'android.intent.extra.TITLE':args[1] if len(args)>1 else 0}
            chooser = Widget('Intent',fields={'action':'android.intent.action.CHOOSER','extras':extras})
            if isinstance(target,Widget) and target.fields.get('data'):
                chooser.fields['data'] = target.fields['data']
            return chooser
        if name=='<init>' and owner=='Landroid/content/Intent;':
            obj.fields['action'] = args[1] if len(args)>1 and isinstance(args[1],str) else 0
            if len(args)>2 and getattr(args[2],'kind',None)=='Uri':
                obj.fields['data'] = args[2]
            if len(args)>2 and isinstance(args[-1],str):
                obj.fields['target'] = args[-1]
            return
        if name in ('startActivity','startActivityForResult') and isinstance(args[1],Widget):
            request = args[2] if name=='startActivityForResult' else None
            if not args[1].fields.get('target') and android_intents.open_panel(self,args[1],request):
                return
        if name=='startActivityForResult' and obj is self.activity:
            if getattr(args[1],'fields',{}).get('action')==android_documents.OPEN_TREE:
                return android_documents.choose(self,args[2])
        if name=='onActivityResult' and (owner==ACTIVITY or self.is_kind(owner,ACTIVITY)):
            return  # Default Activity implementation has no registered fragment handlers.
        if name in ('startActivity','startActivityForResult') and isinstance(args[1],Widget):
            target = args[1].fields.get('target')
            if (target,'onCreate') not in self.names:
                if not target:
                    # As on a device where no installed app handles an implicit intent.
                    from .dalvik import GuestException
                    raise GuestException('Landroid/content/ActivityNotFoundException;',
                                         'No Activity found to handle '+str(args[1].fields.get('action') or 'Intent'))
                raise ValueError('External Android activity unavailable in the local runtime')
            if len(self.stack)>=16:
                raise ValueError('Activity stack limit reached')
            intent,request = args[1],args[2] if name=='startActivityForResult' else None
            def start():
                if not self.activity.fields.get('finishing'):
                    self.stack.append((self.root,self.ids,self.activity,self.intent,self.name))
                    if request is not None:
                        self.requests[len(self.stack)] = request
                else:
                    self.activity.fields['destroyed'] = True  # Finished before the new one appeared: replaced.
                self.intent = intent
                self.ids = {}
                self.back = self.back_stack
                self.launch(intent.fields['target'],depth+1)
            if getattr(self,'launching',0):
                # The new activity starts once the running lifecycle callback returns, as on a phone.
                self.after_launch.append(start)
            else:
                start()
            return
        if name=='isFinishing':
            return int(obj.fields.get('finishing',False))
        if name=='isDestroyed' and (obj is self.activity or obj.fields.get('destroyed')):
            return int(obj.fields.get('destroyed',False))
        if name=='finish':
            obj.fields['finishing'] = True
            if self.dialog and self.dialog.kind=='SystemPanel':
                return
            below = next((i for i,entry in enumerate(self.stack) if entry[2] is obj),None)
            if below is not None:
                # An activity under the visible one finished: drop it and keep the visible one.
                del self.stack[below]
                self.requests = {(depth-1 if depth>below+1 else depth):code
                                 for depth,code in self.requests.items() if depth!=below+1}
                obj.fields['destroyed'] = True
                return
            return self.back_stack()
        if owner=='Landroid/app/AlertDialog$Builder;':
            if name.startswith('set'):
                if name=='setItems':
                    values = args[1] if isinstance(args[1],list) else self.text(args[1])
                    if not isinstance(values,list) or len(values)>512:
                        raise ValueError('Unsupported Android dialog item list')
                    obj.children = [child for child in obj.children if child.fields.get('which',-1)<0]
                    for index,label in enumerate(values):
                        obj.children.append(Widget('Button',self.text(label),handler=args[2] or True,
                                                   fields={'which':index}))
                elif name in ('setNegativeButton','setPositiveButton','setNeutralButton'):
                    button = Widget('Button',self.text(args[1]),handler=args[2] or True)
                    button.fields['which'] = {'setPositiveButton':-1,'setNegativeButton':-2,'setNeutralButton':-3}[name]
                    obj.children.append(button)
                else:
                    obj.fields[name] = args[1]
                return obj
            if name=='create':
                return obj
            if name=='show':
                self.custom_ui = True
                self.dialog = obj
                self.back = self.back_stack
                return obj
        if owner=='Landroid/widget/Toast;':
            if name=='makeText':
                return Widget('Toast',self.text(args[1]))
            if name=='show':
                message = obj.fields.get('message')
                if message is not None:
                    obj.text = message.text  # The app may have changed the text through getView.
                self.toast = obj
                return
            if name=='getView':
                # The platform's text toast: a frame holding the message TextView (android.R.id.message).
                if 'view' not in obj.fields:
                    message = Widget('TextView',obj.text,tag=0x0102000b)
                    obj.fields.update(message=message,view=Widget('LinearLayout',children=[message]))
                return obj.fields['view']
            if name=='setText':
                obj.text = self.text(args[1])
                if 'message' in obj.fields:
                    obj.fields['message'].text = obj.text
                return
            if name in ('setGravity','setDuration','setMargin','cancel','setView'):
                if name=='cancel' and self.toast is obj:
                    self.toast = None
                if name=='setView':
                    obj.fields['view'] = args[1]
                    obj.fields.pop('message',None)
                return
        if name=='setChecked':
            obj.fields['checked'] = args[1]
            return
        if name=='setOnCheckedChangeListener':
            obj.fields['checkedListener'] = obj.handler = args[1]
            return
        if name=='setSelected':
            obj.fields['selected'] = args[1]
            return
        if name=='setEnabled':
            obj.fields['enabled'] = args[1]
            return
        if name=='isEnabled' and len(args)==1 and isinstance(obj,Widget):
            return int(bool(obj.fields.get('enabled',1)))  # Views start enabled; android:enabled sets it.
        if name in ('setClickable','setLongClickable','setFocusable') and len(args)==2:
            obj.fields[name[3].lower()+name[4:]] = int(bool(args[1]))
            return
        if name in ('isClickable','isLongClickable','isFocusable') and len(args)==1:
            key = name[2].lower()+name[3:]
            if key in obj.fields:
                return obj.fields[key]
            # Buttons and editable text are clickable by default style; a click listener makes any view clickable.
            from .android_compat import widget_is
            listener = obj.handler if key=='clickable' else obj.fields.get('long')
            return int(bool(listener) or widget_is(obj.kind,'Button') or widget_is(obj.kind,'EditText')
                       or key=='focusable' and widget_is(obj.kind,'TextView') and obj.kind!='TextView')
        if name in ('isInEditMode','performHapticFeedback'):
            return 0
        if owner=='Landroid/graphics/Paint;' and name=='set':
            obj.fields.update(args[1].fields)
            return
        if name in PRESENTATION:
            return
        if owner.startswith('Landroid/media/'):
            if name=='build':
                return Widget(owner.split('$')[0]+';')
            if name in ('setContentType','setUsage','setMaxStreams','setAudioAttributes'):
                return obj
            if name in ('load','play'):
                return 0
        if name=='getCacheDir':
            return Widget('GuestCache')
        return NotImplemented


PRESENTATION = frozenset("""
    setShader setClipChildren setForceDarkAllowed setImportantForAccessibility setFocusable
    setMinimumWidth setMinimumHeight setMinHeight setMinWidth setStateListAnimator
    setSoundEffectsEnabled setOnFocusChangeListener setOnApplyWindowInsetsListener
    requestApplyInsets requestLayout setStatusBarColor setNavigationBarColor setPixel
    setLayoutParams setClickable setKeepScreenOn invalidate postInvalidateOnAnimation
    sendAccessibilityEvent setColor setStyle setStrokeWidth setStrokeCap setStrokeJoin
    setTextAlign setTypeface setAllCaps setVolumeControlStream setLineSpacing
    setAlpha setLetterSpacing setAccessibilityDelegate setAccessibilityLiveRegion
    setMaxLines setMinLines setHintTextColor setFocusableInTouchMode setEllipsize
    setBackground setCornerRadius setShape clearFlags onResume onStop setMovementMethod
    invalidateOutline
""".split())
