"""Single-process Android guest services. No host device or network access."""
from .native import Widget

SERVICE = 'Landroid/app/Service;'
MANAGERS = {'location':'location/LocationManager','activity':'app/ActivityManager','clipboard':'content/ClipboardManager',
            'shortcut':'content/pm/ShortcutManager','nfc':'nfc/NfcManager',
            'appwidget':'appwidget/AppWidgetManager','power':'os/PowerManager',
            'vibrator':'os/Vibrator','vibrator_manager':'os/VibratorManager'}
VIBRATOR = 'Landroid/os/Vibrator;'
BACK_DISPATCHER = 'Landroid/window/OnBackInvokedDispatcher;'
EFFECT = 'Landroid/os/VibrationEffect;'


def lifecycle(vm,service,name,depth,args=()):
    owner = service.kind
    result,params = ('I',('Landroid/content/Intent;','I','I')) if name=='onStartCommand' else ('V',())
    for _ in range(32):
        key = owner,name,result,params
        if key in vm.code:
            return vm.execute(key,[service,*args],depth+1)
        if name=='<init>' or owner not in vm.parents:
            break
        owner = vm.parents[owner]


def control(vm,target,intent,start,depth,command=True):
    running = vm.application.fields.setdefault('services',{})
    if not start:
        active = running.pop(target,None)
        if active:
            lifecycle(vm,active,'onDestroy',depth)
        return int(active is not None)
    if not isinstance(target,str) or not vm.is_kind(target,SERVICE):
        raise ValueError('Service is not available in the guest')
    if target not in running:
        if len(running)>=32:
            raise ValueError('Too many guest services')
        vm.initialize(target,depth)
        active = Widget(target,fields={'component':Widget('ComponentName',target[1:-1].replace('/','.')),
                                       'startId':0})
        lifecycle(vm,active,'<init>',depth)
        running[target] = active
        try:
            lifecycle(vm,active,'onCreate',depth)
        except Exception:
            running.pop(target,None)
            raise
        if running.get(target) is not active:
            return active.fields['component']  # stopSelf() during onCreate.
    active = running[target]
    if not command:
        return active.fields['component']  # Bound, not started.
    active.fields['startId'] += 1
    lifecycle(vm,active,'onStartCommand',depth,(intent,0,active.fields['startId']))
    return active.fields['component']


