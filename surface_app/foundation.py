"""Guest ABI bridges for Foundation collections, method calls, UI objects and media.

Pointers refer only to interpreter memory. Return NotImplemented for unknown services
so the next handler can handle them or surface an explicit compatibility error.
"""
from .native import Widget
from .arm_memory import read, write as store


def external(image, call, r, v, params):
    if call.startswith('_objc_setProperty_'):
        if call.endswith('_copy'):
            from .ios_services import copy_block
            r[2] = copy_block(image,r[2])
        image.memory[r[0]+r[3]] = r[2]
        return 0
    if call in ('_realloc','_malloc','_calloc'):
        n = r[1] if call=='_realloc' else r[0]*r[1] if call=='_calloc' else r[0]
        if n>8*1024*1024:
            raise ValueError('Guest allocation too large')
        if call=='_realloc' and r[0]:
            return r[0]
        addr = image.next_addr
        image.next_addr += 8*1024*1024
        return addr
    if call=='_free':
        return 0
    if call in ('_CGAffineTransformMakeTranslation','_CGAffineTransformMakeScale'):
        from .apple_frameworks import write
        from .arm_memory import double
        a,b = double(v[0][0]),double(v[1][0])
        write(image,r[8],(1,0,0,1,a,b) if call.endswith('Translation') else (a,0,0,b,0,0))
        return 0
    if call in ('_CGAffineTransformRotate','_CGAffineTransformScale','_CGAffineTransformTranslate'):
        from .apple_frameworks import write
        from .arm_memory import double
        from math import sin,cos
        a,b,c,d,x,y = (double(read(image,r[0]+8*i)) for i in range(6))
        u,w = double(v[0][0]),double(v[1][0])
        if call.endswith('Rotate'):
            co,si = cos(u),sin(u)
            a,b,c,d = a*co+c*si,b*co+d*si,c*co-a*si,d*co-b*si
        elif call.endswith('Scale'):
            a,b,c,d = a*u,b*u,c*w,d*w
        else:
            x,y = x+a*u+c*w,y+b*u+d*w
        write(image,r[8],(a,b,c,d,x,y))
        return 0
    if call in ('_vsnprintf','_snprintf'):
        from .ios_services import cstring,format_string
        args = items(image,r[3],16) if call=='_vsnprintf' else params
        buf = format_string(image,cstring(image,r[2]),args).encode()
        if r[1]:
            for i,byte in enumerate(buf[:r[1]-1]+bytes(1)):
                store(image,r[0]+i,byte,1)
        return len(buf)
    if call=='_CMTimeGetSeconds':
        from .apple_frameworks import vectors
        return vectors(v,read(image,r[0])/1000)
    if call=='_dispatch_queue_create':
        return Widget('dispatch_queue')
    if call=='__dyld_get_shared_cache_range':
        if r[0]:
            image.memory[r[0]] = 0
        return 0
    if call in ('_strcmp','_strncmp'):
        from .ios_services import cstring
        a,b = cstring(image,r[0]),cstring(image,r[1])
        if call=='_strncmp':
            a,b = a[:r[2]],b[:r[2]]
        return (a>b)-(a<b)
    if call=='_strstr':
        from .ios_services import cstring
        text = cstring(image,r[0])
        offset = text.find(cstring(image,r[1]))
        if offset<0:
            return 0
        return text[offset:] if isinstance(r[0],str) else r[0]+offset
    if call=='___chkstk_darwin':
        return r[0]
    if call=='__dyld_image_count':
        return 0
    if call in ('_IOServiceMatching','_IOServiceGetMatchingService','_IORegistryEntryFromPath',
                '_IORegistryEntryCreateCFProperty','_IOObjectRelease','_MTLCopyAllDevices'):
        return 0
    if call in ('_IOServiceGetMatchingServices','_IORegistryEntryGetProperty'):
        return -1
    if call=='_IOIteratorNext':
        return 0
    if call in ('_objc_getClass','_objc_lookUpClass'):
        from .ios_services import cstring
        name = cstring(image,r[0])
        return next((key for key,cls in image.classes.items() if cls==name),0)
    if call in ('_objc_getProtocol','_protocol_copyMethodDescriptionList','_class_getInstanceMethod',
                '_protocol_getMethodDescription','_class_conformsToProtocol','_objc_getMetaClass'):
        return 0
    if call=='__Block_object_dispose':
        return 0
    if call=='__Block_object_assign':
        image.memory[r[0]] = r[1]
        return 0
    if call=='_dispatch_semaphore_create':
        return Widget('semaphore',fields={'count':r[0]})
    if call=='_dispatch_semaphore_signal':
        r[0].fields['count'] += 1
        return 0
    if call=='_dispatch_semaphore_wait':
        if not r[0].fields['count']:
            return 1
        r[0].fields['count'] -= 1
        return 0
    if call=='_NSSearchPathForDirectoriesInDomains':
        return ['/Documents']
    if call=='_NSTemporaryDirectory':
        return '/tmp'
    # Guest log descriptors discard writes. No host paths or signal handlers.
    if call in ('_bzero','_memset'):
        from .arm_memory import write
        count = r[1] if call=='_bzero' else r[2]
        byte = 0 if call=='_bzero' else r[1]
        if not 0<=count<=65536:
            raise ValueError('Guest memory fill too large')
        for i in range(count):
            write(image,r[0]+i,byte,1)
        return r[0]
    if call=='_open':
        return 3
    if call=='_write':
        return r[2]
    if call in ('_objc_sync_enter','_objc_sync_exit','_close','_NSLog','_sigaction','_signal','_sigaltstack','_NSSetUncaughtExceptionHandler',
                '_dispatch_source_set_event_handler','_dispatch_source_set_timer','_dispatch_resume'):
        return 0
    if call in ('_dispatch_get_global_queue','_dispatch_source_create','_CGColorSpaceCreateWithName'):
        return Widget(call)
    if call=='_dispatch_time':
        return r[0]+r[1]
    if call=='_objc_storeStrong':
        image.memory[r[0]] = r[1]
        return 0
    if call=='_objc_retainAutoreleaseReturnValue':
        return r[0]
    return NotImplemented


