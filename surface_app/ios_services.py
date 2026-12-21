"""Guest Foundation and device services. No access to host hardware."""
import re
import time

from .arm_memory import STACK, bits, double, read, write
from .native import Widget, signed
from .ios_terminal import terminal


def vector(v, *values):
    for i, value in enumerate(values):
        v[i] = bits(value), 0
    return 0


def cstring(image, address):
    if isinstance(address, str):
        return address
    if address < STACK:
        pos = image.offset(address)
        return image.data[pos:image.data.index(0, pos, pos+4096)].decode('utf-8')
    out = bytearray()
    for i in range(16384 if getattr(image,"gpu",None) else 4096):
        b = read(image, address+i, 1) & 255
        if not b:
            return out.decode('utf-8')
        out.append(b)
    raise ValueError('Unterminated guest string')


def extern(image, call, r, v):
    if call == '_memset_pattern4':
        if not 0 <= r[2] <= 1048576:
            raise ValueError('Guest fill too large')
        pattern = [read(image,r[1]+i,1) for i in range(4)]
        for i in range(r[2]):
            write(image,r[0]+i,pattern[i%4],1)
        return 0
    if call == '_CFAbsoluteTimeGetCurrent':
        return vector(v,time.time()-978307200.)

    if call == '_NSClassFromString':
        name = image.text(r[0])
        return next((address for address,cls in image.classes.items() if cls==name),0)
    if call in ('_dlsym','_MTLCreateSystemDefaultDevice'):
        return 0
    if call in ('___memcpy_chk','_memcpy','_memmove'):
        count = r[2]
        if not 0 <= count <= 32768 or (call == '___memcpy_chk' and count>r[3]):
            raise ValueError('Guest copy exceeds buffer')
        data = [read(image,r[1]+i,1) for i in range(count)]
        for i,byte in enumerate(data):
            write(image,r[0]+i,byte,1)
        return r[0]
    if call == '_objc_retainBlock':
        return copy_block(image,r[0])
    if call == '_objc_autorelease':
        return r[0]

    if call in ('_objc_autoreleasePoolPush','_objc_autoreleasePoolPop'):
        return 0

    if call == '_CGRectEqualToRect':
        return int(v[:4] == v[4:8])

    if call in ('_fsync','_ftruncate'):
        return 0
    if call in ('_dispatch_async','_dispatch_after'):
        import heapq
        delay, raw = (0,r[1]) if call=='_dispatch_async' else (r[0],r[2])
        queue = vars(image).setdefault('pending',[])
        when = getattr(image,'virtual_time',0)+delay
        if len(queue)>=1024:
            raise ValueError('Guest dispatch queue full')
        heapq.heappush(queue,(when,copy_block(image,raw)))
        return 0
    if call=='_CAFrameRateRangeMake':
        return 0
    if call in ('_objc_initWeak','_objc_storeWeak','_objc_copyWeak'):
        image.memory[r[0]] = read(image,r[1]) if call == '_objc_copyWeak' else r[1]
        return image.memory[r[0]]
    if call == '_objc_destroyWeak':
        image.memory.pop(r[0],None)
        return 0
    if call == '_objc_loadWeakRetained':
        return read(image,r[0])
    if call.startswith('_CTFontGet'):
        # Approximate metrics for Surface's fixed-width display cells.
        size = r[0].fields.get('size',14)
        if call == '_CTFontGetGlyphsForCharacters' and r[3] == 1:
            image.memory[r[2]] = read(image,r[1],2)
            return 1
        if call == '_CTFontGetAdvancesForGlyphs' and r[4] == 1:
            image.memory[r[3]] = bits(size*.6)
            image.memory[r[3]+8] = 0
            return vector(v,size*.6)
        metric = {'_CTFontGetAscent':.8,'_CTFontGetDescent':.2,'_CTFontGetLeading':.1}.get(call)
        if metric is not None:
            return vector(v,size*metric)
    if call == '_CACurrentMediaTime':
        return vector(v,time.monotonic())
    if call == '_usleep' and getattr(image,'gpu',None):
        # Yield while the GPU completes asynchronous occlusion queries.
        if not 0 <= r[0] <= 10000:
            raise ValueError('Guest GPU wait exceeds 10 ms')
        time.sleep(r[0]/1_000_000)
        return 0
    if call == '_sysctlbyname':
        # Expose only the virtual machine identifier, never host state.
        if cstring(image,r[0]) != 'hw.machine' or not r[2] or r[3]:
            return -1
        value = b'Surface\0'
        if r[1]:
            if read(image,r[2]) < len(value):
                return -1
            for i, byte in enumerate(value):
                write(image,r[1]+i,byte,1)
        image.memory[r[2]] = len(value)
        return 0
    if call in ('_IOHIDEventSystemClientCreate','_IOHIDEventSystemClientCreateWithType'):
        return 0
    return terminal(image,call,r,cstring)


