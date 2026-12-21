"""Small AAPT2 reader for default string resources and binary XML layouts."""
from struct import unpack_from

from .native import Widget
from .dalvik_file import decode_mutf8
from .android_compat import LAYOUT_TAGS


# Scalar android.R.color entries from the platform resource table.
SYSTEM_COLORS = {
    0x01060000:0xffaaaaaa, 0x0106000b:0xffffffff, 0x0106000c:0xff000000,
    0x0106000d:0, 0x0106000e:0xff000000, 0x0106000f:0xffffffff,
    0x01060012:0xff33b5e5, 0x01060013:0xff0099cc, 0x01060014:0xff99cc00,
    0x01060015:0xff669900, 0x01060016:0xffff4444, 0x01060017:0xffcc0000,
    0x01060018:0xffffbb33, 0x01060019:0xffff8800, 0x0106001a:0xffaa66cc,
    0x0106001b:0xff00ddff,
}


def chunks(blob, start=0):
    while start < len(blob):
        kind, header, size = unpack_from('<HHI',blob,start)
        if not 8 <= header <= size <= len(blob)-start:
            raise ValueError('Invalid Android resource chunk')
        yield kind, header, blob[start:start+size]
        start += size


def strings(blob):
    count, _, flags, base = unpack_from('<4I',blob,8)
    utf8 = flags & 256

    def resolve(index):
        if index >= count:
            raise ValueError('Invalid string pool index')
        pos = base + unpack_from('<I',blob,28+4*index)[0]
        if utf8:
            pos += 2 if blob[pos]&128 else 1
            size = blob[pos]
            pos += 1
            if size&128:
                size = (size&127)*256+blob[pos]
                pos += 1
        else:
            size = 2*unpack_from('<H',blob,pos)[0]
            pos += 2
        if size > 8192 or pos+size>len(blob):
            raise ValueError('Unsupported Android string length')
        raw = bytes(blob[pos:pos+size])
        return decode_mutf8(raw) if utf8 else raw.decode('utf-16-le')
    return resolve


# android.R.string values with the platform's English text. (no and yes really read Cancel and OK.)
SYSTEM_STRINGS = {0x01040000:'Cancel',0x01040001:'Copy',0x01040002:'Copy URL',0x01040003:'Cut',0x01040009:'Cancel',
                  0x0104000a:'OK',0x0104000b:'Paste',0x0104000c:'Search',0x0104000d:'Select all',0x0104000e:'Unknown',
                  0x0104000f:'<Untitled>',0x01040013:'OK',0x01040014:'Attention'}
SYSTEM_INTEGERS = {0x010e0000:200,0x010e0001:400,0x010e0002:500}  # short, medium and long animation times


DIMENSION, FRACTION = 5, 6
RADIX = (1.0, 1/(1<<7), 1/(1<<15), 1/(1<<23))
UNITS = {0:1.0, 1:1.0, 2:1.0, 3:160/72, 4:160.0, 5:160/25.4}  # px dp sp pt in mm at density 1 (160 dpi)


def complex_value(value):
    """TypedValue.complexToFloat: a 24-bit signed mantissa scaled by one of four radixes."""
    mantissa = value>>8
    if mantissa>=1<<23:
        mantissa -= 1<<24
    return mantissa*RADIX[(value>>4)&3]


def dimension(blob, key, font_scale=1.0):
    """Resources.getDimension in pixels for the session's screen."""
    dtype, value = resource(blob,key,raw=True)
    if dtype!=DIMENSION:
        raise ValueError('Expected an Android dimension resource')
    unit = value&15
    if unit not in UNITS:
        raise ValueError('Unsupported Android dimension unit')
    return complex_value(value)*UNITS[unit]*(font_scale if unit==2 else 1.0)


# The session's phone: en-US, portrait, 390x844 dp at mdpi, SDK 28, normal long screen, day mode.
DEVICE_SDK = 28
DEVICE_DP = 390,844


