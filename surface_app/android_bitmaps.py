"""BitmapFactory: an image's true size from its header, with the options a decode honours.

Pixels are not decoded; a Bitmap carries its width and height. Data that is not a PNG, JPEG, GIF,
WebP or BMP image (a vector drawable's XML, for one) decodes to null, as it does on a phone.
"""
from struct import unpack_from

from .native import Widget

OPTIONS = 'Landroid/graphics/BitmapFactory$Options;'
DEVICE_DENSITY = 160
IMAGE_LIMIT = 1<<15


def image_size(data):
    """(width, height, MIME type) from an image header, or None."""
    data = bytes(data[:1<<16]) if not isinstance(data,bytes) else data
    if data[:8]==b'\x89PNG\r\n\x1a\n' and len(data)>=24:
        width,height = unpack_from('>II',data,16)
        return width,height,'image/png'
    if data[:6] in (b'GIF87a',b'GIF89a') and len(data)>=10:
        width,height = unpack_from('<HH',data,6)
        return width,height,'image/gif'
    if data[:2]==b'BM' and len(data)>=26:
        width,height = unpack_from('<ii',data,18)
        return width,abs(height),'image/bmp'
    if data[:4]==b'RIFF' and data[8:12]==b'WEBP' and len(data)>=30:
        chunk = data[12:16]
        if chunk==b'VP8 ':
            width,height = unpack_from('<HH',data,26)
            return width&0x3fff,height&0x3fff,'image/webp'
        if chunk==b'VP8L':
            bits = int.from_bytes(data[21:25],'little')
            return (bits&0x3fff)+1,((bits>>14)&0x3fff)+1,'image/webp'
        if chunk==b'VP8X':
            return int.from_bytes(data[24:27],'little')+1,int.from_bytes(data[27:30],'little')+1,'image/webp'
        return None
    if data[:2]==b'\xff\xd8':
        pos = 2
        while pos+9<len(data):
            if data[pos]!=0xff:
                return None
            marker = data[pos+1]
            if marker in (0xd8,0x01) or 0xd0<=marker<=0xd7:
                pos += 2
                continue
            length = unpack_from('>H',data,pos+2)[0]
            if 0xc0<=marker<=0xcf and marker not in (0xc4,0xc8,0xcc):
                height,width = unpack_from('>HH',data,pos+5)
                return width,height,'image/jpeg'
            pos += 2+length
    return None


def option(options, name, default):
    if not isinstance(options,Widget):
        return default
    kind = 'Z' if name in ('inJustDecodeBounds','inScaled','inMutable') else 'I'
    return options.fields.get((OPTIONS,name,kind),default)