def format_string(image, fmt, params):
    values = iter(params)
    def replace(match):
        if match[0] == '%%':
            return '%'
        value = next(values, None)
        if value is None:
            raise ValueError('Missing format argument')
        style, length, spec = match.groups()
        if spec == '@':
            return image.text(value)
        if spec == 's':
            return cstring(image,value) if value else '(null)'
        if spec in 'fge':
            value = double(value)
        elif spec in 'di':
            value = signed(value,64 if length else 32)
        else:
            value &= (1<<(64 if length else 32))-1
        return ('%'+style+spec) % value
    result = re.sub(r'%%|%([+ 0#-]{0,2}\d{0,2}(?:\.\d{1,2})?)(l{0,2}|z)([@sdifgeuxX])',replace,fmt)
    if len(result)>16384:
        raise ValueError('Formatted string too long')
    return result


def send(image, selector, r, v, params=()):
    obj, arg = r[0], r[2]
    if selector == 'filterWithName:' and obj=='CIFilter':
        return 0
    if selector == 'imageWithColor:' and obj=='CIImage':
        return 0
    if selector == 'contextWithOptions:' and obj=='CIContext':
        return 0
    if selector in ('setPreferredFramesPerSecond:', 'dequeueReusableCellWithIdentifier:', 'setAccessoryType:'):
        return 0
    if selector in ('textLabel','detailTextLabel'):
        cell = image.widget(obj)
        if selector not in cell.fields:
            cell.fields[selector] = Widget('UILabel')
            cell.children.append(cell.fields[selector])
        return cell.fields[selector]
    if selector == 'setCurrentContext:' and obj=='EAGLContext':
        return int(not arg)
    if selector == 'arrayWithArray:':
        from .foundation import array
        return list(array(image,arg))
    if selector == 'isOperatingSystemAtLeastVersion:':
        return 0
    if selector == 'dataWithLength:':
        if not 0 <= arg <= 8*1024*1024:
            raise ValueError('Guest allocation too large')
        addr = image.next_addr
        image.next_addr += arg+8
        return Widget('NSMutableData',fields={'bytes':addr,'length':arg})
    if selector in ('bytes','mutableBytes') and isinstance(obj,Widget):
        return obj.fields['bytes']
    if selector in ('initWithAPI:', 'initWithAPI:sharegroup:') and obj.kind=='EAGLContext':
        return 0 # No OpenGL ES device in this runtime.
    if selector == 'reloadRowsAtIndexPaths:withRowAnimation:':
        return 0
    if selector in ('performWithoutAnimation:', 'animateWithDuration:animations:'):
        from .arm64 import execute
        return execute(image,read(image,arg+16),[arg],image.callback_depth+1)
    if selector == 'window':
        return image.root
    if selector == 'navigationController':
        return Widget('UINavigationController')
    if selector == 'cellForRowAtIndexPath:':
        return 0
    if selector in ('setIdleTimerDisabled:', 'reloadData','scrollToRowAtIndexPath:atScrollPosition:animated:'):
        return 0
    if selector == 'indexPathForRow:inSection:':
        return Widget('NSIndexPath',fields={'row':arg,'section':r[3]})
    if selector == 'indexPathsForVisibleRows':
        return []
    if selector == 'state' and isinstance(obj,Widget) and obj.kind=='CBCentralManager':
        return 2 # CBManagerStateUnsupported
    if selector == 'systemTealColor':
        return '#30b0c7'
    if selector == 'integerValue':
        if isinstance(obj,int) and read(image,obj)=='NSConstantIntegerNumber':
            return read(image,obj+16)
        return int(image.text(obj))
    if selector == 'authorization':
        return 2
    if selector == 'stringByReplacingOccurrencesOfString:withString:':
        return image.text(obj).replace(image.text(arg),image.text(r[3]))
    if selector == 'stringByAppendingString:':
        return image.text(obj)+image.text(arg)
    if selector == 'initWithFormat:arguments:':
        return format_string(image,image.text(arg),(read(image,r[3]+8*i) for i in range(32)))
    if selector == 'description' and isinstance(obj,Widget) and obj.kind == 'NSDate':
        return time.strftime('%Y-%m-%d %H:%M:%S +0000',time.gmtime())
    if selector == 'removeAllObjects':
        obj.clear()
        return 0
    if selector in ('startUpdatingLocation','stopUpdatingLocation','startUpdatingHeading',
                    'stopUpdatingHeading','stopAccelerometerUpdates','stopGyroUpdates',
                    'stopDeviceMotionUpdates','stopMagnetometerUpdates','stopRelativeAltitudeUpdates',
                    'stopPedometerUpdates','stopActivityUpdates','setPreferredFrameRateRange:'):
        return 0
    if selector in ('doubleForKey:', 'setDouble:forKey:'):
        key = image.text(arg)
        prefs = vars(image).setdefault('preferences',{})
        if selector == 'doubleForKey:':
            return vector(v,prefs.get(key,0.0))
        prefs[key] = double(v[0][0])
        return 0
    if selector == 'localizedStringForKey:value:table:':
        return image.text(r[3]) or image.text(arg)
    if selector == 'initWithFrame:style:':
        obj.fields['frame'] = tuple(double(t[0]) for t in v[:4])
        return obj
    if selector == 'safeAreaLayoutGuide':
        return Widget('UILayoutGuide')
    if selector == 'countByEnumeratingWithState:objects:count:' and isinstance(obj, (list,dict)):
        pos = read(image,arg)
        batch = list(obj)[pos:pos+min(r[4],512)]
        image.memory[arg] = pos+len(batch)
        image.memory[arg+8] = r[3]
        image.memory[arg+16] = arg+24
        for i, item in enumerate(batch):
            image.memory[r[3]+i*8] = item
        return len(batch)
    if selector == 'numberWithInt:':
        return str(arg)
    if selector == 'infoDictionary':
        return getattr(image, 'info_dictionary', {})
    if selector == 'objectForInfoDictionaryKey:':
        return getattr(image, 'info_dictionary', {}).get(image.text(arg), 0)
    if selector == 'stringWithUTF8String:':
        return cstring(image, arg) if arg else 0
    if selector == 'date':
        return Widget('NSDate', fields={'timestamp':time.monotonic()})
    if selector == 'timeIntervalSinceNow':
        return vector(v, obj.fields['timestamp']-time.monotonic())
    if selector in ('mainBundle','mainRunLoop','mainQueue','defaultCenter','currentDevice',
                    'processInfo','sharedInstance','sharedApplication',
                    'capabilitiesForHardware','traitCollection','currentRoute'):
        return Widget(obj if isinstance(obj,str) else selector)
    if selector == 'systemVersion':
        return 'Surface virtual device'
    if selector == 'systemName':
        return 'Surface'
    if selector in ('model','localizedModel'):
        return 'Surface simulator'
    return device(image,selector,r,v)