def config_rank(raw):
    """Specificity of a resource configuration, compared in Android's qualifier precedence order.

    None when a qualifier rules the configuration out on the session's phone. Larger tuples are more
    specific, so the best match is the maximum, as Android's elimination picks it.
    """
    c = bytes(raw).ljust(64,b'\0')
    mcc,mnc = unpack_from('<HH',c,4)
    language,country = c[8:10],c[10:12]
    orientation,touch = c[12],c[13]
    density = unpack_from('<H',c,14)[0]
    keyboard,navigation,input_flags = c[16],c[17],c[18]
    width_px,height_px,sdk,minor = unpack_from('<HHHH',c,20)
    layout,ui = c[28],c[29]
    smallest,width,height = unpack_from('<HHH',c,30)
    if mcc or mnc or minor or width_px or height_px or input_flags or any(c[36:]):
        return None  # No SIM; script, variant, round and color qualifiers do not describe the session.
    if language not in (b'\0\0',b'en') or country not in (b'\0\0',b'US'):
        return None
    if orientation not in (0,1) or touch not in (0,3) or keyboard not in (0,1) or navigation not in (0,1):
        return None
    if sdk>DEVICE_SDK or smallest>DEVICE_DP[0] or width>DEVICE_DP[0] or height>DEVICE_DP[1]:
        return None
    size,long_screen,direction = layout&0x0f,layout&0x30,layout&0xc0
    if size>2 or long_screen not in (0,0x20) or direction not in (0,0x40):
        return None
    if ui&0x0f not in (0,1) or ui&0x30 not in (0,0x10):
        return None
    # Unqualified, mdpi and nodpi count as the device's own density; anydpi beats every density.
    fit = 1 if density==0xfffe else 0 if density in (0,160,0xffff) else -abs(density-160)/1000
    return (language!=b'\0\0',country!=b'\0\0',bool(direction),smallest,width,height,size,bool(long_screen),
            bool(orientation),bool(ui&0x0f),bool(ui&0x30),fit,bool(touch),bool(keyboard),bool(navigation),sdk)


def resource(blob, key, depth=0, *, quantity=None, typed=False, raw=False, density=False):
    if key in SYSTEM_INTEGERS:
        return SYSTEM_INTEGERS[key]
    if key in SYSTEM_COLORS:
        return SYSTEM_COLORS[key]
    if key in SYSTEM_STRINGS:
        return SYSTEM_STRINGS[key]
    if depth>8:
        raise ValueError("Android resource cycle")
    pool = best = None
    kind, header, table = next(chunks(memoryview(blob)))
    if kind != 2:
        raise ValueError('Expected resources.arsc')
    for kind, header, group in chunks(table,header):
        if kind==1:
            pool = strings(group)
        if kind!=0x200 or unpack_from('<I',group,8)[0]!=key>>24:
            continue
        for part, start, entry in chunks(group,header):
            if part!=0x201 or entry[8]!=(key>>16)&255:
                continue
            count, offset, config = unpack_from('<III',entry,12)
            index = key&65535
            rank = config_rank(entry[20:20+config])
            if rank is None:
                continue
            if entry[9]&1:  # sparse pairs of entry ID and offset in four-byte units
                if count>65536 or start+count*4>offset:
                    raise ValueError('Invalid sparse Android resource index')
                pairs = (unpack_from('<HH',entry,start+i*4) for i in range(count))
                delta = next((units*4 for idx,units in pairs if idx==index),None)
                if delta is None:
                    continue
            elif index>=count:
                continue
            elif entry[9]&2:
                units = unpack_from('<H',entry,start+index*2)[0]
                if units==0xffff:
                    continue
                delta = units*4
            else:
                delta = unpack_from('<I',entry,start+index*4)[0]
                if delta==0xffffffff:
                    continue
            if best is None or rank>best[0]:
                best = rank,entry,offset+delta,unpack_from('<H',entry,20+14)[0] if config>=16 else 0
    if best is None:
        raise ValueError(f'No Android resource for {key:#x}')
    _,entry,pos,chosen = best
    if density:
        # The file's path and the density its configuration declares (0 when unqualified, mdpi).
        return resource(blob,key,depth,quantity=quantity,typed=typed,raw=raw),chosen or 160
    size, flags = unpack_from('<HH',entry,pos)
    if flags&1:
        count = unpack_from('<I',entry,pos+12)[0]
        if count>512 or (depth and quantity is None):
            raise ValueError('Unsupported Android array')
        if quantity is not None:
            # English default resources. Android stores plural categories by map ID.
            forms = {}
            for i in range(count):
                key_id,dtype,value = unpack_from('<I3xBI',entry,pos+size+12*i)
                forms[key_id] = dtype,value
            other,one = 0x01000004,0x01000006
            if other not in forms:
                raise ValueError('Missing default Android plural form')
            dtype,value = forms[one if abs(quantity)==1 and one in forms else other]
            if dtype==1:
                return resource(blob,value,depth+1)
            if dtype==3:
                return pool(value)
            raise ValueError('Expected Android plural text')
        array = []
        for i in range(count):
            dtype,value = unpack_from('<BI',entry,pos+size+12*i+7)
            if typed:
                array.append((dtype,pool(value) if dtype==3 else value))
                continue
            if dtype not in (1,3):
                raise ValueError('Expected a string array')
            array.append(resource(blob,value,depth+1) if dtype==1 else pool(value))
        return array
    if flags&8:  # compact ResTable_entry encodes the type in the flags
        dtype = flags>>8
        value = unpack_from('<I',entry,pos+4)[0]
    else:
        dtype = entry[pos+size+3]
        value = unpack_from('<I',entry,pos+size+4)[0]
    if dtype==1:
        return resource(blob,value,depth+1,quantity=quantity,raw=raw)
    if raw:
        return dtype,(pool(value) if dtype==3 else value)
    if quantity is not None:
        raise ValueError('Expected Android plural resource')
    if dtype==3:
        return pool(value)
    if 16 <= dtype <= 18 or 28 <= dtype <= 31:
        return value
    raise ValueError('Unsupported Android resource type')


