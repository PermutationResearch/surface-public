"""Local Android framework state. No host services, permission requests or I/O."""
from .native import Widget
from . import android_device


PROPERTIES = frozenset("""
    setBaselineAligned setDividerDrawable setShowDividers setCanceledOnTouchOutside setDividerPadding
    setAccessibilityHeading setIndeterminate setStroke setForegroundGravity setSize
    setCompoundDrawablesRelativeWithIntrinsicBounds setPaddingRelative setInAnimation setOutAnimation
    setTranslationX setTranslationY setMarginStart setMarginEnd setTooltipText
    setHorizontalScrollBarEnabled setSelector setOnCancelListener setOnDismissListener
    setAnimationCacheEnabled setScrollbarFadingEnabled setVerticalFadingEdgeEnabled
    setTintList setMinWidth setMinHeight setCropToPadding setForeground setElevation
    setAllCaps setEllipsize setError setSelectionAfterHeaderView setButtonDrawable
    setMaxHeight setMaxWidth setAlignWithParent setCompoundDrawableTintList
    setImageResource setImageDrawable setImageBitmap setChoiceMode setMotionEventSplittingEnabled
    setAntiAlias setColorFilter setBackgroundResource setScaleType setTextCursorDrawable
    setTextAlignment setBackgroundTintList setHorizontallyScrolling setTint
    setNavigationBarContrastEnforced setStatusBarContrastEnforced setSystemUiVisibility
    setTextAppearance setTextScaleX setHintTextColor setDividerHeight setDivider
    setTextIsSelectable setSelectAllOnFocus setShowSoftInputOnFocus setButtonTintList
    setGravity setLayoutDirection setTypeface setOutlineProvider setSoftInputMode
    setScrollbarFadingEnabled setVerticalScrollBarEnabled setWidth setHeight setTextDirection
    setTheme setRequestedOrientation setHapticFeedbackEnabled setFillViewport setSingleLine
    setClipToPadding setDecorFitsSystemWindows setFreezesText setBackgroundDrawable setExitTransition
    setEnterTransition setSoftInputMode setDescendantFocusability
    setOnItemLongClickListener setOnItemSelectedListener setOnKeyListener setOnFocusChangeListener
    setOnDismissListener setDescription enableLights enableVibration setShowBadge setLockscreenVisibility
    setLightColor setVibrationPattern setSound setGroup setFocusableInTouchMode setSelectAllOnFocus
    setTextIsSelectable setSaveEnabled setIncludeFontPadding setCompoundDrawablePadding
    setOnScrollChangeListener setOnSystemUiVisibilityChangeListener setScrollBarStyle
""".split())


def manifest_identity(vm):
    """Resolve guest package names and version fields from binary AndroidManifest.xml."""
    from struct import unpack_from
    from .resources import chunks, strings
    app = vm.application
    if 'identity' in app.fields:
        return app.fields['identity']
    meta = {'package':vm.entry_name.rpartition('.')[0]}
    try:
        data = vm.read('AndroidManifest.xml') if vm.read else b''
    except KeyError:
        data = b''
    if data[:2]==bytes((3,0)):
        _,header,doc = next(chunks(memoryview(data)))
        for kind,h,item in chunks(doc,header):
            if kind==1:
                pool = strings(item)
            if kind!=0x102:
                continue
            _,start,stride,count = unpack_from('<IHHH',item,h+4)
            if count>128 or stride<20:
                raise ValueError('Invalid manifest attribute count')
            for i in range(count):
                idx,typ,value = unpack_from('<I7xBI',item,h+start+stride*i+4)
                key = pool(idx)
                if key in ('package','versionCode','versionName'):
                    meta[key] = pool(value) if typ==3 else value
            break
    app.fields['identity'] = meta
    return meta


DANGEROUS = {'android.permission.'+name for name in (
    'READ_CALENDAR','WRITE_CALENDAR','CAMERA','READ_CONTACTS','WRITE_CONTACTS','GET_ACCOUNTS','ACCESS_FINE_LOCATION',
    'ACCESS_COARSE_LOCATION','ACCESS_BACKGROUND_LOCATION','RECORD_AUDIO','READ_PHONE_STATE','READ_PHONE_NUMBERS',
    'CALL_PHONE','ANSWER_PHONE_CALLS','READ_CALL_LOG','WRITE_CALL_LOG','ADD_VOICEMAIL','USE_SIP','BODY_SENSORS',
    'SEND_SMS','RECEIVE_SMS','READ_SMS','RECEIVE_WAP_PUSH','RECEIVE_MMS','READ_EXTERNAL_STORAGE',
    'WRITE_EXTERNAL_STORAGE','ACCESS_MEDIA_LOCATION','ACTIVITY_RECOGNITION','POST_NOTIFICATIONS',
    'READ_MEDIA_IMAGES','READ_MEDIA_VIDEO','READ_MEDIA_AUDIO','NEARBY_WIFI_DEVICES','BLUETOOTH_SCAN',
    'BLUETOOTH_CONNECT','BLUETOOTH_ADVERTISE','UWB_RANGING')}