def decode(data, options, density=0):
    """A Bitmap for the image data under the options, or 0 (null). Fills the options' out fields."""
    size = image_size(data) if data else None
    if isinstance(options,Widget):
        width,height,mime = size or (-1,-1,0)
        options.fields[(OPTIONS,'outMimeType','Ljava/lang/String;')] = mime
    if size is None:
        if isinstance(options,Widget):
            options.fields[(OPTIONS,'outWidth','I')] = options.fields[(OPTIONS,'outHeight','I')] = -1
        return 0
    width,height,_ = size
    if not (0<width<=IMAGE_LIMIT and 0<height<=IMAGE_LIMIT):
        return 0
    sample = max(1,option(options,'inSampleSize',1))
    sample = 1<<(sample.bit_length()-1)  # The decoder rounds down to a power of two.
    width,height = -(-width//sample),-(-height//sample)
    if density and option(options,'inScaled',1):
        target = option(options,'inTargetDensity',0) or DEVICE_DENSITY
        source = option(options,'inDensity',0) or density
        if source!=target:
            width,height = int(width*target/source+0.5),int(height*target/source+0.5)
    if isinstance(options,Widget):
        options.fields[(OPTIONS,'outWidth','I')] = width
        options.fields[(OPTIONS,'outHeight','I')] = height
    if option(options,'inJustDecodeBounds',0):
        return 0
    return Widget('Bitmap',fields={'width':width,'height':height})


def invoke(vm, name, args):
    """BitmapFactory.decode*."""
    from .resources import resource
    if name=='decodeResource':
        try:
            path,density = resource(vm.read('resources.arsc'),args[1],density=True)
        except (ValueError,KeyError):
            return 0  # decodeResource catches the missing resource and returns null.
        if not isinstance(path,str):
            return 0
        if density in (0xfffe,0xffff):
            density = 0  # anydpi and nodpi images are not scaled.
        return decode(vm.read(path) if path.startswith('res/') else b'',args[2] if len(args)>2 else 0,density)
    if name=='decodeByteArray':
        values,offset,length = args[0],args[1],args[2]
        if not isinstance(values,(list,bytes,bytearray)) or not 0<=offset<=offset+length<=len(values):
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/ArrayIndexOutOfBoundsException;','Invalid byte range')
        chunk = bytes(v&255 for v in values[offset:offset+min(length,1<<16)])
        return decode(chunk,args[3] if len(args)>3 else 0)
    if name=='decodeStream':
        stream = args[0]
        data = b''
        if isinstance(stream,Widget) and 'data' in stream.fields:
            data = bytes(stream.fields['data'][stream.fields.get('pos',0):])
        return decode(data,args[2] if len(args)>2 else 0)
    if name=='decodeFile':
        from .java_files import path_of, tree
        path = path_of(args[0])
        data = bytes(tree(vm)['files'].get(path,b'')) if path else b''
        return decode(data,args[1] if len(args)>1 else 0)
    if name in ('decodeFileDescriptor','decodeResourceStream'):
        return decode(b'',args[-1] if len(args)>1 else 0)
    return NotImplemented


# The drawable class Android builds for a drawable XML's root tag.
DRAWABLE_TAGS = {'animated-vector':'AnimatedVectorDrawable','animation-list':'AnimationDrawable','vector':'VectorDrawable',
                 'selector':'StateListDrawable','animated-selector':'AnimatedStateListDrawable','shape':'GradientDrawable',
                 'layer-list':'LayerDrawable','ripple':'RippleDrawable','bitmap':'BitmapDrawable','nine-patch':'NinePatchDrawable',
                 'inset':'InsetDrawable','level-list':'LevelListDrawable','transition':'TransitionDrawable','clip':'ClipDrawable',
                 'rotate':'RotateDrawable','animated-rotate':'AnimatedRotateDrawable','scale':'ScaleDrawable','color':'ColorDrawable','adaptive-icon':'AdaptiveIconDrawable'}
ANIMATED = frozenset(('AnimatedVectorDrawable','AnimationDrawable','AnimatedRotateDrawable'))  # Implement Animatable.
DRAWABLE_CALLS = frozenset(('getDrawable','setImageResource','setImageDrawable','setImageBitmap','start','stop','isRunning'))
GETTERS = {('Landroid/content/res/Resources;','getDrawable'),('Landroid/content/Context;','getDrawable'),
           ('Landroidx/core/content/ContextCompat;','getDrawable'),('Landroid/support/v4/content/ContextCompat;','getDrawable'),
           ('Landroidx/core/content/res/ResourcesCompat;','getDrawable'),
           ('Landroidx/appcompat/content/res/AppCompatResources;','getDrawable')}


def drawable_for(vm, key):
    """The drawable a resource ID names, of the class Android would build for it."""
    from .resources import resource
    try:
        path,density = resource(vm.read('resources.arsc'),key,density=True)
    except (ValueError,KeyError):
        from .dalvik import GuestException
        raise GuestException('Landroid/content/res/Resources$NotFoundException;',f'Resource ID #0x{key&0xffffffff:x}') from None
    if isinstance(path,int):
        return Widget('ColorDrawable',fields={'resource':key,'color':path})
    if not isinstance(path,str) or not path.startswith('res/'):
        return Widget('Drawable',fields={'resource':key})
    data = vm.read(path)
    if path.endswith('.xml'):
        from .android_xml import events, START_TAG
        try:
            tag = next((name for event,name,_,_ in events(data) if event==START_TAG),None)
        except ValueError:
            tag = None
        return Widget(DRAWABLE_TAGS.get(tag,'Drawable'),fields={'resource':key})
    bitmap = decode(data,0,0 if density in (0xfffe,0xffff) else density)
    kind = 'NinePatchDrawable' if path.endswith('.9.png') else 'BitmapDrawable'
    fields = {'resource':key}
    if isinstance(bitmap,Widget):
        fields.update(width=bitmap.fields['width'],height=bitmap.fields['height'],bitmap=bitmap)
    return Widget(kind,fields=fields)


def image_view(vm, kind):
    from .dalvik import platform_widget_is
    return platform_widget_is(vm,kind,'Landroid/widget/ImageView;')


def drawable_call(vm, owner, name, args):
    """Drawables from resources, an ImageView's image, and Animatable on animated drawables."""
    obj = args[0] if args else None
    if (owner,name) in GETTERS:
        key = next((v for v in args if isinstance(v,int) and not isinstance(v,bool) and v>>24 in (0x7f,0x01)),None)
        return NotImplemented if key is None else drawable_for(vm,key)
    if not isinstance(obj,Widget):
        return NotImplemented
    if obj.kind in ANIMATED and name in ('start','stop','isRunning'):
        if name=='isRunning':
            return int(obj.fields.get('running',False))
        obj.fields['running'] = name=='start'
        return None
    if name in ('setImageResource','setImageDrawable','setImageBitmap','getDrawable') and image_view(vm,obj.kind):
        if name=='setImageResource':
            obj.fields['imageResource'] = args[1]
            obj.fields.pop('drawable',None)
        elif name=='setImageDrawable':
            obj.fields['drawable'] = args[1]
        elif name=='setImageBitmap':
            obj.fields['drawable'] = Widget('BitmapDrawable',fields={'bitmap':args[1]}) if args[1] else 0
        elif 'drawable' in obj.fields:
            return obj.fields['drawable']
        elif obj.fields.get('imageResource'):
            obj.fields['drawable'] = drawable_for(vm,obj.fields['imageResource'])
            return obj.fields['drawable']
        else:
            return NotImplemented
        return None
    return NotImplemented