def names(blob):
    """Resource names of the application package: (type, entry) to ID, and ID to (type, entry)."""
    by_name,by_id = {},{}
    kind, header, table = next(chunks(memoryview(blob)))
    if kind != 2:
        raise ValueError('Expected resources.arsc')
    for kind, header, group in chunks(table,header):
        if kind!=0x200:
            continue
        package = unpack_from('<I',group,8)[0]
        type_start,_,key_start = unpack_from('<III',group,268)
        pools = []
        for start in (type_start,key_start):
            size = unpack_from('<I',group,start+4)[0]
            if not 28<=size<=len(group)-start:
                raise ValueError('Invalid Android resource name pool')
            pools.append(strings(group[start:start+size]))
        for part, start, entry in chunks(group,header):
            if part!=0x201:
                continue
            count, offset, _ = unpack_from('<III',entry,12)
            if count>65536:
                raise ValueError('Invalid Android resource type')
            group_name = pools[0](entry[8]-1)
            flags = entry[9]
            for i in range(count):
                if flags&1:
                    index,units = unpack_from('<HH',entry,start+i*4)
                    delta = units*4
                elif flags&2:
                    index,units = i,unpack_from('<H',entry,start+i*2)[0]
                    if units==0xffff:
                        continue
                    delta = units*4
                else:
                    index,delta = i,unpack_from('<I',entry,start+i*4)[0]
                    if delta==0xffffffff:
                        continue
                first,bits = unpack_from('<HH',entry,offset+delta)
                key = first if bits&8 else unpack_from('<I',entry,offset+delta+4)[0]
                ident = package<<24 | entry[8]<<16 | index
                if ident not in by_id:
                    label = group_name,pools[1](key)
                    by_id[ident] = label
                    by_name.setdefault(label,ident)
    return by_name,by_id


def attribute_set(item, start, stride, count, pool, attribute_ids):
    """A custom view's XML attributes by attribute resource ID: (type, value), strings resolved."""
    found = {}
    for i in range(count):
        index, dtype, value = unpack_from('<I7xBI',item,start+i*stride+4)
        if index>=len(attribute_ids) or not attribute_ids[index]:
            continue  # An attribute with no resource ID (style, class) is not a styleable one.
        if dtype in (0,2):
            continue  # Null, or ?attr theme references: themes are not modelled, so these read as unset.
        if dtype==3:
            value = pool(value)
        elif dtype==18:
            value = int(value!=0)
        elif 16<=dtype<=31 and value>=1<<31:
            value -= 1<<32  # Java ints and ARGB colors are signed.
        found[attribute_ids[index]] = dtype,value
    return found