def requested_permissions(vm):
    """The manifest's <uses-permission> names, in order."""
    from .android_xml import events, START_TAG
    found = []
    for event,tag,attributes,_ in events(vm.read('AndroidManifest.xml')):
        if event==START_TAG and tag in ('uses-permission','uses-permission-sdk-23'):
            name = next((raw for attr,_,_,raw in attributes if attr=='name' and raw),None)
            if name and name not in found:
                found.append(name)
    return found


def application_label(vm):
    """The <application android:label> text, or the package name when the manifest names none."""
    from .android_xml import events, START_TAG
    for event,tag,attributes,_ in events(vm.read('AndroidManifest.xml')):
        if event==START_TAG and tag=='application':
            for attr,kind,value,raw in attributes:
                if attr=='label':
                    return raw if raw else vm.text(value) if kind==1 else str(value)
            break
    return manifest_identity(vm)['package']


def file_size(size, shorter):
    """Formatter.formatFileSize as Android 8 and later write it: units of 1000, kB to PB."""
    value,unit = float(size),'B'
    for name in ('kB','MB','GB','TB','PB'):
        if abs(value)<=900:
            break
        value,unit = value/1000,name
    if unit=='B' or abs(value)>=100 or shorter and abs(value)>=10:
        text = f'{value:.0f}'
    else:
        text = f'{value:.1f}' if shorter and abs(value)>=1 else f'{value:.2f}'
    return text+' '+unit


LABEL_CALLS = {'loadLabel','getApplicationLabel','loadUnsafeLabel','loadIcon','getApplicationIcon','loadDescription',
               'loadLogo','getApplicationLogo','loadUnbadgedIcon','loadBanner','getApplicationBanner'}


def app_label_call(vm, name):
    """Label, icon and description of the app's own package, the only one installed in the session."""
    if name in ('loadLabel','getApplicationLabel','loadUnsafeLabel'):
        return application_label(vm)
    if name in ('loadDescription','loadLogo','getApplicationLogo','loadBanner','getApplicationBanner'):
        return 0  # The manifest names no description, logo or TV banner the session shows.
    return Widget('Drawable')


GET_META_DATA = 0x80
COMPONENT_TAGS = {'application','activity','activity-alias','service','receiver','provider'}


def set_field(vm,obj,name,value):
    """Store a public platform field under every key the app's code reads it by."""
    for image in vm.images:
        for key in image.field_refs.values():
            if key[1]==name and vm.is_kind(obj.kind,key[0]):
                obj.fields[key] = value


def manifest_meta(vm):
    """<meta-data> of each manifest component, keyed by class name ('' for the application)."""
    app = vm.application
    if 'manifest_meta' in app.fields:
        return app.fields['manifest_meta']
    from struct import pack, unpack
    from .android_xml import END_TAG, START_TAG, events, signed
    package = manifest_identity(vm)['package']
    found,stack = {},[]
    try:
        data = vm.read('AndroidManifest.xml') if vm.read else b''
    except KeyError:
        data = b''
    for event,tag,attributes,_ in (events(data) if data[:2]==bytes((3,0)) else ()):
        if event==END_TAG and tag in COMPONENT_TAGS and stack:
            stack.pop()
        if event!=START_TAG:
            continue
        values = {name:(dtype,value,raw) for name,dtype,value,raw in attributes}
        if tag in COMPONENT_TAGS:
            name = values.get('name',(3,0,''))[2] or '' if tag!='application' else ''
            stack.append(package+name if name.startswith('.') else name)
        elif tag=='meta-data' and stack and 'name' in values:
            dtype,value,raw = values.get('value',values.get('resource',(0,0,None)))
            if 'resource' in values and 'value' not in values or dtype==1:
                item = value
            elif raw is not None:
                item = raw
            elif dtype==0x12:
                item = int(bool(value))
            elif dtype==4:
                item = unpack('<f',pack('<I',value))[0]
            else:
                item = signed(value)
            found.setdefault(stack[-1],{})[values['name'][2]] = item
    app.fields['manifest_meta'] = found
    return found


def meta_bundle(vm,component):
    meta = manifest_meta(vm).get(component)
    return Widget('Landroid/os/Bundle;',fields={'bundle':dict(meta)}) if meta else 0


def data_dir(vm):
    return '/data/user/0/'+manifest_identity(vm)['package']


def package_info(vm,kind):
    meta = manifest_identity(vm)
    result = Widget('Landroid/content/pm/'+kind+';')
    for image in vm.images:
        for key in image.field_refs.values():
            owner,name,_ = key
            if owner==result.kind:
                if name=='packageName':
                    result.fields[key] = meta['package']
                elif name in meta:
                    result.fields[key] = meta[name]
                elif kind=='ApplicationInfo' and name in ('dataDir','sourceDir','publicSourceDir','nativeLibraryDir'):
                    result.fields[key] = {'dataDir':data_dir(vm),'nativeLibraryDir':'/data/app/guest/lib/arm64'}.get(
                        name,'/data/app/guest/base.apk')
                elif name=='applicationInfo' and kind=='PackageInfo':
                    result.fields[key] = package_info(vm,'ApplicationInfo')
                elif name in ('requestedPermissions','requestedPermissionsFlags') and kind=='PackageInfo':
                    permissions = requested_permissions(vm)
                    # Runtime permissions are not granted in the session; install-time ones are.
                    result.fields[key] = permissions if name=='requestedPermissions' else [
                        0 if permission in DANGEROUS else 2 for permission in permissions]
    result.fields['version'] = meta.get('versionCode',0)
    return result