def device(image,selector,r,v):
    obj = r[0]
    if selector in ('setMagnetometerUpdateInterval:', 'setProximityMonitoringEnabled:',
                    'setBatteryMonitoringEnabled:', 'beginGeneratingDeviceOrientationNotifications',
                    'endGeneratingDeviceOrientationNotifications','requestWhenInUseAuthorization',
                    'setHeadingFilter:', 'setDesiredAccuracy:', 'setMaximumNumberOfTouches:',
                    'setEdges:', 'requireGestureRecognizerToFail:', 'setDelaysContentTouches:',
                    'addObserver:selector:name:object:', 'addObserver:forKeyPath:options:context:',
                    'removeObserver:forKeyPath:context:', 'addTimer:forMode:', 'addToRunLoop:forMode:',
                    'beginUpdates','endUpdates', 'invalidate', 'setAdjustsFontSizeToFitWidth:',
                    'setTranslatesAutoresizingMaskIntoConstraints:', 'activateConstraints:',
                    'setDelegate:', 'setScroller:', 'impactOccurred','notificationOccurred:',
                    'selectionChanged','setSeparatorStyle:', 'setAlwaysBounceVertical:',
                    'setUserInteractionEnabled:', 'setClipsToBounds:', 'setAutoresizingMask:',
                    'setShadowOpacity:', 'setShadowRadius:', 'setOpaque:', 'setNeedsDisplay',
                    'setContentMode:', 'setContentsGravity:', 'setDataSource:', 'setMultipleTouchEnabled:', 'setBounces:', 'setTitleColor:forState:'):
        return 0
    if selector in ('isProximityMonitoringEnabled','proximityState','batteryState',
                    'isInputAvailable','isRelativeAltitudeAvailable','isStepCountingAvailable',
                    'isActivityAvailable','isMagnetometerAvailable','locationServicesEnabled',
                    'headingAvailable','supportsHaptics','supportsAudio','magnetometerData',
                    'isLowPowerModeEnabled','thermalState','forceTouchCapability','applicationState',
                    'setActive:error:','setActive:withOptions:error:','setCategory:error:',
                    'setCategory:withOptions:error:', 'setAllowHapticsAndSystemSoundsDuringRecording:error:'):
        return 0
    if selector == 'batteryLevel':
        v[0] = (0xbf800000,0) # UIDevice float -1 = unavailable
        return 0
    if selector == 'recordPermission':
        return int.from_bytes(b'deny','big')
    if selector in ('authorizationStatusForMediaType:', 'authorizationStatus'):
        return 2
    if selector in ('devices','inputs','outputs'):
        return []
    if selector in ('initWithDelegate:queue:options:', 'initWithStyle:'):
        return obj
    if selector == 'discoverySessionWithDeviceTypes:mediaType:position:':
        return Widget('AVCaptureDeviceDiscoverySession')
    if selector == 'timerWithTimeInterval:target:selector:userInfo:repeats:':
        timer = Widget('NSTimer', handler=image.selector(r[3]))
        if r[2] == image.controller and getattr(image,'motion',False):
            image.root.fields['sensor_tick'] = timer.handler
        return timer
    if selector == 'displayLinkWithTarget:selector:':
        return Widget('CADisplayLink', handler=image.selector(r[3]))
    if selector == 'availableAttitudeReferenceFrames':
        return 1
    if selector == 'orientation':
        width,height = image.dimensions
        return 1 if height >= width else 3
    if selector == 'maximumFramesPerSecond':
        return 60
    if selector == 'nativeScale':
        return vector(v,2.)
    if selector == 'nativeBounds':
        return vector(v,0,0,*(2*n for n in image.dimensions))
    if selector in ('brightness','currentTime'):
        return vector(v,0.)
    if selector in ('systemFontOfSize:weight:','monospacedSystemFontOfSize:weight:', 'boldSystemFontOfSize:'):
        return Widget('UIFont', fields={'size':double(v[0][0])})
    if selector == 'tertiarySystemFillColor':
        return '#e4e4ea'
    if selector == 'titleLabel':
        return obj.fields.setdefault('titleLabel',Widget('UILabel'))
    if selector.endswith('Anchor') or selector == 'layoutMarginsGuide':
        return Widget('NSLayoutAnchor')
    if selector.startswith('constraint') and 'EqualTo' in selector:
        return Widget('NSLayoutConstraint')
    return NotImplemented


