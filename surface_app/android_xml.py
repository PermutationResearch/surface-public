"""Compiled Android XML resources: an event reader, XmlResourceParser and color selectors."""
from struct import unpack_from

from .native import Widget
from .resources import chunks, resource, strings

START_DOCUMENT, END_DOCUMENT, START_TAG, END_TAG, TEXT = 0, 1, 2, 3, 4
EVENT_LIMIT = 8192
STATE_PREFIX = 'state_'


def events(blob):
    """Yield (event, name, attributes, text). Attributes are (name, dtype, value, raw) tuples."""
    kind, header, doc = next(chunks(memoryview(blob)))
    if kind!=3:
        raise ValueError('Expected compiled Android XML')
    pool = None
    count = 0
    for kind, header, item in chunks(doc,header):
        count += 1
        if count>EVENT_LIMIT:
            raise ValueError('Android XML exceeds event limit')
        if kind==1:
            pool = strings(item)
        elif kind==0x102:
            name, start, stride, size = unpack_from('<IHHH',item,header+4)
            if size>256 or stride<20:
                raise ValueError('Invalid Android XML attributes')
            attributes = []
            for i in range(size):
                index, raw, dtype, value = unpack_from('<4xII3xBI',item,header+start+i*stride)
                attributes.append((pool(index),dtype,value,None if raw==0xffffffff else pool(raw)))
            yield START_TAG, pool(name), attributes, None
        elif kind==0x103:
            yield END_TAG, pool(unpack_from('<I',item,header+4)[0]), [], None
        elif kind==0x104:
            yield TEXT, None, [], pool(unpack_from('<I',item,header)[0])


def signed(value):
    return value-(1<<32) if value>=1<<31 else value


def literal(dtype, value, raw, pool=None):
    """The string XmlPullParser.getAttributeValue returns for one attribute."""
    if raw is not None:
        return raw
    if dtype==0x12:
        return 'true' if value else 'false'
    if dtype==0x10:
        return str(signed(value))
    if dtype==0x11:
        return f'0x{value:x}'
    if 0x1c<=dtype<=0x1f:
        return f'#{value:08x}'
    if dtype==1:
        return f'@{value}'
    if dtype==2:
        return f'?{value}'
    return str(value)


def selector_color(read, table, path, depth=0):
    """The default color of a res/color selector: its last item without a state."""
    if depth>4:
        raise ValueError('Nested Android color selector')
    chosen = None
    for event, name, attributes, _ in events(read(path)):
        if event!=START_TAG or name!='item':
            continue
        states = [a for a in attributes if a[0].startswith(STATE_PREFIX) and a[2]]
        value = next((a for a in attributes if a[0]=='color'),None)
        alpha = next((a for a in attributes if a[0]=='alpha' and a[1]==4),None)
        if value is None:
            continue
        if not states or chosen is None:
            chosen = value,alpha
        if not states:
            break
    if chosen is None:
        raise ValueError('Android color selector has no color')
    (_, dtype, value, _), alpha = chosen
    if dtype==1:
        value = color(read,table,value,depth+1)
    elif not 0x1c<=dtype<=0x1f:
        raise ValueError('Unsupported Android color selector value')
    if alpha is not None:
        from struct import pack, unpack
        factor = unpack('<f',pack('<I',alpha[2]))[0]
        value = (value&0xffffff)|(round(((value>>24)&255)*max(0.0,min(1.0,factor)))<<24)
    return value


def color(read, table, key, depth=0):
    """A color resource as an ARGB int, following selector files."""
    value = resource(table,key)
    if isinstance(value,str) and value.startswith('res/') and value.endswith('.xml'):
        return selector_color(read,table,value,depth)
    if isinstance(value,str):
        from .java import color as named
        return named(value)
    return value


def parser(read, table, key):
    """An XmlResourceParser over a compiled XML resource."""
    path = resource(table,key)
    if not isinstance(path,str) or not path.endswith('.xml'):
        raise ValueError('Expected an Android XML resource')
    items = [(START_DOCUMENT,None,[],None),*events(read(path)),(END_DOCUMENT,None,[],None)]
    return Widget('Landroid/content/res/XmlResourceParser;',fields={'events':items,'at':0,'depth':0})