def service(vm,owner,name,args,depth):
    value = android_device.invoke(vm,owner,name,args,depth)
    if value is not NotImplemented:
        return value
    obj = args[0] if args else None
    if owner=='Landroid/text/format/Formatter;' and name in ('formatFileSize','formatShortFileSize'):
        return file_size(args[1],name=='formatShortFileSize')
    if name in ('getPackageResourcePath','getPackageCodePath') and len(args)==1:
        return '/data/app/guest/base.apk'  # The same path ApplicationInfo.sourceDir gives.
    if name=='createPackageContext' and len(args)==3 and isinstance(args[1],str):
        if args[1]!=manifest_identity(vm)['package']:
            from .dalvik import GuestException
            raise GuestException('Landroid/content/pm/PackageManager$NameNotFoundException;',
                                 'Application package '+args[1]+' not found')
        return vm.application  # The app's own package: its application context.
    if owner=='Landroid/content/pm/PackageManager;' and name=='getInstallerPackageName':
        if args[1]!=manifest_identity(vm)['package']:
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/IllegalArgumentException;','Unknown package: '+str(args[1]))
        return 0  # Installed from a file, not a store.
    if owner=='Landroid/app/usage/UsageStatsManager;':
        # Usage access is a special permission the session never grants, so queries come back empty.
        if name=='isAppInactive':
            return 0
        if name=='getAppStandbyBucket':
            return 10  # STANDBY_BUCKET_ACTIVE: the app in front.
        if name in ('queryUsageStats','queryConfigurations','queryEventStats'):
            return Widget('Ljava/util/List;')
        if name=='queryAndAggregateUsageStats':
            return Widget('Ljava/util/HashMap;')
        if name in ('queryEvents','queryEventsForSelf'):
            return Widget('Landroid/app/usage/UsageEvents;')
    if owner=='Landroid/app/usage/UsageEvents;' and name=='hasNextEvent':
        return 0
    if name in LABEL_CALLS and owner.startswith('Landroid/content/pm/'):
        other = next((arg for arg in args[1:] if isinstance(arg,str)),None)
        if other is not None and other!=manifest_identity(vm)['package']:
            from .dalvik import GuestException
            raise GuestException('Landroid/content/pm/PackageManager$NameNotFoundException;',other)
        return app_label_call(vm,name)
    if args and owner in ('Landroid/provider/DocumentsContract;','Landroid/content/ContentResolver;',
                           'Landroid/database/Cursor;'):
        from . import android_documents
        result = android_documents.invoke(vm,owner,name,args)
        if result is not NotImplemented:
            return result
    if owner=='Landroid/content/res/Resources;' and name in ('getDimension','getDimensionPixelSize','getDimensionPixelOffset'):
        from .resources import dimension
        if not isinstance(args[1],int) or not args[1]>>24:
            raise ValueError('Unsupported Android dimension resource')
        pixels = dimension(vm.read('resources.arsc'),args[1])
        if name=='getDimension':
            return pixels
        if name=='getDimensionPixelOffset':
            return int(pixels)  # truncates
        size = int(pixels+0.5) if pixels>=0 else -int(-pixels+0.5)
        return size if size or pixels==0 else (1 if pixels>0 else -1)  # Non-zero sizes stay at least one pixel.
    if owner=='Landroid/content/res/Resources;' and name=='getQuantityString':
        from . import java, resources
        template = resources.resource(vm.read('resources.arsc'),args[1],quantity=args[2])
        return template if len(args)==3 else java.invoke('Ljava/lang/String;','format',[template,args[3]])
    if owner=='Landroid/content/pm/PackageManager;' and name=='resolveContentProvider':
        return 0  # No external content providers exported.
    if name=='append' and owner.startswith('Landroid/widget/'):
        if not isinstance(args[1],str) or len(obj.text)+len(args[1])>8192:
            raise ValueError('Unsupported TextView append')
        obj.text += args[1]
        return
    if owner=='Landroid/graphics/Color;' and name in ('red','green','blue','alpha'):
        return obj>>{'red':16,'green':8,'blue':0,'alpha':24}[name]&255
    if owner=='Landroid/view/Window;' and name=='setFeatureInt':
        obj.fields[('feature',args[1])] = args[2]
        if args[1]==7 and isinstance(args[2],int) and args[2]>>24==0x7f and vm.read:
            # FEATURE_CUSTOM_TITLE: the layout replaces the title bar, and its views belong to the activity.
            vm.activity.fields['customTitle'] = vm.inflate(args[2],depth)
        return
    if name=='getProgress':
        return obj.fields.get('setProgress',0)
    if owner=='Landroid/graphics/Paint;' and name=='setXfermode':
        old = obj.fields.get('xfermode',0)
        obj.fields['xfermode'] = args[1]
        return old
    if owner=='Landroid/media/RingtoneManager;' and name=='getRingtone':
        return 0  # No system ringtones in the guest.
    if owner=='Landroid/app/NotificationManager;' and name=='isNotificationListenerAccessGranted':
        return 0
    if owner=='Landroid/app/Dialog;' and name=='dismiss':
        if vm.dialog is obj:
            vm.dialog = None
        return
    if name=='getWindowToken':
        return vm.window.fields.setdefault('token',Widget('Binder'))
    if name in ('addHeaderView','addFooterView') and owner=='Landroid/widget/ListView;':
        obj.children.insert(0 if name=='addHeaderView' else len(obj.children),args[1])
        return
    if ((owner=='Landroid/os/Looper;' and name=='getThread')
            or (owner=='Ljava/lang/Thread;' and name=='currentThread')):
        return vm.application.fields.setdefault('main_thread',Widget('Ljava/lang/Thread;','main'))
    if name=='getFilesDir':
        return vm.application.fields.setdefault('files',Widget('Ljava/io/File;','guest-files'))
    if name=='getApplicationInfo' and owner!='Landroid/content/pm/PackageManager;':
        return package_info(vm,'ApplicationInfo')
    if owner=='Landroid/content/pm/PackageManager;' and name in ('getPackageInfo','getApplicationInfo'):
        if args[1]!=manifest_identity(vm)['package']:
            from .dalvik import GuestException
            raise GuestException('Landroid/content/pm/PackageManager$NameNotFoundException;',
                                 'Requested package unavailable in local Android guest')
        info = package_info(vm,name[3:])
        if name=='getApplicationInfo' and len(args)>2 and isinstance(args[2],int) and args[2]&GET_META_DATA:
            set_field(vm,info,'metaData',meta_bundle(vm,''))
        return info
    if owner=='Landroid/content/pm/PackageInfo;' and name=='getLongVersionCode':
        return obj.fields['version']
    if owner=='Landroid/view/Window;' and name=='setLayout':
        obj.fields['layout'] = tuple(args[1:])
        return
    if owner=='Landroid/view/inputmethod/InputMethodManager;' and name=='getInputMethodWindowVisibleHeight':
        return 0  # The soft keyboard is never on screen in the session.
    if owner=='Landroid/content/pm/PackageManager;' and name=='getActivityInfo':
        component = args[1]
        package = component.fields.get('package') if isinstance(component,Widget) else None
        cls = component.fields.get('class') if isinstance(component,Widget) else None
        if package!=manifest_identity(vm)['package'] or not isinstance(cls,str) or 'L'+cls.replace('.','/')+';' not in vm.guest_owners:
            from .dalvik import GuestException
            raise GuestException('Landroid/content/pm/PackageManager$NameNotFoundException;',str(cls))
        info = package_info(vm,'ActivityInfo')
        set_field(vm,info,'name',cls)
        set_field(vm,info,'applicationInfo',package_info(vm,'ApplicationInfo'))
        if len(args)>2 and isinstance(args[2],int) and args[2]&GET_META_DATA:
            set_field(vm,info,'metaData',meta_bundle(vm,cls))
        return info
    if owner=='Landroid/view/inputmethod/InputMethodManager;' and name=='hideSoftInputFromWindow':
        return int(bool(obj.fields.pop('keyboard',0)))
    if name=='clearFocus':
        obj.fields['focus'] = False
        return
    if owner=='Landroid/app/Dialog;' and name=='setContentView':
        content = vm.inflate(args[1],depth) if isinstance(args[1],int) else args[1]
        obj.children[:] = [content]
        return
    if name=='getBaseContext':
        return vm.application
    if name=='getLocalClassName':
        return vm.entry_name.rsplit('.',1)[-1]
    if owner=='Landroid/app/Dialog;' and name=='show':
        vm.dialog = obj
        vm.custom_ui = True
        vm.back = vm.back_stack
        return
    if name=='registerOnSharedPreferenceChangeListener':
        obj.fields.setdefault(('listeners',),set()).add(args[1])
        return
    if name in ('onSearchRequested','startSearch','triggerSearch') and isinstance(obj,Widget) and vm.is_kind(obj.kind,'Landroid/app/Activity;'):
        return 0 if name=='onSearchRequested' else None  # No system search overlay in the session; nothing launched.
    if name in ('getCurrentTextColor','getTextColors','getCurrentHintTextColor','getHintTextColors'):
        color = int(obj.fields.get('color','#000000')[1:],16) - 0x1000000  # opaque
        if 'Hint' in name:
            color = obj.fields.get('hintColor',-0x6f6f70)  # #ff909090, the platform's default hint grey
        return color if name.startswith('getCurrent') else Widget('ColorStateList',fields={'default':color})
    if name=='getFitsSystemWindows':
        return obj.fields.get('fitsSystemWindows',0)
    if owner=='Landroid/widget/RadioGroup;' and name=='check':
        obj.fields['checkedId'] = args[1]
        for child in obj.children:
            child.fields['checked'] = int(child.tag==args[1])
        return
    if owner=='Landroid/widget/RadioGroup;' and name=='getCheckedRadioButtonId':
        return obj.fields.get('checkedId',-1)
    if owner=='Landroid/os/Process;':
        if name=='myPid':
            return 1  # Single virtual guest process.
        if name=='myUid':
            return 10000
        if name in ('myTid','getThreadPriority','setThreadPriority'):
            # Thread priority changes scheduling only, and the guest clock decides scheduling.
            state = vm.application.fields.setdefault('threadPriority',{})
            if name=='setThreadPriority':
                tid,value = (args[0],args[1]) if len(args)==2 else (1,args[0])
                if not -20<=value<=19:
                    from .dalvik import GuestException
                    raise GuestException('Ljava/lang/IllegalArgumentException;','Priority out of range')
                state[tid] = value
                return None
            if name=='myTid':
                return 1
            return state.get(args[0],0)
    if owner=='Landroid/provider/Settings$Secure;' and name=='getString':
        return obj.fields.get(args[1],0)
    if owner=='Landroid/view/ViewConfiguration;' and name=='getLongPressTimeout':
        return 500
    if owner=='Landroid/location/LocationManager;' and name=='isProviderEnabled':
        return 0
    if owner=='Landroid/graphics/Color;' and name=='luminance':
        def linear(c):
            return c/12.92 if c<=0.04045 else ((c+0.055)/1.055)**2.4
        return sum(f*linear(((obj>>shift)&255)/255) for shift,f in ((16,.2126),(8,.7152),(0,.0722)))
    if owner=='Landroid/content/res/AssetManager;' and name=='open':
        if not isinstance(args[1],str) or '..' in args[1].split('/'):
            raise ValueError('Invalid APK asset path')
        data = vm.read('assets/'+args[1])
        return Widget('InputStream',fields={'data':data,'pos':0})
    if owner=='Ljava/io/InputStream;' and getattr(obj,'kind',None)=='InputStream':
        data,pos = obj.fields['data'],obj.fields['pos']
        if name=='available':
            return len(data)-pos
        if name=='close':
            obj.fields.clear()
            return
        if name=='read':
            if pos==len(data):
                return -1
            if len(args)==1:
                obj.fields['pos'] += 1
                return data[pos]
            start,n = (0,len(args[1])) if len(args)==2 else args[2:4]
            if not 0<=start<=start+n<=len(args[1]):
                raise ValueError('Invalid guest stream destination')
            chunk = data[pos:pos+n]
            args[1][start:start+len(chunk)] = [b if b<128 else b-256 for b in chunk]
            obj.fields['pos'] += len(chunk)
            return len(chunk)
    if owner=='Ljava/lang/Thread;':
        if name=='getDefaultUncaughtExceptionHandler':
            return vm.application.fields.get('uncaught',0)
        if name=='setDefaultUncaughtExceptionHandler':
            vm.application.fields['uncaught'] = obj
            return
    if owner=='Landroid/net/Uri;':
        if name=='withAppendedPath':
            return Widget('Uri',obj.text.rstrip('/')+'/'+args[1])
        if name=='parse':
            return Widget('Uri',obj)
        if name=='getScheme':
            return obj.text.split(':',1)[0] if ':' in obj.text else 0
    if name=='getAssets':
        return vm.application.fields.setdefault('assets',Widget('AssetManager'))
    if name=='getContentResolver':
        return vm.application.fields.setdefault('resolver',Widget('ContentResolver'))
    if name=='getExternalFilesDir':
        return 0  # No external volume is mounted in a session.
    if name=='getLayoutDirection':
        return obj.fields.get('setLayoutDirection',0)
    if name=='generateViewId' and owner=='Landroid/view/View;':
        vm.view_counter = getattr(vm,'view_counter',0)+1
        return vm.view_counter
    if name=='addRule' and owner=='Landroid/widget/RelativeLayout$LayoutParams;':
        obj.fields[args[1]] = args[2] if len(args)>2 else -1
        return
    if name=='getIndexCount' and owner=='Landroid/content/res/TypedArray;':
        return len(obj.fields.get('overrides',{}))
    if name=='onRequestPermissionsResult' and owner=='Landroid/app/Activity;':
        obj.fields['grants'] = dict(zip(args[2],args[3]))
        return
    if name=='setResult' and isinstance(obj,Widget):
        obj.fields['result'] = tuple(args[1:])
        return
    if owner=='Landroid/content/pm/PackageManager;':
        if name in ('queryBroadcastReceivers','queryIntentActivities','queryIntentServices'):
            from .android_resolve import query
            return query(vm,name,args[1],args[2] if len(args)>2 and isinstance(args[2],int) else 0)
        if name=='getComponentEnabledSetting':
            return obj.fields.get(args[1],0)
        if name=='setComponentEnabledSetting':
            obj.fields[args[1]] = args[2]
            return
    if owner in ('Ljava/util/List;','Ljava/util/Collection;') and name=='forEach':
        from .java import array_value
        for child in obj.children[:]:
            vm.invoke((args[1].kind,'accept','V',('Ljava/lang/Object;',)),
                      [args[1],array_value(child)],depth+1,virtual=True)
        return
    if name=='getSystemUiVisibility':
        return obj.fields.get('setSystemUiVisibility',0)
    if name=='getTypeface':
        return obj.fields.get('setTypeface',Widget('Typeface'))
    if name=='getTitle':
        return obj.fields.get('title',vm.name)
    if name=='setTitle' and isinstance(obj,Widget) and not owner.startswith('Landroid/app/AlertDialog'):
        obj.fields['title'] = vm.text(args[1])
        if obj is vm.activity:
            vm.name = obj.fields['title']
        return
    if name=='getLastNonConfigurationInstance':
        return vm.application.fields.get('retained',0)
    if owner=='Landroid/app/Dialog;' and name=='setCancelable':
        obj.fields[name] = args[1]
        return
    if name=='getPackageManager':
        return vm.application.fields.setdefault('packages',Widget('Landroid/content/pm/PackageManager;'))
    if owner=='Landroid/content/pm/PackageManager;':
        if name=='hasSystemFeature':
            return int(args[1]=='android.hardware.touchscreen')
        if name=='getLaunchIntentForPackage':
            if args[1]==vm.entry_name.rpartition('.')[0]:
                return Widget('Intent',fields={'target':'L'+vm.entry_name.replace('.','/')+';'})
            return 0
    if name=='getSystemService':
        builtin = {**android_device.MANAGERS,'alarm':'app/AlarmManager','window':'view/WindowManager','notification':'app/NotificationManager',
                   'accessibility':'view/accessibility/AccessibilityManager',
                   'sensor':'hardware/SensorManager','input_method':'view/inputmethod/InputMethodManager',
                   'device_policy':'app/admin/DevicePolicyManager','role':'app/role/RoleManager',
                   'usagestats':'app/usage/UsageStatsManager','keyguard':'app/KeyguardManager',
                   'biometric':'hardware/biometrics/BiometricManager'}
        cls = args[1]
        if cls in builtin:
            cls = 'Landroid/'+builtin[cls]+';'
        if cls in ('Landroid/'+v+';' for v in builtin.values()):
            return vm.application.fields.setdefault(cls,Widget(cls))
    if owner=='Landroid/app/NotificationChannel;' and name=='<init>':
        obj.fields.update(id=args[1],name=args[2],importance=args[3])
        return
    if owner=='Landroid/app/NotificationManager;':
        if name=='createNotificationChannel':
            obj.fields[args[1].fields['id']] = args[1]
            return
        if name=='getNotificationChannel':
            return obj.fields.get(args[1],0)
    if owner=='Landroid/app/PendingIntent;' and name in ('getBroadcast','getActivity','getService','getForegroundService'):
        _,code,intent,flags = args
        fields = intent.fields
        key = (code,fields.get('target'),fields.get('action'),fields.get('data'),fields.get('type'),
               frozenset(fields.get('categories',())))
        tokens = vm.application.fields.setdefault(('pending',name),{})
        if flags & 0x10000000:  # FLAG_CANCEL_CURRENT
            tokens.pop(key,None)
        if key not in tokens:
            if flags & 0x20000000:  # FLAG_NO_CREATE
                return 0
            tokens[key] = Widget('PendingIntent',fields={'intent':intent})
        elif flags & 0x08000000:  # FLAG_UPDATE_CURRENT
            tokens[key].fields['intent'] = intent
        return tokens[key]
    if owner=='Landroid/app/AlarmManager;' and name=='cancel':
        # Guest only. Scheduling and delivering system alarms remain unsupported.
        obj.fields['alarms'] = [alarm for alarm in obj.fields.get('alarms',[]) if alarm is not args[1]]
        return
    if owner=='Landroid/text/TextUtils;':
        if name=='equals':
            return int(obj==args[1])
        if name=='join':
            items = args[1]
            if isinstance(items,Widget) and items.kind in ('Ljava/util/ArrayList;','ListView'):
                from .java import array_value
                items = [array_value(item) for item in items.children]
            if not isinstance(items,(list,tuple)):
                raise ValueError('Unsupported TextUtils.join collection')
            return obj.join(str(item) for item in items)
    if owner=='Landroid/content/res/Resources;' and name=='getSystem':
        return vm.application.fields.setdefault('system_resources',Widget('Resources'))
    if name in ('registerActivityLifecycleCallbacks','addTextChangedListener'):
        obj.fields.setdefault(name,[]).append(args[1:])
        return
    if name=='requestPermissions':
        permissions,code = args[1:3]
        obj.fields['permissions'] = list(permissions)
        key = obj.kind,'onRequestPermissionsResult','V',('I','[Ljava/lang/String;','[I')
        if key in vm.code:
            vm.invoke(key,[obj,code,permissions,[-1]*len(permissions)],depth+1)
        return
    if owner in ('Landroid/provider/Settings;','Landroid/provider/Settings$System;') and name in ('canWrite','canDrawOverlays'):
        return 0  # The guest may neither change system settings nor draw over host apps.
    if owner in ('Landroid/app/admin/DevicePolicyManager;','Landroid/app/role/RoleManager;'):
        if name in ('isProfileOwnerApp','isDeviceOwnerApp','isAdminActive','isRoleHeld','isRoleAvailable'):
            return 0
    if owner=='Landroid/view/OrientationEventListener;' and isinstance(obj,Widget):
        if name=='canDetectOrientation':
            return 0  # No accelerometer is attached, so no orientation events arrive.
        if name in ('enable','disable','<init>'):
            return None
    if owner=='Landroid/hardware/SensorManager;' and name=='getDefaultSensor':
        return 0  # No physical sensors attached.
    if owner=='Landroid/view/accessibility/AccessibilityManager;' and name=='getEnabledAccessibilityServiceList':
        return Widget('Ljava/util/List;')
    if owner=='Landroid/view/ViewConfiguration;':
        if name=='get':
            return Widget('ViewConfiguration')
        if name=='getTouchSlop':
            return 8
        timeouts = {'getTapTimeout':100,'getDoubleTapTimeout':300,'getJumpTapTimeout':500,'getPressedStateDuration':64,
                    'getKeyRepeatTimeout':500,'getKeyRepeatDelay':50,'getZoomControlsTimeout':3000}
        if name in timeouts:
            return timeouts[name]  # The platform's fixed values.
        scaled = {'getScaledTouchSlop':8,'getScaledMaximumFlingVelocity':8000,'getScaledMinimumFlingVelocity':50,
                  'getScaledPagingTouchSlop':16,'getScaledDoubleTapSlop':100,'getScaledWindowTouchSlop':16,
                  'getScaledEdgeSlop':12,'getScaledFadingEdgeLength':12,'getScaledScrollBarSize':4,
                  'getScaledOverscrollDistance':0,'getScaledOverflingDistance':6,'getScaledHoverSlop':4}
        if name in scaled:
            return scaled[name]  # The platform's dp values at density 1.
    if owner=='Landroid/content/Context;' and name=='obtainStyledAttributes':
        from .android_more import styled_attributes
        return styled_attributes(args)
    if owner=='Landroid/content/res/TypedArray;' and obj.kind=='TypedArray':
        if name=='recycle':
            obj.fields.clear()
            return
        if name=='length':
            return len(obj.fields['ids'])
        if name.startswith('get') and len(args)==3:
            return args[2]  # The guest theme declares no override.
    if name in PROPERTIES and isinstance(obj,Widget):
        obj.fields[name] = args[1] if len(args)==2 else tuple(args[1:]) if len(args)>1 else 1
        return
    if name=='getRequestedOrientation':
        return obj.fields.get('setRequestedOrientation',-1)
    if name in ('getApplication','getApplicationContext'):
        return vm.application
    if name=='getPackageName':
        return manifest_identity(vm)['package']
    if name=='getWindowManager':
        return vm.window.fields.setdefault('manager',Widget('Landroid/view/WindowManager;'))
    if name=='getDefaultDisplay':
        return obj.fields.setdefault('display',Widget('Landroid/view/Display;'))
    if owner=='Landroid/view/Display;':
        if name in ('getMetrics','getRealMetrics'):
            args[1].fields.update(vm.metrics.fields)
            return
        if name in ('getWidth','getHeight','getRotation','getRefreshRate'):
            return {'getWidth':390,'getHeight':844,'getRotation':0,'getRefreshRate':60.}[name]
    if name=='getPreferences':
        return vm.preferences.setdefault(obj.kind,Widget('SharedPreferences'))
    if name in ('checkSelfPermission','checkCallingOrSelfPermission','checkPermission'):
        return -1  # No guest runtime permissions granted.
    if name=='getActionBar':
        return vm.window.fields.setdefault('actionBar',Widget('ActionBar'))
    if name in ('removeAllViews','removeAllViewsInLayout'):
        obj.children.clear()
        return
    if name=='removeView':
        if args[1] in obj.children:
            obj.children.remove(args[1])
        return
    if name=='getChildCount':
        return len(obj.children)
    if name=='getChildAt':
        return obj.children[args[1]] if 0<=args[1]<len(obj.children) else 0
    if name=='runOnUiThread':
        return vm.invoke((args[1].kind,'run','V',()),[args[1]],depth+1,virtual=True)
    if owner=='Landroid/content/Intent;':
        extras = obj.fields.setdefault('extras',{})
        if name=='addFlags':
            obj.fields['flags'] = obj.fields.get('flags',0) | args[1]
            return obj
        if name=='getFlags':
            return obj.fields.get('flags',0)
        if name=='addCategory':
            obj.fields.setdefault('categories',set()).add(args[1])
            return obj
        if name=='setData':
            obj.fields['data'] = args[1]
            return obj
        if name=='putExtra':
            extras[args[1]] = args[2]
            return obj
        if name=='removeExtra':
            extras.pop(args[1],None)
            return
        if name=='hasExtra':
            return int(args[1] in extras)
        if name.startswith('get') and name.endswith('Extra'):
            return extras.get(args[1],args[2] if len(args)>2 else 0)
        if name=='getData':
            return obj.fields.get('data',0)
        if name=='getExtras':
            return extras or 0
    if owner=='Landroid/content/IntentFilter;' and name in ('addAction','addCategory','addDataScheme'):
        obj.fields.setdefault(name,set()).add(args[1])
        return
    if owner=='Landroid/util/SparseArray;':
        if name in ('put','append'):
            obj.fields[args[1]] = args[2]
            return
        if name=='size':
            return len(obj.fields)
        if name=='get':
            return obj.fields.get(args[1],args[2] if len(args)>2 else 0)
    if owner=='Landroid/os/PowerManager$WakeLock;':
        if name in ('acquire','release'):
            obj.fields['held'] = int(name=='acquire')
            return
        if name=='isHeld':
            return obj.fields.get('held',0)
    if owner=='Landroid/content/res/ColorStateList;':
        if name=='valueOf':
            return Widget('ColorStateList',fields={'default':obj})
        if name=='getDefaultColor':
            return obj.fields['default']
    if name=='mutate' and isinstance(obj,Widget):
        obj.fields['mutated'] = True
        return obj
    if owner=='Ljava/util/concurrent/Executors;' and name in (
            'newSingleThreadExecutor','newCachedThreadPool','newFixedThreadPool'):
        return Widget('Ljava/util/concurrent/ExecutorService;',fields={'type':name})
    if owner.startswith('Ljava/util/concurrent/') and name=='submit' and isinstance(args[1],Widget):
        from .java_futures import submit
        task = submit(vm,args[1],args[2] if len(args)>2 else None)
        service(vm,owner,'execute',[obj,task],depth)
        return task
    if owner in POOLS and name=='<init>' and isinstance(obj,Widget):
        obj.fields['type'] = 'pool'  # Pool sizes and queues change only scheduling, which the guest clock decides.
        return
    if owner.startswith('Ljava/util/concurrent/') and name in LIFECYCLE and isinstance(obj,Widget) and (
            obj.kind in POOLS or obj.kind=='Ljava/util/concurrent/ExecutorService;'):
        return lifecycle(vm,obj,name,args)
    if owner.startswith('Ljava/util/concurrent/') and name=='execute':
        if len(vm.pending)>=128:
            raise ValueError('Too many queued guest jobs')
        if isinstance(obj,Widget) and obj.fields.get('shutdown'):
            from .dalvik import GuestException
            raise GuestException('Ljava/util/concurrent/RejectedExecutionException;','Task rejected: executor shut down')
        vm.advance = vm.drain
        if not (isinstance(obj,Widget) and obj.kind=='Ljava/util/concurrent/Executor;') and isinstance(args[1],Widget):
            args[1].fields['background'] = True  # Not the main thread's executor.
            args[1].fields['executor'] = obj
        vm.pending.append((vm.clock,args[1],False))
        return
    if owner=='Ljava/lang/Thread;':
        if name=='<init>':
            obj.fields['task'] = next((v for v in args[1:] if isinstance(v,Widget)),obj)
            return
        if name=='start':
            return service(vm,'Ljava/util/concurrent/Executor;','execute',[obj,obj.fields['task']],depth)
    return NotImplemented