def copy_block(image, block):
    """Keep Objective-C block captures alive after the originating frame returns."""
    if not isinstance(block,int) or not STACK <= block < 2*STACK:
        return block
    desc = read(image,block+24)
    size = read(image,desc+8)
    if not 32<=size<=2048:
        raise ValueError('Invalid block descriptor')
    copy = image.next_addr
    image.next_addr += (size+15)&~15
    for offset in range(0,size,8):
        image.memory[copy+offset] = read(image,block+offset)
    return copy


def drain(image, deadline=None):
    """Deliver posted guest callbacks in virtual-time order, without sleeping."""
    import heapq
    from .arm64 import execute
    pending = vars(image).setdefault('pending',[])
    saved = image.budget
    gpu = getattr(image,'gpu',None)
    live = gpu and gpu.live
    try:
        if live:
            gpu.resume()
        image.budget = 8_000_000 if getattr(image,'gpu',None) else 1_000_000
        for _ in range(1024):
            if getattr(image,'frame_sources',None):
                from .metal_views import advance
                if live:
                    # Ordinary dispatch work may fast-forward the clock before
                    # the next animation starts. Never rewind it across batches.
                    if deadline is None or getattr(image,'virtual_time',0)>deadline:
                        return
                    advance(image,min(deadline,pending[0][0]) if pending else deadline)
                    if image.frame_sources and (not pending or pending[0][0] > deadline):
                        image.virtual_time = deadline
                        return
                elif pending:
                    advance(image,pending[0][0])
            if not pending:
                return
            image.virtual_time,block = heapq.heappop(pending)
            execute(image,read(image,block+16),[block],1)
        if pending:
            raise ValueError('Guest callback limit exceeded')
    finally:
        image.budget = saved
        if live and getattr(image,'frame_sources',None):
            gpu.suspend()
        elif gpu:
            gpu.close()