def inflate(read, key, constructor=None):
    table = read('resources.arsc')
    return _inflate(read,table,key,constructor,(),[512])


def _inflate(read,table,key,constructor,parents,budget):
    if key in parents or len(parents)>=8:
        raise ValueError('Cyclic or deeply nested Android layout')
    layout = read(resource(table,key))
    kind, header, doc = next(chunks(memoryview(layout)))
    if kind != 3:
        raise ValueError('Expected compiled layout XML')
    pool = None
    stack, ids = [Widget('View')], {}
    total = 0
    attribute_ids = ()
    for kind, header, item in chunks(doc,header):
        if kind==1:
            pool = strings(item)
        elif kind==0x180:
            # The resource map: the attribute resource ID of each string in the pool that names one.
            attribute_ids = memoryview(item)[header:].cast('I') if (len(item)-header)%4==0 else ()
        elif kind==0x102:
            name, start, stride, count = unpack_from('<IHHH',item,header+4)
            tag = pool(name).removeprefix('android.widget.')
            budget[0] -= 1
            if budget[0]<0 or len(stack)>64 or count>128 or stride<20:
                raise ValueError('Invalid layout attributes')
            if tag=='include':
                layout_id = override = None
                for i in range(count):
                    index,dtype,value = unpack_from('<I7xBI',item,header+start+i*stride+4)
                    if pool(index)=='layout' and dtype==1:
                        layout_id = value
                    if pool(index)=='id':
                        override = value
                if not layout_id:
                    raise ValueError('Missing included layout reference')
                included,nested = _inflate(read,table,layout_id,constructor,parents+(key,),budget)
                child = included.children[0]
                if child.fields.get('merge'):
                    stack[-1].children.extend(child.children)
                else:
                    if override:
                        nested.pop(child.tag,None)
                        child.tag = override
                        nested[override] = child
                    stack[-1].children.append(child)
                ids.update(nested)
                total += 1
                stack.append(stack[-1])
                continue
            if tag=='view':
                for i in range(count):
                    attr = header+start+i*stride
                    index,dtype,value = unpack_from('<I7xBI',item,attr+4)
                    if pool(index)=='class' and dtype==3:
                        tag = pool(value).removeprefix('android.widget.')
                        break
            merge = tag=='merge' and len(stack)==1
            if merge:
                # Framework.inflate returns one root, so preserve all children
                # in a transparent group in place of the destination parent.
                tag = 'View'
            if tag=='android.webkit.WebView':
                tag = 'WebView'
            if tag=='requestFocus':
                stack[-1].fields['focus'] = True
                stack.append(stack[-1])
                continue
            custom = '.' in tag
            if not custom and tag not in LAYOUT_TAGS and tag not in ('View','fragment'):
                raise ValueError('Unsupported Android layout tag '+tag)
            total += 1
            view = Widget('L'+tag.replace('.','/')+';' if custom else tag)
            if merge:
                view.fields['merge'] = True
            if tag in ('Switch','ToggleButton'):
                view.fields['checked'] = 0
            if custom or tag=='fragment':
                view.fields['attributes'] = attribute_set(item,header+start,stride,count,pool,attribute_ids)
            for i in range(count):
                attr = header+start+i*stride
                index, dtype, value = unpack_from('<I7xBI',item,attr+4)
                label = pool(index)
                if label=='id':
                    ids[value] = view
                    view.tag = value
                elif label in ('text','hint','contentDescription','textOn','textOff'):
                    if dtype==1 and value==0:
                        continue
                    if dtype not in (1,3):
                        raise ValueError('Expected a literal or resource string')
                    text = pool(value) if dtype==3 else resource(table,value)
                    if label in ('textOn','textOff'):
                        view.fields[label] = text
                    else:
                        setattr(view,'identifier' if label=='contentDescription' else label,text)
                elif label=='entries' and tag=='Spinner' and dtype==1:
                    values = resource(table,value)
                    if not isinstance(values,list):
                        raise ValueError('Expected Android spinner entries')
                    view.fields['entries'] = values
                    if values:
                        view.text = values[0]
                elif label=='visibility' and dtype in (16,17):
                    view.visible = value==0
                elif label=='background' and 28<=dtype<=31:
                    view.background = f'#{value & 0xffffff:06x}'
                elif label in ('onClick','tag') and dtype==3:
                    if label=='onClick':
                        view.handler = pool(value)
                    else:
                        view.fields[label] = pool(value)
                elif label in ('checked','enabled','clickable','longClickable','focusable'):
                    view.fields[label] = int(bool(value))
                elif label=='orientation':
                    view.fields[label] = value
                elif label=='layout_gravity' and dtype in (16,17):
                    view.fields['layoutGravity'] = value
                elif label in ('src','srcCompat') and dtype==1 and value:
                    view.fields['imageResource'] = value
                elif label=='bufferType' and dtype in (16,17):
                    view.fields['editable'] = value==2  # normal, spannable, editable
                elif label=='inputType':
                    view.numeric = value==2
                elif tag=='fragment' and label in ('name','class') and dtype==3:
                    view.fields['fragmentClass'] = 'L'+pool(value).replace('.','/')+';'
                    view.fields.setdefault('xmlValues',{})[label] = pool(value)  # AttributeSet.getAttributeValue
            if custom or tag=='fragment':
                if not constructor:
                    raise ValueError('Unsupported custom view '+tag)
                constructor(view)
            stack[-1].children.append(view)
            stack.append(view)
        elif kind==0x103:
            stack.pop()
    if len(stack)!=1 or not total:
        raise ValueError('Incomplete Android layout')
    return stack[0], ids