def invoke(vm,owner,name,args,depth):
    obj = args[0] if args else None
    state = vm.application.fields
    if name in ('startService','startForegroundService','stopService'):
        return control(vm,args[1].fields.get('target'),args[1],name!='stopService',depth)
    if owner==SERVICE and name in ('onCreate','onDestroy'):
        return  # Empty Android base implementations.
    if name in ('startForeground','stopForeground','stopSelf') and vm.is_kind(obj.kind,SERVICE):
        if name=='startForeground':
            obj.fields['foreground'] = args[1:3]
        elif name=='stopForeground':
            obj.fields.pop('foreground',None)
        elif len(args)==1 or args[1]==obj.fields['startId']:
            control(vm,obj.kind,None,False,depth)
        return
    if owner=='Landroid/app/ActivityManager;' and name=='getRunningServices':
        rows = []
        for active in list(state.get('services',{}).values())[:max(args[1],0)]:
            cls = 'Landroid/app/ActivityManager$RunningServiceInfo;'
            rows.append(Widget(cls,fields={(cls,'service','Landroid/content/ComponentName;'):active.fields['component'],
                                          (cls,'foreground','Z'):int('foreground' in active.fields)}))
        return Widget('Ljava/util/List;',children=rows)
    if owner=='Landroid/content/ComponentName;' and name=='getClassName' and obj.kind=='ComponentName':
        return obj.text
    if owner=='Landroid/content/pm/ShortcutManager;' and name=='getMaxShortcutCountPerActivity':
        return 4
    if owner=='Landroid/os/PowerManager;' and name=='isIgnoringBatteryOptimizations':
        return int(args[1] in state.get('energy_exempt',()))
    if owner=='Landroid/appwidget/AppWidgetManager;':
        if name=='getInstance':
            return state.setdefault(owner,Widget(owner))
        if name=='getAppWidgetIds':
            return []  # No launcher widgets installed.
        if name=='isRequestPinAppWidgetSupported':
            return 0
    if owner=='Landroid/hardware/SensorManager;' and name=='registerListener' and not args[2]:
        return 0  # Cannot register against a missing sensor.
    if owner=='Landroid/nfc/NfcManager;' and name=='getDefaultAdapter':
        return 0
    if owner=='Landroid/content/ClipboardManager;':
        if name in ('addPrimaryClipChangedListener','removePrimaryClipChangedListener'):
            listeners = obj.fields.setdefault('listeners',set())
            if name.startswith('add'):
                listeners.add(args[1])
            else:
                listeners.discard(args[1])
            return
        if name in ('setPrimaryClip','clearPrimaryClip'):
            obj.fields['clip'] = args[1] if len(args)>1 else 0
            for listener in list(obj.fields.get('listeners',())):
                vm.invoke((listener.kind,'onPrimaryClipChanged','V',()),[listener],depth+1,virtual=True)
            return
        if name=='hasPrimaryClip':
            return int(bool(obj.fields.get('clip')))
        if name=='getPrimaryClip':
            return obj.fields.get('clip',0)
    if owner=='Landroid/os/StrictMode;':
        if name=='setThreadPolicy':
            state['policy'] = obj
            return
        if name in ('allowThreadDiskReads','allowThreadDiskWrites','getThreadPolicy'):
            previous = state.setdefault('policy',Widget('ThreadPolicy'))
            if name!='getThreadPolicy':
                state['policy'] = Widget('ThreadPolicy',fields={**previous.fields,name:True})
            return previous
    if owner=='Landroid/os/StrictMode$ThreadPolicy$Builder;':
        if name=='permitAll':
            obj.fields['permitAll'] = True
            return obj
        if name=='build':
            return Widget('ThreadPolicy',fields=obj.fields.copy())
    if owner=='Landroid/media/MediaPlayer;':
        if name=='create' and isinstance(args[1],int):
            asset = vm.text(args[1])
            if not isinstance(asset,str) or not asset.startswith('res/raw') or not vm.read(asset):
                return 0
            return Widget(owner,fields={'asset':asset,'state':'prepared'})
        if name in ('start','pause','stop','release'):
            if obj.fields.get('state')=='release' and name!='release':
                raise ValueError('Released media player')
            obj.fields['state'] = name
            return
        if name=='isPlaying':
            return int(obj.fields.get('state')=='start')
        if name in ('setLooping','setOnCompletionListener'):
            obj.fields[name] = args[1]
            return
    if owner=='Landroid/widget/VideoView;' and isinstance(obj,Widget):
        # Playback state only, as for MediaPlayer: the session decodes no video frames.
        if name in ('setVideoURI','setVideoPath'):
            obj.fields.update(video=args[1],state='prepared')
            return None
        if name in ('start','pause','resume','stopPlayback','suspend'):
            obj.fields['state'] = 'start' if name in ('start','resume') else name
            return None
        if name=='isPlaying':
            return int(obj.fields.get('state')=='start')
        if name in ('canPause','canSeekBackward','canSeekForward'):
            return 1
        if name in ('getCurrentPosition','getBufferPercentage'):
            return 0
        if name=='getDuration':
            return -1  # Unknown until a decoder has read the stream.
        if name in ('seekTo','setMediaController','setOnPreparedListener','setOnCompletionListener',
                    'setOnErrorListener','setOnInfoListener','setAudioFocusRequest'):
            obj.fields[name] = args[1]
            return None
    if owner=='Landroid/speech/tts/TextToSpeech;' and name in ('setPitch','setSpeechRate'):
        from .dalvik import as_float
        rate = as_float(args[1])
        if not rate>0:
            return -1
        obj.fields[name] = rate
        return 0
    if owner=='Landroid/graphics/Typeface;' and name=='createFromAsset':
        path = args[1]
        if '..' in path.split('/') or not vm.read('assets/'+path):
            raise ValueError('Invalid guest font')
        return Widget('Typeface',path)
    if owner=='Landroid/content/Intent;' and name=='setFlags':
        obj.fields['flags'] = args[1]
        return obj
    if owner=='Landroid/net/Uri;' and name=='fromParts':
        from urllib.parse import quote
        suffix = '#'+quote(args[2],safe='') if args[2] else ''
        return Widget('Uri',obj+':'+quote(args[1],safe='')+suffix)
    if owner=='Landroid/appwidget/AppWidgetManager;' and name=='requestPinAppWidget':
        return 0  # No system home or app widget host.
    if owner=='Landroid/os/Process;' and name=='getStartUptimeMillis':
        return 100000
    if owner=='Landroid/app/Notification$Builder;' and name.startswith('set') and len(args)>1:
        obj.fields[name] = args[1:]
        return obj
    if owner=='Landroid/app/Notification$Builder;' and name in ('build','getNotification'):
        return Widget('Notification',fields=obj.fields.copy())
    if owner=='Landroid/os/SystemClock;' and name=='elapsedRealtime':
        return vm.clock
    if owner=='Landroid/speech/tts/TextToSpeech;' and name=='setOnUtteranceProgressListener':
        obj.fields[name] = args[1]
        return 0
    if owner=='Landroid/os/FileObserver;' and name in ('startWatching','stopWatching'):
        obj.fields['watching'] = name=='startWatching'
        return
    if name=='start' and isinstance(obj,Widget) and vm.is_kind(obj.kind,'Ljava/lang/Thread;'):
        if obj.fields.get('started'):
            raise ValueError('Thread already started')
        obj.fields['started'] = True
        from .android_services import service
        return service(vm,'Ljava/util/concurrent/Executor;','execute',[obj,obj.fields.get('task',obj)],depth)
    if owner=='Landroid/text/SpannableStringBuilder;':
        if name=='length':
            return len(obj.text)
        if name=='setSpan':
            obj.fields.setdefault('spans',[]).append(tuple(args[1:]))
            return
    if owner=='Landroid/widget/RadioGroup;' and name=='clearCheck':
        obj.fields['checkedId'] = -1
        for child in obj.children:
            child.fields['checked'] = 0
        return
    if owner=='Landroid/content/pm/ShortcutManager;' and name=='setDynamicShortcuts':
        shortcuts = args[1].children
        if len(shortcuts)>4:
            raise ValueError('Too many dynamic shortcuts')
        obj.fields['shortcuts'] = list(shortcuts)
        return 1
    if owner in (VIBRATOR,'Landroid/os/SystemVibrator;') and isinstance(args[0],Widget):
        # The phone has a vibrator; the session records each request instead of shaking anything.
        if name=='hasVibrator':
            return 1
        if name=='hasAmplitudeControl':
            return 0
        if name in ('vibrate','cancel'):
            args[0].fields.setdefault('vibrations',[]).append(args[1] if name=='vibrate' else 'cancel')
            return None
    if name=='getOnBackInvokedDispatcher' and isinstance(args[0],Widget):
        return args[0].fields.setdefault('backDispatcher',Widget(BACK_DISPATCHER))
    if owner==BACK_DISPATCHER and isinstance(args[0],Widget):
        # Registrations are kept; the session's back key still goes through onBackPressed.
        callbacks = args[0].fields.setdefault('callbacks',[])
        if name=='registerOnBackInvokedCallback':
            callbacks.append((args[1],args[2]))
            return None
        if name=='unregisterOnBackInvokedCallback':
            callbacks[:] = [entry for entry in callbacks if entry[1] is not args[1]]
            return None
    if owner==EFFECT and name in ('createOneShot','createWaveform','createPredefined'):
        return Widget(EFFECT,fields={'kind':name,'values':list(args)})
    if owner=='Landroid/os/VibratorManager;' and name=='getDefaultVibrator':
        return vm.application.fields.setdefault(VIBRATOR,Widget(VIBRATOR))
    if owner=='Landroid/os/Binder;':
        if name=='attachInterface':
            obj.fields['interface'] = args[1]
            obj.fields['descriptor'] = args[2]
            return
        if name=='queryLocalInterface':
            return obj.fields['interface'] if args[1]==obj.fields.get('descriptor') else 0
        if name=='flushPendingCommands':
            return None  # A single process has no pending cross-process commands.
        if name in ('getCallingUid','getCallingPid'):
            return 10000 if name=='getCallingUid' else 1  # Calls come from the app's own process.
        if name=='clearCallingIdentity':
            return 0
        if name=='restoreCallingIdentity':
            return None
    if owner=='Landroid/text/SpannableStringBuilder;' and name=='append':
        part = args[1].text if isinstance(args[1],Widget) else str(args[1])
        if len(args)==4:
            part = part[args[2]:args[3]]
        if len(obj.text)+len(part)>8192:
            raise ValueError('Spannable string exceeds guest limit')
        obj.text += part
        return obj
    if owner=='Landroid/app/Notification$Builder;':
        if name=='<init>':
            if len(args)>2:
                obj.fields['channel'] = args[2]
            return
        if name in ('setSmallIcon','setContentTitle','setContentText','setContentIntent','setOngoing',
                    'setPriority','setCategory','setWhen','setAutoCancel','setShowWhen','setVisibility',
                    'setOnlyAlertOnce','setLocalOnly','setSound','setSilent','setColor','setStyle','setTicker'):
            obj.fields[name] = tuple(args[1:])
            return obj
        if name=='addAction':
            obj.fields.setdefault('actions',[]).append(tuple(args[1:]))
            return obj
        if name in ('build','getNotification'):
            return Widget('Landroid/app/Notification;',fields=obj.fields.copy())
    if owner=='Landroid/app/NotificationManager;':
        if name=='notify':
            obj.fields[tuple(args[1:-1])] = args[-1]
            return
        if name=='cancel':
            obj.fields.pop(tuple(args[1:]),None)
            return
    if name=='setText' and len(args)==2 and getattr(args[1],'kind',None)=='Landroid/text/SpannableStringBuilder;':
        obj.text = args[1].text
        obj.fields['spans'] = list(args[1].fields.get('spans',[]))
        return
    if owner=='Landroid/content/Context;' and name=='getColorStateList':
        from .android_xml import color
        return Widget('ColorStateList',fields={'default':color(vm.read,vm.read('resources.arsc'),args[1])})
    if owner=='Landroid/content/res/AssetManager;' and name=='openFd':
        if not isinstance(args[1],str) or '..' in args[1].split('/'):
            raise ValueError('Invalid APK asset path')
        data = vm.read('assets/'+args[1])
        return Widget('AssetFileDescriptor',fields={'data':data})
    if owner=='Landroid/content/res/AssetFileDescriptor;':
        if name=='close':
            obj.fields.clear()
            return
        if name=='getLength':
            return len(obj.fields['data'])
        if name=='getStartOffset':
            return 0
        if name=='getFileDescriptor':
            return Widget('GuestDescriptor',fields={'data':obj.fields['data']})
        if name=='createInputStream':
            return Widget('InputStream',fields={'data':obj.fields['data'],'pos':0})
    if owner=='Landroid/os/HandlerThread;':
        if name=='start':
            obj.fields['looper'] = Widget('Landroid/os/Looper;',fields={'thread':obj})
            return
        if name=='getLooper':
            return obj.fields.get('looper',0)
        if name in ('quit','quitSafely'):
            return int(bool(obj.fields.pop('looper',None)))
    if owner=='Landroid/os/Looper;' and name=='getThread' and getattr(obj,'fields',{}).get('thread'):
        return obj.fields['thread']
    if owner=='Landroid/content/IntentFilter;' and name=='<init>' and len(args)==2 and isinstance(args[1],str):
        obj.fields['addAction'] = {args[1]}
        return
    if owner=='Landroid/content/Intent;' and name=='setPackage':
        obj.fields['package'] = args[1]
        return obj
    if name=='registerReceiver':
        if args[1]:
            state.setdefault('receivers',[]).append((obj,args[1],args[2]))
        # A sticky broadcast that matches is returned and, with a receiver, delivered at once.
        sticky = next((intent for action,intent in state.get('sticky',{}).items()
                       if action in args[2].fields.get('addAction',())),0)
        if sticky and args[1]:
            key = args[1].kind,'onReceive','V',('Landroid/content/Context;','Landroid/content/Intent;')
            vm.invoke(key,[args[1],obj,sticky],depth+1,virtual=True)
        return sticky
    if name=='unregisterReceiver':
        state['receivers'] = [r for r in state.get('receivers',[]) if r[:2]!=(obj,args[1])]
        return
    if name=='removeStickyBroadcast':
        state.get('sticky',{}).pop(args[1].fields.get('action'),None)
        return
    if name=='sendStickyBroadcast':
        action = args[1].fields.get('action')
        if isinstance(action,str):
            if len(state.setdefault('sticky',{}))>=64 and action not in state['sticky']:
                raise ValueError('Too many sticky broadcasts')
            state['sticky'][action] = args[1]
        name = 'sendBroadcast'
    if name=='sendBroadcast':
        from .android_services import manifest_identity
        intent = args[1]
        if intent.fields.get('package') and intent.fields['package']!=manifest_identity(vm)['package']:
            return
        for context,receiver,filters in list(state.get('receivers',[])):
            if intent.fields.get('action') not in filters.fields.get('addAction',()):
                continue
            if not intent.fields.get('categories',set()).issubset(filters.fields.get('addCategory',())):
                continue
            key = receiver.kind,'onReceive','V',('Landroid/content/Context;','Landroid/content/Intent;')
            vm.invoke(key,[receiver,context,intent],depth+1,virtual=True)
        return
    if owner=='Ljava/util/concurrent/TimeUnit;' and name=='toMillis':
        scale = {'DAYS':86400000,'HOURS':3600000,'MINUTES':60000,'SECONDS':1000,'MILLISECONDS':1}
        if obj in scale:
            return max(-(1<<63),min((1<<63)-1,args[1]*scale[obj]))
    if owner=='Landroid/os/Handler;' and name=='postDelayed':
        if len(vm.pending)>=128:
            raise ValueError('Too many guest callbacks')
        vm.advance = vm.drain
        vm.pending.append((vm.clock + max(0,args[-2]),args[1],False))
        return 1
    if owner=='Ljava/lang/StringBuilder;' and name=='length':
        return len(obj.text)
    if owner=='Landroid/view/inputmethod/InputMethodManager;' and name=='showSoftInput':
        obj.fields['keyboard'] = args[1]
        return 1
    if name=='setUncaughtExceptionHandler' and vm.is_kind(obj.kind,'Ljava/lang/Thread;'):
        obj.fields['uncaught'] = args[1]
        return
    if owner=='Landroid/provider/MediaStore$Images$Media;' and name=='getContentUri':
        if obj in ('external','internal','external_primary'):
            return Widget('Uri',f'content://media/{obj}/images/media')
    if owner=='Ljava/util/TimeZone;' and name=='getDefault':
        return Widget('TimeZone','UTC')
    if getattr(obj,'kind',None)=='TimeZone':
        if name=='getID':
            return obj.text
        if name in ('getRawOffset','getOffset'):
            return 0
    if name=='getInputType' and owner.startswith('Landroid/widget/'):
        return obj.fields.get('inputType',2 if obj.numeric else 1)
    if name=='setInputType' and owner.startswith('Landroid/widget/'):
        obj.fields['inputType'] = args[1]
        obj.numeric = args[1]&15==2
        return
    if owner=='Landroid/text/method/DigitsKeyListener;':
        if name=='getInstance':
            return digits_listener(args)
        if name=='getInputType' and isinstance(obj,Widget):
            return obj.fields['inputType']
        if name=='getAcceptedChars' and isinstance(obj,Widget):
            return list(obj.fields['accepted'])
    if name in ('setFilters','getFilters') and owner.startswith('Landroid/widget/') and isinstance(obj,Widget):
        if name=='getFilters':
            return list(obj.fields.get('inputFilters',()))
        obj.fields['inputFilters'] = list(args[1]) if isinstance(args[1],list) else []
        return
    if name in ('setKeyListener','getKeyListener') and owner.startswith('Landroid/widget/') and isinstance(obj,Widget):
        if name=='getKeyListener':
            return obj.fields.get('keyListener',0)
        obj.fields['keyListener'] = args[1]
        if isinstance(args[1],Widget) and 'inputType' in args[1].fields:
            obj.fields['inputType'] = args[1].fields['inputType']
            obj.numeric = args[1].fields['inputType']&15==2
        return
    if owner=='Landroid/media/ToneGenerator;':
        if name=='startTone':
            obj.fields['tone'] = args[1:]
            return 1
        if name in ('stopTone','release'):
            obj.fields.pop('tone',None)
            return
    if owner=='Landroid/provider/Settings$Secure;' and name=='getInt' and len(args)==3:
        return int(obj.fields.get(args[1],args[2]))
    if owner=='Landroid/app/NotificationManager;':
        active = obj.fields.setdefault(('posted',),{})
        if name=='getActiveNotifications':
            return list(active.values())
        if name=='cancelAll':
            active.clear()
            return
        if name=='cancel':
            active.pop(tuple(args[1:]),None)
            return
        if name=='notify':
            active[tuple(args[1:-1])] = Widget('StatusBarNotification',fields={'notification':args[-1]})
            return
    if owner=='Landroid/app/NotificationManager;' and name=='deleteNotificationChannel':
        obj.fields.pop(args[1],None)
        return
    if owner=='Landroid/app/Activity;' and name=='setIntent' and obj is vm.activity:
        vm.intent = args[1]
        return
    if owner=='Landroid/content/ContentResolver;':
        if name=='registerContentObserver':
            obj.fields.setdefault('observers',[]).append((args[1].text,args[2],args[3]))
            return
        if name=='unregisterContentObserver':
            obj.fields['observers'] = [r for r in obj.fields.get('observers',[]) if r[2] is not args[1]]
            return
    if owner=='Landroid/os/Environment;' and name=='isExternalStorageManager':
        return 0  # No guest has access to shared storage.
    if owner=='Landroid/app/Notification$BigTextStyle;' and name=='bigText':
        obj.fields['text'] = args[1]
        return obj
    return NotImplemented


def digits_listener(args):
    """DigitsKeyListener.getInstance: the characters a numeric field accepts, and its input type."""
    values = [v for v in args if not isinstance(v,Widget)]  # A leading Locale changes nothing for English.
    if values and isinstance(values[0],str):
        return Widget('Landroid/text/method/DigitsKeyListener;',fields={'accepted':values[0],'inputType':2})
    sign,decimal = (values+[0,0])[:2]
    accepted = '0123456789'+('-+' if sign else '')+('.' if decimal else '')
    kind = 2|(0x1000 if sign else 0)|(0x2000 if decimal else 0)  # TYPE_CLASS_NUMBER with its flags.
    return Widget('Landroid/text/method/DigitsKeyListener;',fields={'accepted':accepted,'inputType':kind})