POOLS = {'Ljava/util/concurrent/ThreadPoolExecutor;','Ljava/util/concurrent/ScheduledThreadPoolExecutor;',
         'Ljava/util/concurrent/AbstractExecutorService;'}
LIFECYCLE = ('shutdown','shutdownNow','isShutdown','isTerminated','isTerminating','awaitTermination')


def queued(vm, executor):
    return [entry for entry in vm.pending if isinstance(entry[1],Widget) and entry[1].fields.get('executor') is executor]


def lifecycle(vm, executor, name, args):
    """ExecutorService shutdown: queued tasks still run after shutdown(); shutdownNow() removes and returns them."""
    state = executor.fields
    if name=='shutdown':
        state['shutdown'] = True
        return None
    if name=='shutdownNow':
        state['shutdown'] = True
        waiting = queued(vm,executor)
        vm.pending[:] = [entry for entry in vm.pending if entry not in waiting]
        return [entry[1] for entry in waiting]
    if name=='isShutdown':
        return int(bool(state.get('shutdown')))
    done = bool(state.get('shutdown')) and not queued(vm,executor)
    if name=='isTerminating':
        return int(bool(state.get('shutdown')) and not done)
    if name=='awaitTermination' and not done and state.get('shutdown'):
        vm.drain(0)  # Queued tasks that are due run now; the wait does not advance the guest clock.
        done = not queued(vm,executor)
    return int(done)