def file_parser(read, path):
    """An XmlResourceParser over a compiled XML file of the APK, such as AndroidManifest.xml."""
    if not isinstance(path,str) or '..' in path.split('/') or not path.endswith('.xml'):
        raise ValueError('Expected an Android XML file')
    try:
        data = read(path)
    except KeyError:
        from .dalvik import GuestException
        raise GuestException('Ljava/io/FileNotFoundException;',path) from None
    items = [(START_DOCUMENT,None,[],None),*events(data),(END_DOCUMENT,None,[],None)]
    return Widget('Landroid/content/res/XmlResourceParser;',fields={'events':items,'at':0,'depth':0})


# AssetManager cookies, 1-based as Android 9 numbers them: the framework's resources, then the app's APK.
COOKIES = ('/system/framework/framework-res.apk','/data/app/guest/base.apk')


def assets(vm, name, args):
    from .dalvik import GuestException
    if name=='getCookieName':
        if not 1<=args[1]<=len(COOKIES):
            raise GuestException('Ljava/lang/IndexOutOfBoundsException;',f'cookie {args[1]} out of bounds')
        return COOKIES[args[1]-1]
    if name=='openXmlResourceParser':
        cookie = args[1] if len(args)==3 else len(COOKIES)
        if cookie!=len(COOKIES):
            raise GuestException('Ljava/io/FileNotFoundException;',str(args[-1]))  # No framework files in the session.
        return file_parser(vm.read,args[-1])
    return NotImplemented


def error(message):
    from .dalvik import GuestException
    return GuestException('Lorg/xmlpull/v1/XmlPullParserException;',message)


def invoke(vm, name, params, args):
    obj = args[0]
    state = obj.fields
    items, at = state['events'], state['at']
    event, tag, attributes, text = items[at]
    if name in ('next','nextToken','nextTag','nextText'):
        while True:
            if at+1>=len(items):
                raise error('End of document')
            if event==START_TAG:
                state['depth'] += 1
            at += 1
            event, tag, attributes, text = items[at]
            if event==END_TAG:
                state['depth'] -= 1
            if name=='nextTag' and event==TEXT and not text.strip():
                continue
            break
        state['at'] = at
        if name=='nextText':
            if event!=TEXT:
                return ''
            state['at'] = at+1 if at+1<len(items) and items[at+1][0]==END_TAG else at
            if state['at']!=at:
                state['depth'] -= 1
            return text
        return event
    if name=='getEventType':
        return event
    if name=='getName':
        return tag if event in (START_TAG,END_TAG) else 0
    if name=='getText':
        return text if event==TEXT else 0
    if name=='getDepth':
        return state['depth']+(event==START_TAG)
    if name=='isWhitespace':
        return int(event==TEXT and not text.strip())
    if name in ('close','setInput','setFeature'):
        return
    if name in ('getNamespace','getPrefix','getPositionDescription'):
        return ''
    if name=='getLineNumber':
        return -1
    if name=='require':
        if args[1]!=-1 and args[1]!=event or args[3] not in (0,None) and args[3]!=tag:
            raise error('Unexpected parser state')
        return
    if name=='getAttributeCount':
        return len(attributes) if event==START_TAG else -1
    if name in ('getAttributeName','getAttributeValue','getAttributeNameResource','getAttributeResourceValue',
                'getAttributeIntValue','getAttributeBooleanValue','getAttributeFloatValue','getAttributeUnsignedIntValue'):
        if params and params[0]=='I':
            if not 0<=args[1]<len(attributes):
                from .dalvik import GuestException
                raise GuestException('Ljava/lang/IndexOutOfBoundsException;','Attribute index')
            found = attributes[args[1]]
            default = args[2] if len(args)>2 else 0
        else:
            # (namespace, name[, default]): the namespace is ignored, as compiled names are unique here.
            found = next((a for a in attributes if a[0]==args[2]),None)
            default = args[3] if len(args)>3 else 0
        if name=='getAttributeName':
            return found[0]
        if name=='getAttributeNameResource':
            return 0
        if found is None:
            return default
        _, dtype, value, raw = found
        if name=='getAttributeValue':
            return literal(dtype,value,raw)
        if name=='getAttributeResourceValue':
            return value if dtype==1 else default
        if name=='getAttributeBooleanValue':
            return int(bool(value)) if dtype==0x12 else int(raw=='true') if raw else default
        if name=='getAttributeFloatValue':
            from struct import pack, unpack
            return unpack('<f',pack('<I',value))[0] if dtype==4 else default
        if raw is not None and dtype==3:
            try:
                return int(raw,0)
            except ValueError:
                return default
        return signed(value) if name=='getAttributeIntValue' else value
    return NotImplemented