def items(image, ptr, count):
    if not 0<=count<=2048:
        raise ValueError('Oversized Foundation collection')
    return [read(image,ptr+i*8) for i in range(count)]


def array(image,obj):
    if isinstance(obj,int) and obj and read(image,obj)=='NSConstantArray':
        return items(image,read(image,obj+16),read(image,obj+8))
    return obj


def message(image, sel, r, v, params):
    obj,a,b = r[0],r[2],r[3]
    if sel=='standardUserDefaults':
        return image.defaults
    if sel in ('integerForKey:','objectForKey:','objectForKeyedSubscript:','boolForKey:'):
        return obj.get(image.text(a),0) if isinstance(obj,dict) else NotImplemented
    if sel in ('setInteger:forKey:','setObject:forKey:','setBool:forKey:','setObject:forKeyedSubscript:'):
        obj[image.text(b)] = a
        return 0
    if sel=='dictionary':
        return {}
    if sel=='dictionaryWithObjects:forKeys:count:':
        return dict(zip(map(image.text,items(image,b,r[4])),items(image,a,r[4])))
    if sel in ('array','arrayWithCapacity:'):
        return []
    if sel=='arrayWithObjects:count:':
        return items(image,a,b)
    if sel=='arrayWithObject:':
        return [a]
    if sel=='addObject:':
        if isinstance(obj,set):
            obj.add(a)
        else:
            obj.append(a)
        return 0
    if sel in ('count','firstObject','lastObject','objectAtIndex:','objectAtIndexedSubscript:'):
        obj = array(image,obj)
    if sel=='count' and isinstance(obj,(list,dict,set)):
        return len(obj)
    if sel in ('firstObject','lastObject'):
        return obj[0 if sel=='firstObject' else -1] if obj else 0
    if sel in ('objectAtIndex:','objectAtIndexedSubscript:'):
        return obj[a]
    if sel=='stringByAppendingPathComponent:':
        return image.text(obj).rstrip('/')+'/'+image.text(a)
    if sel=='whitespaceAndNewlineCharacterSet':
        return Widget('NSCharacterSet',fields={'characters':None})
    if sel=='stringByTrimmingCharactersInSet:' and getattr(a,'kind',None)=='NSCharacterSet':
        return image.text(obj).strip(a.fields['characters'])
    if sel in ('UTF8String','fileSystemRepresentation'):
        return image.text(obj)
    if sel=='systemImageNamed:':
        return Widget('UIImage',image.text(a))
    if sel=='initWithRootViewController:':
        obj.fields['root'] = a
        return obj
    if sel=='initWithTitle:image:tag:':
        obj.text = image.text(a)
        obj.tag = r[4]
        return obj
    if sel=='setTabBarItem:':
        image.widget(obj).fields['tab'] = a
        return 0
    if sel=='setViewControllers:':
        obj.fields['controllers'] = a
        return 0
    if sel=='setSelectedIndex:':
        obj.fields['index'] = a
        return 0
    if sel=='selectedIndex':
        return obj.fields.get('index',0)
    if sel=='setDelegate:':
        image.widget(obj).fields['delegate'] = a
        return 0
    if sel=='setRootViewController:':
        obj.fields['root'] = a
        if isinstance(a,Widget) and a.kind=='UITabBarController':
            image.tabs = a
        return 0
    if sel in ('navigationItem','tableView'):
        return image.widget(obj)
    if sel=='registerClass:forCellReuseIdentifier:':
        image.widget(obj).fields.setdefault('reuse',{})[image.text(b)] = a
        return 0
    if sel in ('setRowHeight:','setEstimatedRowHeight:',
               'setAllowsSelection:','setSeparatorStyle:','setSelectionStyle:'):
        return 0
    if sel=='defaultManager':
        return Widget('NSFileManager')
    if sel=='createDirectoryAtPath:withIntermediateDirectories:attributes:error:':
        return int(image.text(a) in ('/Documents','/tmp'))
    if sel in ('setTableHeaderView:','setTableFooterView:','setTitleView:'):
        view = image.widget(obj)
        view.fields[sel] = a
        if a and image.widget(a) not in view.children:
            view.children.append(image.widget(a))
        return 0
    if sel=='stringWithContentsOfFile:encoding:error:':
        return 0
    if sel=='initWithStyle:reuseIdentifier:':
        return obj
    if sel=='initWithTitle:style:target:action:':
        obj.text = image.text(a)
        obj.kind = 'UIButton'
        if r[5]:
            obj.handler = image.selector(r[5])
        return obj
    if sel in ('setRightBarButtonItem:','setLeftBarButtonItem:','setRightBarButtonItems:','setLeftBarButtonItems:'):
        image.widget(obj).fields[sel] = a
        if a:
            image.widget(obj).children.extend(array(image,a) if sel.endswith('Items:') else [a])
        return 0
    if sel in ('tableHeaderView','tableFooterView'):
        return image.widget(obj).fields.get('setT'+sel[1:]+':',0)
    if sel in ('whiteColor','labelColor','systemBlueColor','systemRedColor','systemGreenColor','clearColor'):
        return {'whiteColor':'#ffffff','labelColor':'#121214','systemBlueColor':'#007aff',
                'systemRedColor':'#ff3b30','systemGreenColor':'#34c759','clearColor':None}[sel]
    if sel=='componentsSeparatedByString:':
        return image.text(obj).split(image.text(a))
    if sel=='viewWithTag:':
        queue = [image.widget(obj)]
        for view in queue:
            image.step()
            if view.tag==a:
                return view
            queue.extend(view.children)
        return 0
    if sel in ('setEditable:','setSelectable:','setScrollEnabled:','setHidden:','setEnabled:'):
        if sel=='setHidden:':
            image.widget(obj).visible = not a
        return 0
    if sel=='sizeThatFits:':
        from .apple_frameworks import vectors
        from .arm_memory import double
        width = max(1,double(v[0][0]))
        return vectors(v,width,20*max(1,len(obj.text.splitlines())))
    if sel in ('setImageEdgeInsets:','setTitleEdgeInsets:','sizeToFit'):
        return 0
    if sel=='systemOrangeColor':
        return '#ff9500'
    if sel=='colorWithAlphaComponent:':
        return obj
    if sel.startswith('vectorWithX:'):
        return Widget('CIVector', fields={'vector':tuple(v[:sel.count(':')])})
    if sel=='colorWithRed:green:blue:':
        return Widget('CIColor',fields={'rgb':v[:3]})
    if sel in ('setContentEdgeInsets:','setPriority:','setContentHuggingPriority:forAxis:',
               'setContentCompressionResistancePriority:forAxis:','setLayoutMargins:',
               'setAdjustsFontSizeToFitWidth:','setMinimumScaleFactor:'):
        return 0
    if sel=='contentView':
        return image.widget(obj)
    if sel=='initWithArrangedSubviews:':
        obj.children.extend(map(image.widget,array(image,a)))
        return obj
    if sel=='componentsJoinedByString:':
        return image.text(a).join(map(image.text,array(image,obj)))
    if sel=='containsString:':
        return int(image.text(a) in image.text(obj))
    if sel=='length':
        if isinstance(obj,Widget) and 'length' in obj.fields:
            return obj.fields['length']
        return len(obj) if isinstance(obj,bytes) else len(image.text(obj))
    if sel=='systemPurpleColor':
        return '#af52de'
    if sel in ('row','section'):
        return obj.fields[sel]
    if sel=='dequeueReusableCellWithIdentifier:forIndexPath:':
        cls = image.widget(obj).fields['reuse'][image.text(a)]
        key = (cls,b.fields['row']%12)
        cache = image.widget(obj).fields.setdefault('cells',{})
        if key not in cache:
            cell = cache[key] = image.allocate(cls)
            if isinstance(cell,int):
                image.call(cell,'initWithStyle:reuseIdentifier:',[0,a],image.callback_depth+1)
        return cache[key]
    if sel=='valueWithCGAffineTransform:':
        return Widget('NSValue',fields={'affine':items(image,a,6)})
    if sel in ('darkGrayColor','lightGrayColor','grayColor'):
        return {'darkGrayColor':'#555555','lightGrayColor':'#aaaaaa','grayColor':'#808080'}[sel]
    if sel in ('setImage:forState:','setImage:'):
        if a and not obj.text:
            obj.text = image.widget(a).text
        return 0
    if sel=='vectorWithValues:count:':
        return Widget('CIVector',fields={'vector':items(image,a,b)})
    if sel in ('setNeedsLayout','setNeedsDisplay','layoutIfNeeded','setAlwaysBounceVertical:'):
        return 0
    if sel in ('dataUsingEncoding:allowLossyConversion:','dataUsingEncoding:'):
        return image.text(obj).encode('utf-32-le' if a==0x9c000100 else 'utf-8')
    if sel=='bytes' and isinstance(obj,bytes):
        addr = image.next_addr
        image.next_addr += len(obj)+1
        from .arm_memory import write
        for i,byte in enumerate(obj):
            write(image,addr+i,byte,1)
        return addr
    if sel=='isEqualToString:':
        return int(image.text(obj)==image.text(a))
    if sel=='string':
        return Widget('NSMutableString')
    if sel=='appendString:':
        obj.text += image.text(a)
        return 0
    if sel=='appendFormat:':
        from .ios_services import format_string
        obj.text += format_string(image,image.text(a),params)
        return 0
    if sel=='setDateFormat:':
        obj.fields['format']=image.text(a)
        return 0
    if sel=='stringFromDate:':
        import time
        return time.strftime('%H:%M:%S',time.gmtime())
    if sel=='URLForResource:withExtension:':
        name = image.text(a)+'.'+image.text(b)
        return name if name in image.resources else 0
    if sel=='playerWithURL:':
        if a not in image.resources:
            return 0
        player = Widget('AVPlayer',fields=dict(file=a,epoch=0,position=0,size=(0,0),playing=False))
        image.root.fields['player'] = player
        return player
    if sel in ('addObserverForName:object:queue:usingBlock:', 'setVideoGravity:', 'setActionAtItemEnd:'):
        return 0
    if sel=='playerLayerWithPlayer:':
        return Widget('AVPlayerLayer',fields={'player':a})
    if sel=='isReadyForDisplay':
        return int(bool(obj.fields['player'].fields['size'][0]))
    if isinstance(obj,Widget) and obj.kind=='AVPlayer':
        from .apple_frameworks import vectors
        if sel=='currentItem':
            return obj
        if sel=='presentationSize':
            return vectors(v,*obj.fields['size'])
        if sel=='status':
            return int(bool(obj.fields['size'][0]))
        if sel=='currentTime':
            image.memory[r[8]] = obj.fields['position']
            return 0
        if sel=='rate':
            v[0] = (0x3f800000 if obj.fields['playing'] else 0,0)
            return 0
        if sel=='error':
            return 0
        if sel=='seekToTime:':
            obj.fields.update(epoch=obj.fields['epoch']+1,position=0)
            return 0
        if sel in ('play','pause'):
            obj.fields['playing'] = sel=='play'
            return 0
    if sel=='set':
        return set()
    if sel=='containsObject:':
        return int(a in obj)
    if sel=='removeObject:':
        if a in obj:
            obj.remove(a)
        return 0
    if sel in ('rightBarButtonItem','leftBarButtonItem'):
        return image.widget(obj).fields.get('set'+sel[0].upper()+sel[1:]+':',0)
    if sel in ('copy','mutableCopy'):
        if isinstance(obj,(list,set,dict)):
            return obj.copy()
        return Widget('NSMutableString',image.text(obj)) if sel=='mutableCopy' else image.text(obj)
    if sel=='stringWithString:':
        return Widget('NSMutableString',image.text(a)) if obj=='NSMutableString' else image.text(a)
    if sel=='addObjectsFromArray:':
        obj.extend(array(image,a))
        return 0
    if sel=='stringByDeletingLastPathComponent':
        return image.text(obj).rsplit('/',1)[0]
    if sel=='contentsOfDirectoryAtPath:error:':
        return []
    if sel=='setNavigationBarHidden:':
        return 0
    if sel=='tabBarController':
        return image.tabs or 0
    if sel=='tabBar':
        return obj.fields.setdefault('bar',Widget('UITabBar'))
    if sel=='removeFromSuperview':
        if image.widget(obj) in image.root.children:
            image.root.children.remove(image.widget(obj))
        return 0
    if sel in ('systemYellowColor','systemIndigoColor','systemPinkColor','systemTealColor',
               'systemCyanColor','systemMintColor','systemGrayColor'):
        return {'systemYellowColor':'#ffcc00','systemIndigoColor':'#5856d6','systemPinkColor':'#ff2d55',
                'systemTealColor':'#30b0c7','systemCyanColor':'#32ade6','systemMintColor':'#00c7be',
                'systemGrayColor':'#8e8e93'}[sel]
    if sel in ('animationWithKeyPath:','functionWithName:','effectWithStyle:'):
        return Widget(obj, image.text(a) if sel=='animationWithKeyPath:' else '')
    if sel=='position':
        from .apple_frameworks import vectors
        x,y,w,h = obj.fields.get('frame',(0,0,0,0))
        return vectors(v,*obj.fields.get('position',(x+w/2,y+h/2)))
    if sel=='numberWithDouble:':
        from .arm_memory import double
        return str(double(v[0][0]))
    if sel in ('setFromValue:','setToValue:','setTimingFunction:','setAutoreverses:','setRepeatCount:','setDuration:'):
        obj.fields[sel] = a if sel not in ('setRepeatCount:','setDuration:') else v[0][0]
        return 0
    if sel=='addAnimation:forKey:':
        obj.fields['animation'] = a
        return 0
    if sel=='insertSublayer:below:':
        a.fields['parent'] = obj
        obj.children.insert(obj.children.index(b) if b in obj.children else 0,a)
        return 0
    if sel=='initWithEffect:':
        return obj
    if sel=='setClipsToBounds:':
        return 0
    if sel=='viewIfLoaded':
        return image.widget(obj)
    if sel in ('removeFromSuperlayer','removeAllAnimations','setNeedsUpdateConstraints'):
        if sel=='removeFromSuperlayer':
            parent = obj.fields.pop('parent',None)
            if parent and obj in parent.children:
                parent.children.remove(obj)
        return 0
    if sel=='insertSubview:belowSubview:':
        children = image.widget(obj).children
        children.insert(children.index(b) if b in children else 0,image.widget(a))
        return 0
    if sel=='numberOfSections':
        return image.invoke('numberOfSectionsInTableView:',[obj],image.callback_depth+1)
    if sel=='numberOfRowsInSection:':
        return image.invoke('tableView:numberOfRowsInSection:',[obj,a],image.callback_depth+1)
    if sel=='indexPathForRow:inSection:':
        return Widget('NSIndexPath',fields=dict(section=b,row=a))
    if sel in ('indexPathsForVisibleRows','visibleCells'):
        return []
    if sel=='setValue:forKey:':
        image.widget(obj).fields[image.text(b)] = a
        return 0
    if sel=='valueForKey:':
        return image.widget(obj).fields.get(image.text(a),0)
    if sel in ('setOpacity:','setAnchorPoint:','setMasksToBounds:','setShadowColor:',
                'setShadowOpacity:','setShadowRadius:','setShadowOffset:'):
        obj.fields[sel] = a
        return 0
    if sel in ('bezierPathWithRoundedRect:cornerRadius:','bezierPathWithOvalInRect:'):
        return Widget('UIBezierPath')
    if sel in ('setPath:','setMask:','setFillColor:','setMass:','setStiffness:','setDamping:',
               'setStrokeColor:','setLineWidth:','setFilters:','setCompositingFilter:',
               'setScale:','setDeliveryMode:','setResizeMode:','setSortDescriptors:'):
        obj.fields[sel] = a
        return 0
    if sel in ('CGPath','CGImage'):
        return obj
    if sel in ('preferredFormat','sortDescriptorWithKey:ascending:','filterWithType:'):
        return Widget(obj)
    if sel=='initWithSize:format:':
        return obj
    if sel=='imageWithActions:':
        return Widget('UIImage')
    if sel=='fetchAssetsWithMediaType:options:':
        return []
    if sel=='authorizationStatusForAccessLevel:':
        return 2
    if sel=='valueWithBytes:objCType:':
        return Widget('NSValue',fields={'bytes':a,'type':b})
    if sel in ('setValues:','setKeyTimes:','setCalculationMode:','setTimingFunctions:','setCumulative:',
               'setAdditive:','setRemovedOnCompletion:','setFillMode:','setTransform3D:'):
        obj.fields[sel] = a
        return 0
    if sel=='initWithSize:':
        return obj
    if sel=='pathForResource:ofType:':
        name = image.text(a)+'.'+image.text(b)
        return name if name in image.resources else 0
    if sel in ('dataWithContentsOfFile:','dataWithContentsOfFile:options:error:'):
        if a in image.resources:
            from .builds import resource
            return resource(image,a)
        return 0
    if sel in ('texture2DDescriptorWithPixelFormat:width:height:mipmapped:',
               'textureCubeDescriptorWithPixelFormat:size:mipmapped:', 'renderPassDescriptor',
               'vertexDescriptor','pipelineDescriptor'):
        return Widget(obj)
    if sel in ('setContents:','setUsage:','setStorageMode:','setPixelFormat:','setTextureType:',
               'setWidth:','setHeight:','setDepth:','setArrayLength:','setSampleCount:',
               'setCpuCacheMode:','setMipmapLevelCount:','setResourceOptions:','setHazardTrackingMode:'):
        obj.fields[sel] = a
        return 0
    if sel=='keyWindow':
        return image.root
    if sel in ('defaultDeviceWithMediaType:','deviceInputWithDevice:error:','requestAccessForMediaType:completionHandler:'):
        return 0
    if sel=='rootViewController':
        return image.controller
    if sel=='windows':
        return [image.root]
    if sel in ('setOpaque:','setFramebufferOnly:','setDrawableSize:','setDevice:','setPresentsWithTransaction:'):
        return 0
    if sel in ('nextDrawable','device'):
        return 0
    return NotImplemented