def app_label(read):
    """Resolve the manifest application label from a literal or default resource."""
    try:
        manifest = read('AndroidManifest.xml')
    except KeyError:
        return None  # Raw DEX test packages may omit the manifest.
    if manifest[:2] != b'\x03\x00':
        return None
    _,header,doc = next(chunks(memoryview(manifest)))
    pool = None
    for kind, header, item in chunks(doc,header):
        if kind==1:
            pool = strings(item)
        elif kind==0x102:
            name,start,stride,count = unpack_from('<IHHH',item,header+4)
            if pool(name)!='application':
                continue
            for i in range(count):
                index,dtype,value = unpack_from('<I7xBI',item,header+start+i*stride+4)
                if pool(index)=='label':
                    if dtype==3:
                        return pool(value)
                    if dtype==1:
                        return resource(read('resources.arsc'),value)
            break
    return None


def launcher(read):
    """Pick an activity with MAIN and LAUNCHER in the same intent-filter."""
    _,header,doc = next(chunks(memoryview(read('AndroidManifest.xml'))))
    stack = []
    package = activity = ''
    for kind,header,item in chunks(doc,header):
        if kind==1:
            pool = strings(item)
        elif kind==0x102:
            name,start,stride,count = unpack_from('<IHHH',item,header+4)
            tag = pool(name)
            stack.append(tag)
            attrs = {}
            if stride<20 or count>128:
                raise ValueError('Invalid manifest attributes')
            for i in range(count):
                index,dtype,value = unpack_from('<I7xBI',item,header+start+i*stride+4)
                if dtype==3:
                    attrs[pool(index)] = pool(value)
            if tag=='manifest':
                package = attrs['package']
            elif tag in ('activity','activity-alias'):
                activity = attrs['targetActivity' if tag=='activity-alias' else 'name']
            elif tag=='intent-filter':
                actions = set()
            elif len(stack)>=3 and stack[-3] in ('activity','activity-alias') and stack[-2]=='intent-filter':
                actions.add((tag,attrs.get('name')))
                if {('action','android.intent.action.MAIN'),('category','android.intent.category.LAUNCHER')} <= actions:
                    if '.' not in activity:
                        activity = '.'+activity
                    if activity.startswith('.'):
                        activity = package+activity
                    return 'L'+activity.replace('.','/')+';'
        elif kind==0x103:
            stack.pop()
