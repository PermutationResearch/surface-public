"""Java library calls reached only when java.py has no handler for them."""
import re
from decimal import Context, Decimal, InvalidOperation, ROUND_HALF_UP, ROUND_DOWN, ROUND_HALF_EVEN

from .native import Widget

ROUNDING = {1:ROUND_DOWN,4:ROUND_HALF_UP,6:ROUND_HALF_EVEN}
DECIMAL = 'Ljava/math/BigDecimal;'
WIDE = Context(prec=400)  # BigDecimal results keep every digit the guest asks for.
NO_REFLECTION = {'getMethod':'NoSuchMethod','getDeclaredMethod':'NoSuchMethod','getConstructor':'NoSuchMethod',
                 'getDeclaredConstructor':'NoSuchMethod','getField':'NoSuchField','getDeclaredField':'NoSuchField'}


# java.util.logging.Level values; a Level is its name in the guest.
LOG_LEVELS = {'OFF':2**31-1,'SEVERE':1000,'WARNING':900,'INFO':800,'CONFIG':700,'FINE':500,'FINER':400,'FINEST':300,
              'ALL':-2**31}


def guest_error(kind,message):
    from .dalvik import GuestException
    return GuestException('Ljava/'+kind+';',message)


def raw_bytes(value):
    if isinstance(value,(bytes,bytearray)):
        return bytes(value)
    return bytes(item&255 for item in value)


def new_string(args):
    """Value for `new String(...)`. The interpreter rebinds the receiver to it."""
    if not args:
        return ''
    first = args[0]
    if isinstance(first,str):
        return first
    if isinstance(first,Widget):
        return first.text
    if len(args)>=3 and isinstance(args[1],int) and isinstance(args[2],int):
        start,count = args[1:3]
        if not 0<=start<=start+count<=len(first):
            raise guest_error('lang/StringIndexOutOfBoundsException','String range outside array')
        first,args = first[start:start+count],[first,*args[3:]]
    if isinstance(first,(bytes,bytearray)) or (len(args)>1 and not isinstance(args[1],int)):
        charset = args[1] if len(args)>1 else 'utf-8'
        charset = charset.text if isinstance(charset,Widget) else charset
        if not isinstance(charset,str) or charset.lower().replace('_','-') not in ('utf-8','utf8','us-ascii','iso-8859-1'):
            raise ValueError('Unsupported Java string charset')
        return raw_bytes(first).decode('latin-1' if charset.lower().startswith('iso') else 'utf-8','replace')
    if all(isinstance(item,int) and 0<=item<=0xffff for item in first):
        return ''.join(map(chr,first))
    return raw_bytes(first).decode('utf-8','replace')


def text_call(text,name,args):
    if name=='endsWith':
        return int(text.endswith(args[1]))
    if name=='startsWith':
        return int(text.startswith(args[1],args[2] if len(args)>2 else 0))
    if name in ('compareTo','compareToIgnoreCase'):
        a,b = (text,args[1]) if name=='compareTo' else (text.lower(),args[1].lower())
        return int(a>b)-int(a<b)
    if name=='lastIndexOf':
        target = chr(args[1]) if isinstance(args[1],int) else args[1]
        return text.rfind(target,0,args[2]+len(target) if len(args)>2 else None)
    if name=='toCharArray':
        return [ord(ch) for ch in text]
    if name=='contentEquals':
        return int(text==(args[1].text if isinstance(args[1],Widget) else args[1]))
    if name=='intern':
        return text
    if name=='subSequence':
        return text[args[1]:args[2]]
    if name=='charAt':
        if not 0<=args[1]<len(text):
            raise guest_error('lang/StringIndexOutOfBoundsException','String index outside input')
        return ord(text[args[1]])
    if name=='length':
        return len(text)
    if name=='toString':
        return text
    if name=='isBlank':
        return int(not text.strip())
    if name=='matches':
        from .java_patterns import invoke as pattern
        matcher = pattern('Ljava/util/regex/Pattern;','matcher',[pattern('Ljava/util/regex/Pattern;','compile',[args[1]]),text])
        return pattern('Ljava/util/regex/Matcher;','matches',[matcher])
    return NotImplemented


def builder(obj,name,args):
    text = obj.text
    if name=='setLength' and 0<=args[1]<=1<<20:
        obj.text = text[:args[1]].ljust(args[1],'\0')
        return
    if name=='charAt':
        if not 0<=args[1]<len(text):
            raise guest_error('lang/StringIndexOutOfBoundsException','Index outside builder')
        return ord(text[args[1]])
    if name in ('substring','subSequence'):
        return text[args[1]:args[2] if len(args)>2 else None]
    if name=='indexOf':
        return text.find(args[1],args[2] if len(args)>2 else 0)
    if name=='reverse':
        obj.text = text[::-1]
    elif name=='deleteCharAt':
        obj.text = text[:args[1]]+text[args[1]+1:]
    elif name=='delete':
        obj.text = text[:args[1]]+text[args[2]:]
    elif name=='insert':
        part = chr(args[2]&0xffff) if isinstance(args[2],int) and len(text)<=8192 else str(getattr(args[2],'text',args[2]))
        if len(text)+len(part)>1<<20:
            raise ValueError('String builder exceeds size limit')
        obj.text = text[:args[1]]+part+text[args[1]:]
    elif name=='replace':
        obj.text = text[:args[1]]+args[3]+text[args[2]:]
    elif name=='setCharAt':
        obj.text = text[:args[1]]+chr(args[2]&0xffff)+text[args[1]+1:]
    else:
        return NotImplemented
    return None if name=='setCharAt' else obj


def sequence(owner,obj,name,args):
    from . import java
    if name=='<init>':
        obj.children.clear()
        return
    items = obj.children
    if name in ('push','addElement'):
        items.append(java.array_item(args[1]))
        return args[1] if name=='push' else None
    if name in ('pop','peek','lastElement','firstElement'):
        if not items:
            raise guest_error('util/EmptyStackException' if owner.endswith('Stack;') else 'util/NoSuchElementException','')
        item = items[0] if name=='firstElement' else items.pop() if name=='pop' else items[-1]
        return java.array_value(item)
    if name in ('empty','isEmpty'):
        return int(not items)
    if name=='elementAt':
        return java.invoke('Ljava/util/ArrayList;','get',args)
    if name=='removeAllElements':
        items.clear()
        return
    return java.invoke('Ljava/util/ArrayList;',name,args)


def decimal(value):
    if isinstance(value,Widget):
        return value.fields['value']
    try:
        return Decimal(repr(value) if isinstance(value,float) else str(value))
    except InvalidOperation:
        raise guest_error('lang/NumberFormatException','Invalid decimal') from None


def boxed(value):
    return Widget(DECIMAL,str(value),fields={'value':value})


BUFFER = 'Ljava/nio/ByteBuffer;'
DATA_OUT = 'Ljava/io/DataOutputStream;'
SYMBOLS = 'Ljava/text/DecimalFormatSymbols;'
NUMBER_FORMAT = 'Ljava/text/NumberFormat;'


def typed_buffer(obj,name,args):
    import struct
    from .dalvik import as_float, signed
    state = obj.fields
    floating = obj.kind=='Ljava/nio/FloatBuffer;'
    width = 4 if floating else 2
    data,pos,limit = state['data'],state['pos'],state['limit']
    if name in ('position','limit'):
        key = 'pos' if name=='position' else 'limit'
        if len(args)==1:
            return state[key]
        if not 0<=args[1]<=(limit if key=='pos' else len(data)//width):
            raise ValueError('Guest buffer position outside range')
        state[key] = args[1]
        state['pos'] = min(state['pos'],state['limit'])
        return obj
    if name in ('clear','flip','rewind'):
        state['limit'] = pos if name=='flip' else len(data)//width if name=='clear' else limit
        state['pos'] = 0
        return obj
    if name in ('remaining','capacity','hasRemaining'):
        return {'remaining':limit-pos,'capacity':len(data)//width,'hasRemaining':int(limit>pos)}[name]
    if name in ('put','get'):
        write = name=='put'
        bulk = len(args)>1 and isinstance(args[1],list)
        absolute = not bulk and len(args)==(3 if write else 2)
        start = args[1] if absolute else pos
        offset,count = (args[2:4] if len(args)==4 else (0,len(args[1]))) if bulk else (0,1)
        if bulk and not 0<=offset<=offset+count<=len(args[1]):
            raise ValueError('Invalid guest array range')
        if not 0<=start<=start+count<=limit:
            raise guest_error('nio/BufferOverflowException' if write else 'nio/BufferUnderflowException','')
        fmt = state['order']+str(count)+('f' if floating else 'h')
        if write:
            values = args[1][offset:offset+count] if bulk else [args[-1]]
            struct.pack_into(fmt,data,width*start,*map(as_float if floating else lambda v:signed(v,16),values))
        else:
            values = struct.unpack_from(fmt,data,width*start)
            if bulk:
                args[1][offset:offset+count] = values
        if not absolute:
            state['pos'] += count
        return obj if bulk or write else values[0]
    return NotImplemented


def byte_buffer(obj,name,args):
    import struct
    if name in ('wrap','allocate','allocateDirect'):
        data = bytearray(raw_bytes(obj)) if name=='wrap' else bytearray(min(max(obj,0),1<<20))
        if name!='wrap' and obj>1<<20:
            raise ValueError('Guest byte buffer exceeds size limit')
        return Widget(BUFFER,fields={'data':data,'pos':0,'limit':len(data),'order':'>'})
    state = obj.fields
    data,pos,order = state['data'],state['pos'],state['order']
    sizes = {'':('b',1),'Short':('h',2),'Int':('i',4),'Long':('q',8),'Float':('f',4),'Double':('d',8),'Char':('H',2)}
    if name in ('asFloatBuffer','asShortBuffer'):
        width = 4 if name=='asFloatBuffer' else 2
        view = memoryview(data)[pos:state['limit']]
        return Widget('Ljava/nio/'+name[2:]+';',fields=dict(data=view,pos=0,limit=len(view)//width,order=order))
    if name=='order':
        if len(args)==1:
            return 'BIG_ENDIAN' if order=='>' else 'LITTLE_ENDIAN'
        state['order'] = '<' if 'LITTLE' in str(getattr(args[1],'text',args[1])) else '>'
        return obj
    if name in ('position','limit'):
        if len(args)==1:
            return state['pos' if name=='position' else 'limit']
        state['pos' if name=='position' else 'limit'] = max(0,min(len(data),args[1]))
        return obj
    if name in ('remaining','hasRemaining','capacity'):
        left = state['limit']-pos
        return {'remaining':left,'hasRemaining':int(left>0),'capacity':len(data)}[name]
    if name in ('rewind','flip','clear'):
        state['limit'] = pos if name=='flip' else len(data) if name=='clear' else state['limit']
        state['pos'] = 0
        return obj
    if name=='array':
        return [b if b<128 else b-256 for b in data]
    suffix = name[3:]
    if name[:3] in ('get','put') and suffix in sizes:
        code,size = sizes[suffix]
        rest = args[1:]
        if name=='get' and rest and isinstance(rest[0],list):
            target = rest[0]
            count = len(target) if len(rest)==1 else rest[2]
            start = 0 if len(rest)==1 else rest[1]
            if pos+count>state['limit']:
                raise guest_error('nio/BufferUnderflowException','')
            target[start:start+count] = [b if b<128 else b-256 for b in data[pos:pos+count]]
            state['pos'] = pos+count
            return obj
        if name=='put' and rest and isinstance(rest[0],list):
            chunk = raw_bytes(rest[0] if len(rest)==1 else rest[0][rest[1]:rest[1]+rest[2]])
            if pos+len(chunk)>state['limit']:
                raise guest_error('nio/BufferOverflowException','')
            data[pos:pos+len(chunk)] = chunk
            state['pos'] = pos+len(chunk)
            return obj
        reading = name.startswith('get')
        absolute = len(rest)==(1 if reading else 2 if suffix not in ('Long','Double') else 3) and not (reading and not rest)
        at = rest[0] if absolute else pos
        if not 0<=at<=state['limit']-size:
            raise guest_error('nio/BufferUnderflowException' if reading else 'nio/BufferOverflowException','')
        if reading:
            if not absolute:
                state['pos'] = pos+size
            return struct.unpack_from(order+code,data,at)[0]
        value = rest[1] if absolute else rest[0]
        if code in 'fd':
            value = float(value)
        else:
            bits = size*8
            value &= (1<<bits)-1
            if code!='H' and value>=1<<(bits-1):
                value -= 1<<bits
        struct.pack_into(order+code,data,at,value)
        if not absolute:
            state['pos'] = pos+size
        return obj
    return NotImplemented


def data_out(obj,name,args):
    import struct
    if name=='<init>':
        obj.fields['sink'] = args[1]
        return
    sink = obj.fields.get('sink')
    if name in ('flush','close'):
        return
    if name=='size':
        return obj.fields.get('written',0)
    codes = {'writeInt':'>i','writeShort':'>h','writeLong':'>q','writeByte':'>b','writeBoolean':'>b','writeChar':'>H',
             'writeFloat':'>f','writeDouble':'>d'}
    if name in codes:
        code = codes[name]
        value = float(args[1]) if code[1] in 'fd' else args[1]
        if code[1] not in 'fd':
            bits = struct.calcsize(code)*8
            value &= (1<<bits)-1
            if code[1]!='H' and value>=1<<(bits-1):
                value -= 1<<bits
        chunk = struct.pack(code,value)
    elif name=='writeUTF':
        text = args[1].encode('utf-8')
        chunk = struct.pack('>H',len(text)&65535)+text
    elif name in ('writeBytes','writeChars'):
        chunk = args[1].encode('latin-1','replace') if name=='writeBytes' else args[1].encode('utf-16-be')
    elif name=='write':
        chunk = bytes([args[1]&255]) if isinstance(args[1],int) else raw_bytes(
            args[1] if len(args)==2 else args[1][args[2]:args[2]+args[3]])
    else:
        return NotImplemented
    obj.fields['written'] = obj.fields.get('written',0)+len(chunk)
    if isinstance(sink,Widget) and sink.kind=='Ljava/io/ByteArrayOutputStream;':
        invoke(sink.kind,'write',[sink,[b if b<128 else b-256 for b in chunk]])
        return
    if isinstance(sink,Widget) and 'fileStore' in sink.fields:
        from .java_files import append_bytes
        append_bytes(sink,chunk)  # An app-private file in the session's store.
        return
    raise guest_error('io/IOException','Session storage is read-only')


def uri(obj,name,args):
    from urllib.parse import urlsplit
    if name=='<init>' or name=='create':
        text = args[1] if name=='<init>' else obj
        if not isinstance(text,str) or len(text)>2048 or ' ' in text:
            raise guest_error('net/URISyntaxException' if name=='<init>' else 'java/lang/IllegalArgumentException','Invalid URI')
        if name=='create':
            return Widget('Ljava/net/URI;',text)
        obj.text = text
        return
    parts = urlsplit(obj.text)
    answers = {'toString':obj.text,'toASCIIString':obj.text,'getScheme':parts.scheme or 0,'getHost':parts.hostname or 0,
               'getPath':parts.path,'getRawPath':parts.path,'getQuery':parts.query or 0,'getRawQuery':parts.query or 0,
               'getFragment':parts.fragment or 0,'getAuthority':parts.netloc or 0,'isAbsolute':int(bool(parts.scheme)),
               'getSchemeSpecificPart':obj.text.split(':',1)[-1],'hashCode':hash(obj.text)&0x7fffffff}
    if name=='getPort':
        try:
            return parts.port or -1
        except ValueError:
            return -1
    if name=='equals':
        return int(isinstance(args[1],Widget) and args[1].kind==obj.kind and args[1].text==obj.text)
    return answers.get(name,NotImplemented)


def number_format(owner,obj,name,args):
    if name in ('getInstance','getNumberInstance','getIntegerInstance','getPercentInstance','getCurrencyInstance'):
        style = name[3:-8].lower() or 'number'
        return Widget(NUMBER_FORMAT,fields={'style':style,'max':0 if style in ('integer','percent') else 3,'min':0,'group':1})
    if not isinstance(obj,Widget) or obj.kind!=NUMBER_FORMAT:
        return NotImplemented
    state = obj.fields
    setters = {'setMaximumFractionDigits':'max','setMinimumFractionDigits':'min','setGroupingUsed':'group',
               'setMinimumIntegerDigits':'int','setMaximumIntegerDigits':'maxint'}
    if name in setters:
        state[setters[name]] = args[1]
        if name=='setMinimumFractionDigits':
            state['max'] = max(state['max'],args[1])
        elif name=='setMaximumFractionDigits':
            state['min'] = min(state['min'],args[1])
        return
    if name in ('setRoundingMode','setParseIntegerOnly','setCurrency'):
        return
    if name=='format':
        value = args[1]
        if isinstance(value,Widget):
            value = value.fields.get('value',0)
        value = float(value)*(100 if state['style']=='percent' else 1)
        text = f"{value:{',' if state['group'] else ''}.{max(0,min(state['max'],20))}f}"
        if '.' in text:
            whole,fraction = text.split('.')
            fraction = fraction.rstrip('0').ljust(max(0,state['min']),'0')
            text = whole+('.'+fraction if fraction else '')
        whole = text.split('.')[0].lstrip('-').replace(',','')
        if len(whole)<state.get('int',1):
            text = text.replace(whole,whole.zfill(state['int']),1)
        return {'percent':text+'%','currency':'$'+text}.get(state['style'],text)
    if name=='parse':
        try:
            number = float(str(args[1]).replace(',','').rstrip('%'))
        except ValueError:
            raise guest_error('text/ParseException','Unparseable number') from None
        return int(number) if number.is_integer() else number
    return NotImplemented


FORMAT_SPEC = re.compile(r'%(?:(\d+)\$)?([-#+ 0,(<]*)(\d+)?(?:\.(\d+))?([a-zA-Z%])')
WRITERS = ('Ljava/io/StringWriter;','Ljava/io/PrintWriter;','Ljava/io/BufferedWriter;')
QUEUES = {'Ljava/util/concurrent/LinkedBlockingQueue;','Ljava/util/concurrent/LinkedBlockingDeque;',
          'Ljava/util/concurrent/ArrayBlockingQueue;','Ljava/util/concurrent/ConcurrentLinkedQueue;',
          'Ljava/util/concurrent/ConcurrentLinkedDeque;','Ljava/util/LinkedList$Queue;','Ljava/util/concurrent/BlockingQueue;'}
TIME_UNITS = {'NANOSECONDS':1,'MICROSECONDS':10**3,'MILLISECONDS':10**6,'SECONDS':10**9,'MINUTES':60*10**9,
              'HOURS':3600*10**9,'DAYS':86400*10**9}
CLOSEABLE = ('Ljava/io/Closeable;','Ljava/lang/AutoCloseable;','Ljava/io/InputStream;','Ljava/io/OutputStream;',
             'Ljava/io/Reader;','Ljava/io/Writer;','Ljava/io/Flushable;')


# Common entries of the platform's MIME map, by file extension. Unknown names give null.
CONTENT_TYPES = {'html':'text/html','htm':'text/html','txt':'text/plain','css':'text/css','js':'application/javascript',
                 'mjs':'application/javascript','json':'application/json','xml':'text/xml','png':'image/png',
                 'jpg':'image/jpeg','jpeg':'image/jpeg','gif':'image/gif','webp':'image/webp','svg':'image/svg+xml',
                 'ico':'image/x-icon','wasm':'application/wasm','woff':'font/woff','woff2':'font/woff2',
                 'ttf':'font/ttf','otf':'font/otf','mp3':'audio/mpeg','ogg':'audio/ogg','wav':'audio/x-wav',
                 'mp4':'video/mp4','webm':'video/webm','pdf':'application/pdf','zip':'application/zip'}
INET_OWNERS = {'Ljava/net/InetAddress;','Ljava/net/Inet4Address;','Ljava/net/Inet6Address;'}


def inet(name, args):
    """InetAddress for literal addresses. The guest has no network, so host names do not resolve."""
    import ipaddress
    obj = args[0] if args else None
    def address(value, host=''):
        kind = 'Ljava/net/Inet4Address;' if value.version==4 else 'Ljava/net/Inet6Address;'
        return Widget(kind,host or str(value),fields={'inet':value,'host':host})
    if name in ('getByName','getAllByName'):
        text = obj if isinstance(obj,str) else ''
        if not text:
            found = address(ipaddress.ip_address('127.0.0.1'),'localhost')
        elif text=='localhost':
            found = address(ipaddress.ip_address('127.0.0.1'),'localhost')
        else:
            try:
                found = address(ipaddress.ip_address(text.strip('[]')))
            except ValueError:
                raise guest_error('net/UnknownHostException','Unable to resolve host "'+text+'": No address associated with hostname') from None
        return [found] if name=='getAllByName' else found
    if name in ('getByAddress',):
        raw = args[-1]
        if not isinstance(raw,list) or len(raw) not in (4,16):
            raise guest_error('net/UnknownHostException','addr is of illegal length')
        host = args[0] if len(args)==2 and isinstance(args[0],str) else ''
        return address(ipaddress.ip_address(bytes(b&255 for b in raw)),host)
    if name in ('getLoopbackAddress','getLocalHost'):
        return address(ipaddress.ip_address('127.0.0.1'),'localhost')
    if not isinstance(obj,Widget) or 'inet' not in obj.fields:
        return NotImplemented
    value = obj.fields['inet']
    if name=='getHostAddress':
        return str(value)
    if name in ('getHostName','getCanonicalHostName'):
        return obj.fields['host'] or str(value)  # No reverse lookup without a network.
    if name=='getAddress':
        return [b-256 if b>127 else b for b in value.packed]
    if name=='toString':
        return obj.fields['host']+'/'+str(value)
    checks = {'isLoopbackAddress':'is_loopback','isAnyLocalAddress':'is_unspecified','isLinkLocalAddress':'is_link_local',
              'isSiteLocalAddress':'is_private','isMulticastAddress':'is_multicast'}
    if name in checks:
        return int(getattr(value,checks[name]))
    if name=='equals':
        other = args[1]
        return int(isinstance(other,Widget) and other.fields.get('inet')==value)
    if name=='hashCode':
        return int.from_bytes(value.packed[-4:],'big',signed=True)
    return NotImplemented


def message_number(value, style=''):
    """NumberFormat.getInstance() in the US locale: grouping, at most three fraction digits, half-even."""
    from decimal import Decimal, ROUND_HALF_EVEN
    if style=='integer':
        number = Decimal(repr(value) if isinstance(value,float) else value).quantize(Decimal(1),ROUND_HALF_EVEN)
        return f'{int(number):,}'
    if isinstance(value,float):
        if value!=value:
            return 'NaN'
        if value in (float('inf'),float('-inf')):
            return ('-' if value<0 else '')+'∞'
        number = Decimal(repr(value)).quantize(Decimal('0.001'),ROUND_HALF_EVEN).normalize()
        whole,_,fraction = f'{number:f}'.partition('.')
        sign = '-' if whole.startswith('-') else ''
        text = sign+f'{abs(int(whole)):,}'
        if sign and int(whole)==0 and not fraction.strip('0'):
            text = '-0'
        return text+('.'+fraction if fraction.strip('0') else '')
    return f'{value:,}'


def message_format(pattern, values):
    """java.text.MessageFormat: {n}, {n,number}, {n,number,integer} and quoting. Other styles are refused."""
    if not isinstance(pattern,str) or len(pattern)>4096:
        raise ValueError('Unsupported Java message format')
    values = values if isinstance(values,list) else [values]
    out,i,quoted = [],0,False
    while i<len(pattern):
        c = pattern[i]
        if c=="'":
            if i+1<len(pattern) and pattern[i+1]=="'":
                out.append("'")
                i += 2
                continue
            quoted = not quoted
        elif quoted or c!='{':
            if c=='}' and not quoted:
                raise guest_error('lang/IllegalArgumentException','Unmatched braces in the pattern.')
            out.append(c)
        else:
            end = pattern.find('}',i)
            if end<0:
                raise guest_error('lang/IllegalArgumentException','Unmatched braces in the pattern.')
            parts = [part.strip() for part in pattern[i+1:end].split(',')]
            if not parts[0].isdigit():
                raise guest_error('lang/IllegalArgumentException','can\'t parse argument number: '+parts[0])
            index = int(parts[0])
            kind = parts[1] if len(parts)>1 else ''
            style = parts[2] if len(parts)>2 else ''
            if kind not in ('','number') or style not in ('','integer') or '{' in pattern[i+1:end]:
                raise ValueError('Unsupported Java message format style')
            if index>=len(values):
                out.append('{'+parts[0]+'}')
            else:
                value = values[index]
                if value is None:
                    out.append('null')
                elif isinstance(value,bool) or not isinstance(value,(int,float)):
                    if kind=='number':
                        raise guest_error('lang/IllegalArgumentException','Cannot format given Object as a Number')
                    out.append(java_format('%s',[value]))
                else:
                    out.append(message_number(value,style))
            i = end+1
            continue
        i += 1
    return ''.join(out)


def java_format(fmt,values):
    """java.lang.String.format for the conversions apps use for display text."""
    if not isinstance(fmt,str) or len(fmt)>4096:
        raise ValueError('Unsupported Java string format')
    values = list(values) if isinstance(values,list) else [values]
    out,last,ordinal,previous = [],0,0,None
    for match in FORMAT_SPEC.finditer(fmt):
        out.append(fmt[last:match.start()])
        last = match.end()
        index,flags,width,precision,conversion = match.groups()
        if conversion=='%':
            out.append('%')
            continue
        if conversion=='n':
            out.append('\n')
            continue
        if '<' in flags:
            position = previous
        elif index:
            position = int(index)-1
        else:
            position,ordinal = ordinal,ordinal+1
        if position is None or not 0<=position<len(values):
            raise guest_error('util/MissingFormatArgumentException','Format specifier '+match.group(0))
        previous = position
        value = values[position]
        if isinstance(value,Widget):
            value = value.fields.get('value',value.text) if 'value' in value.fields else value.text
        lower = conversion.lower()
        align = '<' if '-' in flags else '>'
        fill = '0' if '0' in flags and '-' not in flags else ' '
        size = width or ''
        try:
            if lower=='s':
                text = 'null' if value is None else str(value)
                text = text[:int(precision)] if precision else text
            elif lower=='b':
                text = 'false' if value in (0,None,False) else 'true'
            elif lower=='c':
                text = chr(value&0xffff) if isinstance(value,int) else str(value)[:1]
            elif lower in ('d','x','o'):
                number = int(value)
                if lower=='d':
                    text = format(abs(number),',d' if ',' in flags else 'd')
                    sign = '-' if number<0 else '+' if '+' in flags else ' ' if ' ' in flags else ''
                    if '(' in flags and number<0:
                        text,sign = '('+text+')',''
                else:
                    if number<0:
                        number &= (1<<64)-1 if number<-(1<<31) else (1<<32)-1
                    text = format(number,lower)
                    sign = ('0x' if lower=='x' else '0') if '#' in flags else ''
                if fill=='0' and size:
                    text = sign+text.zfill(int(size)-len(sign))
                else:
                    text = sign+text
                fill = ' '
            elif lower in ('f','e','g'):
                number = float(value)
                spec = (',' if ',' in flags and lower=='f' else '')+'.'+(precision or '6')+lower
                text = format(abs(number),spec)
                sign = '-' if number<0 else '+' if '+' in flags else ' ' if ' ' in flags else ''
                text = sign+(text.zfill(int(size)-len(sign)) if fill=='0' and size else text)
                fill = ' '
            elif lower=='h':
                text = format(hash(value)&0xffffffff,'x')
            else:
                raise ValueError('Unsupported Java string format')
        except (TypeError,ValueError):
            raise guest_error('util/IllegalFormatConversionException',conversion+' != '+type(value).__name__) from None
        if conversion.isupper():
            text = text.upper()
        out.append(format(text,fill+align+str(size)) if size else text)
    out.append(fmt[last:])
    return ''.join(out)


def writer(owner,obj,name,args):
    """StringWriter, and a PrintWriter or BufferedWriter over one."""
    state = obj.fields
    if name=='<init>':
        sink = args[1] if len(args)>1 else None
        if obj.kind=='Ljava/io/StringWriter;':
            state['buffer'] = ''
        elif isinstance(sink,Widget) and 'buffer' in sink.fields or isinstance(sink,Widget) and 'sink' in sink.fields:
            state['sink'] = sink
        else:
            raise guest_error('io/FileNotFoundException','Session storage is read-only')
        return
    target = obj
    while 'sink' in target.fields:
        target = target.fields['sink']
    if name in ('write','print','println','append','printf','format'):
        value = args[1] if len(args)>1 else ''
        if name in ('printf','format'):
            value = java_format(args[-2],args[-1])
        elif name=='write' and isinstance(value,int):
            value = chr(value&0xffff)
        elif name=='write' and isinstance(value,list):
            value = ''.join(chr(c&0xffff) for c in value[args[2]:args[2]+args[3]] if isinstance(c,int)) if len(args)>3 else ''.join(chr(c&0xffff) for c in value)
        elif isinstance(value,str) and name=='write' and len(args)>3:
            value = value[args[2]:args[2]+args[3]]
        elif isinstance(value,Widget):
            value = value.text
        elif isinstance(value,float):
            value = repr(value)
        text = str(value)+('\n' if name=='println' else '')
        if len(target.fields['buffer'])+len(text)>1<<20:
            raise ValueError('String writer exceeds size limit')
        target.fields['buffer'] += text
        return obj if name in ('append','printf','format') else None
    if name in ('newLine',):
        target.fields['buffer'] += '\n'
        return
    if name in ('toString','getBuffer'):
        return target.fields['buffer'] if name=='toString' else Widget('Ljava/lang/StringBuffer;',target.fields['buffer'])
    if name in ('flush','close','checkError'):
        return 0 if name=='checkError' else None
    return NotImplemented


def properties(obj,name,args):
    table = obj.fields.setdefault('properties',{})
    if name=='<init>':
        return
    if name in ('setProperty','put'):
        old = table.get(args[1],0)
        table[args[1]] = args[2]
        return old
    if name in ('getProperty','get'):
        return table.get(args[1],args[2] if len(args)>2 else 0)
    if name=='load':
        data = args[1].fields.get('data') if isinstance(args[1],Widget) else None
        if isinstance(data,(bytes,bytearray)):
            for line in bytes(data).decode('latin-1').splitlines()[:4096]:
                line = line.strip()
                if line and line[0] not in '#!':
                    key,_,value = line.replace(':','=',1).partition('=')
                    table[key.strip()] = value.strip()
        return
    if name in ('stringPropertyNames','keySet'):
        return Widget('Ljava/util/Set;',children=[Widget('TextView',key,fields={'value':key}) for key in table])
    if name in ('containsKey','isEmpty','size','store','clear'):
        return {'containsKey':lambda:int(args[1] in table),'isEmpty':lambda:int(not table),'size':lambda:len(table),
                'store':lambda:None,'clear':table.clear}[name]()
    return NotImplemented


INTEGER_BITS = {'Ljava/lang/Integer;':32,'Ljava/lang/Long;':64,'Ljava/lang/Short;':16,'Ljava/lang/Byte;':8}
DIGITS = '0123456789abcdefghijklmnopqrstuvwxyz'


def parse_integer(text, radix=10, bits=32):
    """Integer.parseInt and its relatives: Java syntax and range, NumberFormatException otherwise."""
    def bad():
        return guest_error('lang/NumberFormatException','For input string: "'+str(text)+'"'+
                           ('' if radix==10 else ' under radix '+str(radix)))
    if not isinstance(text,str):
        raise guest_error('lang/NumberFormatException','Cannot parse null string')
    if not 2<=radix<=36:
        raise guest_error('lang/NumberFormatException','radix '+str(radix)+' out of range')
    body = text[1:] if text[:1] in '+-' else text
    if not body or any(DIGITS.find(c.lower())<0 or DIGITS.find(c.lower())>=radix for c in body) or not body.isascii():
        raise bad()
    value = int(body,radix)*(-1 if text[:1]=='-' else 1)
    if not -(1<<(bits-1))<=value<(1<<(bits-1)):
        raise bad()
    return value


def extra(owner,name,args):
    obj = args[0] if args else None
    if owner in INTEGER_BITS and (name.startswith('parse') and name[5:] in ('Int','Long','Short','Byte')
                                  or name=='valueOf' and isinstance(obj,str)):
        return parse_integer(obj,args[1] if len(args)>1 else 10,INTEGER_BITS[owner])
    if owner in ('Ljava/lang/Long;','Ljava/lang/Integer;','Ljava/lang/Boolean;') and name in ('getLong','getInteger','getBoolean'):
        # System properties: the session sets none an app would read this way.
        return 0 if name=='getBoolean' else args[1] if len(args)>1 else 0
    if owner in INTEGER_BITS and name=='decode' and isinstance(obj,str):
        sign = '-' if obj.startswith('-') else ''
        body = obj.lstrip('+-')
        radix = 16 if body.lower().startswith(('0x','#')) else 8 if body.startswith('0') and len(body)>1 else 10
        body = body[2:] if body.lower().startswith('0x') else body[1:] if radix!=10 else body
        return parse_integer(sign+body,radix,INTEGER_BITS[owner])
    if name in ('retainAll','removeAll','containsAll') and isinstance(obj,Widget) and len(args)==2 and owner.startswith('Ljava/util/'):
        from .java import SET_TYPES, items
        other = items(args[1]) if isinstance(args[1],(list,Widget)) else []
        if name=='containsAll':
            mine = items(obj)
            return int(all(item in mine for item in other))
        keep = name=='retainAll'
        if obj.kind in SET_TYPES or not obj.children and obj.fields and owner.endswith('Set;'):
            before = len(obj.fields)
            for key in [k for k in obj.fields if (k in other)!=keep]:
                del obj.fields[key]
            return int(len(obj.fields)!=before)
        from .java import array_value
        before = len(obj.children)
        obj.children[:] = [c for c in obj.children if (array_value(c) in other)==keep]
        return int(len(obj.children)!=before)
    if owner in QUEUES:
        from .java import invoke as java_invoke
        alias = {'put':'add','take':'poll','offer':'offer','drainTo':None}.get(name,name)
        if name=='offer' and len(args)>2:
            args = args[:2]
        if alias is None:
            return 0
        return java_invoke('Ljava/util/ArrayDeque;',alias,args)
    if isinstance(obj,Widget) and obj.kind in WRITERS and (owner in WRITERS or owner in ('Ljava/io/Writer;','Ljava/lang/Appendable;')):
        return writer(owner,obj,name,args)
    if owner=='Ljava/util/Properties;' and isinstance(obj,Widget):
        return properties(obj,name,args)
    if owner=='Ljava/util/concurrent/TimeUnit;' and isinstance(obj,str) and obj in TIME_UNITS and (name.startswith('to') or name=='convert'):
        if name=='convert':
            source = args[-1]
            amount = args[1]*TIME_UNITS.get(source,1)//TIME_UNITS[obj]
        else:
            target = {'toNanos':'NANOSECONDS','toMicros':'MICROSECONDS','toMillis':'MILLISECONDS','toSeconds':'SECONDS',
                      'toMinutes':'MINUTES','toHours':'HOURS','toDays':'DAYS'}.get(name)
            if target is None:
                return NotImplemented
            amount = args[1]*TIME_UNITS[obj]//TIME_UNITS[target]
        return max(-(1<<63),min((1<<63)-1,amount))
    if name=='close' and (owner in CLOSEABLE or owner.startswith('Ljava/io/')):
        return
    if name in ('read','ready','skip') and isinstance(obj,Widget) and isinstance(obj.fields.get('text'),str):
        text,pos = obj.fields['text'],obj.fields.get('pos',0)
        if name=='ready':
            return int(pos<len(text))
        if name=='skip':
            step = max(0,min(args[1],len(text)-pos))
            obj.fields['pos'] = pos+step
            return step
        if len(args)==1:
            obj.fields['pos'] = pos+1
            return ord(text[pos]) if pos<len(text) else -1
        target = args[1]
        start,count = (args[2],args[3]) if len(args)>3 else (0,len(target))
        chunk = text[pos:pos+count]
        if not chunk:
            return -1
        target[start:start+len(chunk)] = [ord(c) for c in chunk]
        obj.fields['pos'] = pos+len(chunk)
        return len(chunk)
    if owner=='Ljava/util/Objects;':
        if name=='equals':
            a,b = args[0],args[1]
            return int(a is b or (not isinstance(a,Widget) and not isinstance(b,Widget) and a==b)
                       or (isinstance(a,Widget) and isinstance(b,Widget) and a.kind==b.kind and a.kind.startswith('Ljava/lang/') and a.text==b.text))
        if name in ('isNull','nonNull'):
            return int((obj in (0,None))==(name=='isNull'))
        if name in ('hash','hashCode'):
            values = obj if name=='hash' and isinstance(obj,list) else [obj]
            h = 1
            for v in values:
                h = (31*h+(hash(v.text if isinstance(v,Widget) else v)&0x7fffffff if v not in (0,None) else 0))&0xffffffff
            return h-(1<<32) if h>=1<<31 else h
        if name=='toString':
            return 'null' if obj in (0,None) and len(args)==1 else args[1] if obj in (0,None) else obj.text if isinstance(obj,Widget) else str(obj)
        if name=='requireNonNullElse':
            return args[1] if obj in (0,None) else obj
    if owner in ('Ljava/lang/Number;','Ljava/lang/Integer;','Ljava/lang/Long;','Ljava/lang/Short;','Ljava/lang/Byte;',
                 'Ljava/lang/Double;','Ljava/lang/Float;') and name in ('byteValue','shortValue','intValue','longValue',
                                                                          'floatValue','doubleValue') and isinstance(obj,(int,float)):
        if name in ('floatValue','doubleValue'):
            return float(obj)
        bits = {'byteValue':8,'shortValue':16,'intValue':32,'longValue':64}[name]
        value = int(obj)&((1<<bits)-1)
        return value-(1<<bits) if value>=1<<(bits-1) else value
    if owner in ('Ljava/lang/Long;','Ljava/lang/Integer;','Ljava/lang/Short;','Ljava/lang/Byte;','Ljava/lang/Character;',
                 'Ljava/lang/Double;','Ljava/lang/Float;','Ljava/lang/Boolean;') and name=='compare':
        a,b = (args[0],args[2]) if len(args)==4 else (args[0],args[1])
        return (a>b)-(a<b)
    if owner in ('Ljava/lang/reflect/AccessibleObject;','Ljava/lang/reflect/Method;','Ljava/lang/reflect/Constructor;') and name=='setAccessible':
        return
    if owner=='Ljava/lang/Class;' and isinstance(obj,str):
        simple = obj.rsplit('/',1)[-1].rstrip(';')
        answers = {'isAnonymousClass':int(simple.rsplit('$',1)[-1].isdigit() if '$' in simple else 0),
                   'isLocalClass':0,'isMemberClass':int('$' in simple),'isArray':int(obj.startswith('[')),
                   'isPrimitive':int(len(obj)==1),'isSynthetic':0}
        if name in answers:
            return answers[name]
        if name=='getClassLoader':
            return Widget('Ljava/lang/ClassLoader;')
    if owner in ('Ljava/io/OutputStream;','Ljava/io/FilterOutputStream;') and name in ('write','flush'):
        if isinstance(obj,Widget) and obj.kind in ('Ljava/io/ByteArrayOutputStream;',DATA_OUT):
            return invoke(obj.kind,name,args)
        if name=='flush':
            return
        raise guest_error('io/IOException','Session storage is read-only')
    if owner in ('Ljava/lang/Double;','Ljava/lang/Float;') and name in ('parseDouble','parseFloat'):
        try:
            text = obj.strip()
            return float(text.rstrip('dDfF') if text[-1:] in 'dDfF' and not text.lower().endswith('inity') else text)
        except (AttributeError,ValueError):
            raise guest_error('lang/NumberFormatException','For input string: "'+str(obj)+'"') from None
    if owner==BUFFER:
        return byte_buffer(obj,name,args)
    if owner.startswith('Ljava/nio/') and getattr(obj,'kind',None) in ('Ljava/nio/FloatBuffer;','Ljava/nio/ShortBuffer;'):
        return typed_buffer(obj,name,args)
    if owner=='Ljava/nio/ByteOrder;' and name=='nativeOrder':
        return 'LITTLE_ENDIAN'
    if owner==DATA_OUT and isinstance(obj,Widget):
        return data_out(obj,name,args)
    if owner=='Ljava/net/URI;':
        return uri(obj,name,args)
    if owner==NUMBER_FORMAT:
        return number_format(owner,obj,name,args)
    if owner=='Ljava/util/TimeZone;':
        if name in ('useDaylightTime','inDaylightTime','getRawOffset','getOffset','getDSTSavings','observesDaylightTime'):
            return 0  # Session time zones are UTC.
        if name in ('getID','getDisplayName') and isinstance(obj,Widget):
            return obj.text or 'UTC'
        if name=='getDefault':
            return Widget('TimeZone','UTC')
    if owner in ('Ljava/net/Socket;','Ljava/net/ServerSocket;','Ljava/net/DatagramSocket;','Ljava/net/MulticastSocket;'):
        if name=='<init>' and len(args)>1:
            raise guest_error('net/ConnectException' if owner=='Ljava/net/Socket;' else 'java/net/SocketException',
                              'Network is unavailable in the session')
        if name in ('connect','bind','getInputStream','getOutputStream','accept','send','receive'):
            raise guest_error('net/SocketException','Network is unavailable in the session')
        if name in ('<init>','close','setSoTimeout','setReuseAddress','setTcpNoDelay','setKeepAlive','setBroadcast',
                    'setReceiveBufferSize','setSendBufferSize','shutdownInput','shutdownOutput'):
            return
        if name in ('isClosed','isConnected','isBound'):
            return int(name=='isClosed')
    if owner==SYMBOLS and isinstance(obj,Widget):
        if name.startswith('set') and len(args)==2:
            obj.fields[name[3:]] = args[1]
            return
        if name.startswith('get') and name[3:] in obj.fields:
            return obj.fields[name[3:]]
    if name=='putAll' and isinstance(obj,Widget) and isinstance(args[1],Widget) and owner.endswith('Map;'):
        obj.fields.update(args[1].fields)
        return
    if owner in ('Ljava/util/Deque;','Ljava/util/ArrayDeque;','Ljava/util/Queue;') and isinstance(obj,Widget):
        if name=='clear':
            obj.children.clear()
            return
        if name=='size':
            return len(obj.children)
        from .java import array_item, array_value
        if name in ('peekFirst','peekLast','getFirst','getLast','pollFirst','pollLast','removeFirst','removeLast','remove','element'):
            if not obj.children:
                if name.startswith(('peek','poll')):
                    return 0
                raise guest_error('util/NoSuchElementException','')
            index = -1 if name.endswith('Last') else 0
            return array_value(obj.children[index] if name.startswith(('peek','get','element')) else obj.children.pop(index))
        if name in ('offerFirst','offerLast'):
            obj.children.insert(0 if name=='offerFirst' else len(obj.children),array_item(args[1]))
            return 1
    if owner=='Ljava/util/Collections;' and name.startswith(('unmodifiable','synchronized','checked')) and isinstance(obj,Widget):
        return obj  # A view that the guest only reads.
    if owner in ('Ljava/util/List;','Ljava/util/Set;') and name=='copyOf':
        source = obj.children if isinstance(obj,Widget) else obj if isinstance(obj,list) else []
        from .java import array_item, array_value
        return Widget(owner,children=[array_item(array_value(c) if isinstance(c,Widget) else c) for c in source])
    if owner=='Ljava/util/Collections;' and name=='reverse':
        (obj.children if isinstance(obj,Widget) else obj).reverse()
        return
    if owner=='Ljava/time/temporal/WeekFields;':
        if name in ('of','ISO','SUNDAY_START'):
            first,minimal = week_rule(name,args)
            return Widget(owner,fields={'first':first,'minimal':minimal})
        if isinstance(obj,str) and obj in ('ISO','SUNDAY_START'):
            obj = Widget(owner,fields=dict(zip(('first','minimal'),week_rule(obj,[]))))  # The static constants.
        if name=='getFirstDayOfWeek' and isinstance(obj,Widget):
            return day_of_week(obj.fields.get('first',0))
        if name=='getMinimalDaysInFirstWeek' and isinstance(obj,Widget):
            return obj.fields.get('minimal',4)
    if owner=='Ljava/time/DayOfWeek;':
        value = day_call(obj,name,args)
        if value is not NotImplemented:
            return value
    return NotImplemented


COLLECTIONS = {'Ljava/util/'+name+';' for name in (
    'ArrayList','LinkedList','Vector','Stack','ArrayDeque','HashMap','LinkedHashMap','TreeMap','Hashtable',
    'IdentityHashMap','HashSet','LinkedHashSet','TreeSet')}


def invoke(owner,name,args):
    obj = args[0] if args else None
    value = extra(owner,name,args)
    if value is not NotImplemented:
        return value
    if isinstance(obj,Widget) and 'console' in obj.fields and owner in (
            'Ljava/io/PrintStream;','Ljava/io/OutputStream;','Ljava/io/FilterOutputStream;','Ljava/lang/Appendable;'):
        if name in ('print','println','write','flush','close'):
            return None
        if name in ('printf','format','append'):
            return obj
        if name=='checkError':
            return 0
    if name=='clone' and owner in COLLECTIONS and isinstance(obj,Widget):
        # A shallow copy: the same elements in a new collection.
        return Widget(obj.kind,obj.text,children=list(obj.children),fields=dict(obj.fields))
    if owner=='Ljava/lang/String;':
        if name=='<init>':
            return new_string(args[1:])
        if name=='equalsIgnoreCase':
            return int(isinstance(args[1],str) and obj.lower()==args[1].lower())
    if owner in ('Ljava/lang/String;','Ljava/lang/CharSequence;') and isinstance(obj,str):
        value = text_call(obj,name,args)
        if value is not NotImplemented:
            return value
    if owner in ('Ljava/util/Stack;','Ljava/util/Vector;'):
        return sequence(owner,obj,name,args)
    if owner=='Ljava/io/File;':
        if name in ('exists','isDirectory','canRead','canWrite','canExecute','delete','isHidden'):
            return 0  # Session storage holds no host files.
        if name in ('length','lastModified','getFreeSpace','getTotalSpace','getUsableSpace'):
            return 0
        path = obj.text or 'guest-cache'
        if name in ('getAbsolutePath','getCanonicalPath'):
            return path
        if name in ('getAbsoluteFile','getCanonicalFile'):
            return obj
        if name=='getName':
            return path.rstrip('/').rpartition('/')[2]
        if name in ('getParent','getParentFile'):
            parent = path.rstrip('/').rpartition('/')[0]
            return 0 if not parent else parent if name=='getParent' else Widget(owner,parent)
        if name=='isAbsolute':
            return int(path.startswith('/'))
        if name=='equals':
            return int(isinstance(args[1],Widget) and args[1].kind==owner and (args[1].text or 'guest-cache')==path)
        if name=='createNewFile':
            raise guest_error('io/IOException','Session storage is read-only')
    if owner=='Ljava/io/FileWriter;' and name=='<init>':
        raise guest_error('io/IOException','Session storage is read-only')
    if owner=='Ljava/util/TimeZone;' and name=='getTimeZone':
        return Widget('TimeZone',obj if obj in ('UTC','GMT') else 'GMT')
    if owner in ('Ljava/util/List;','Ljava/util/ArrayList;') and name in ('getLast','getFirst','removeLast','removeFirst'):
        if not obj.children:
            raise guest_error('util/NoSuchElementException','')
        from .java import array_value
        index = -1 if name.endswith('Last') else 0
        return array_value(obj.children.pop(index) if name.startswith('remove') else obj.children[index])
    if owner=='Ljava/text/Collator;':
        if name=='getInstance':
            return Widget(owner)
        if name=='compare':
            a,b = (str(v).lower() for v in args[1:3])
            return int(a>b)-int(a<b)
        if name in ('setStrength','setDecomposition'):
            return
    if owner in ('Ljava/lang/StringBuilder;','Ljava/lang/StringBuffer;') and isinstance(obj,Widget):
        value = builder(obj,name,args)
        if value is not NotImplemented:
            return value
    if owner=='Ljava/util/HashMap;' and name=='isEmpty':
        return int(not obj.fields)
    if name=='setStackTrace':
        return
    if owner=='Ljava/lang/Class;' and name=='desiredAssertionStatus':
        return 0
    if owner=='Ljava/lang/System;' and name=='setProperty':
        return 0
    if owner=='Ljava/util/TimeZone;' and name=='getAvailableIDs':
        return ['UTC']
    if owner=='Ljava/util/UUID;' and name=='<init>':
        import uuid
        obj.text = str(uuid.UUID(int=(args[1]&(1<<64)-1)<<64 | args[3]&(1<<64)-1))
        return
    if owner=='Ljava/util/Collections;' and name=='shuffle':
        # Collections.shuffle: swap each position from the end with one drawn by nextInt(i).
        from . import java_random
        rng = args[1].fields['rng'] if len(args)>1 else java_random.SHARED
        items = obj.children
        for i in range(len(items),1,-1):
            j = rng.next_int(i)
            items[i-1],items[j] = items[j],items[i-1]
        return
    if owner=='Ljava/util/Arrays;' and name=='copyOfRange':
        start,end = args[1:3]
        if not 0<=start<=len(obj) or not start<=end<=start+4096:
            raise guest_error('lang/ArrayIndexOutOfBoundsException','Array range outside input')
        return obj[start:end]+[0]*(end-max(start,len(obj)) if end>len(obj) else 0)
    if owner=='Ljava/util/Map;' and name=='isEmpty':
        return int(not obj.fields)
    if owner=='Ljava/io/ByteArrayOutputStream;':
        data = obj.fields.setdefault('data',bytearray())
        if name=='<init>':
            return
        if name=='write':
            chunk = bytes([args[1]&255]) if isinstance(args[1],int) else raw_bytes(
                args[1] if len(args)==2 else args[1][args[2]:args[2]+args[3]])
            if len(data)+len(chunk)>1<<20:
                raise ValueError('Guest byte stream exceeds size limit')
            data += chunk
            return
        if name=='toByteArray':
            return [b if b<128 else b-256 for b in data]
        if name=='toString':
            return data.decode('utf-8','replace')
        if name=='size':
            return len(data)
        if name in ('close','flush','reset'):
            if name=='reset':
                data.clear()
            return
    if owner=='Ljava/util/logging/Level;' and isinstance(obj,str) and obj in LOG_LEVELS:
        if name=='intValue':
            return LOG_LEVELS[obj]
        if name in ('getName','toString','getLocalizedName'):
            return obj
        if name=='parse':
            return obj
    if owner=='Ljava/util/logging/Logger;' and name=='isLoggable':
        return int(isinstance(args[1],str) and LOG_LEVELS.get(args[1],0)>=LOG_LEVELS['INFO'])  # The default level.
    if owner=='Ljava/util/logging/Logger;':
        if name=='getLogger':
            return Widget(owner,obj if isinstance(obj,str) else '')
        if name in ('info','warning','severe','fine','finer','finest','config','log','setLevel','addHandler','setUseParentHandlers'):
            return  # Guest log text is discarded.
    if owner=='Ljava/lang/reflect/Field;' and name=='setAccessible':
        return
    if name=='valueOf' and owner in ('Ljava/lang/Byte;','Ljava/lang/Short;'):
        return int(obj)
    if name=='of' and owner in ('Ljava/util/Set;','Ljava/util/HashSet;'):
        values = args[0] if len(args)==1 and isinstance(args[0],list) else args
        return Widget('Ljava/util/HashSet;',fields=dict.fromkeys(values,True))
    if name=='getStackTrace':
        # Guest frames are not recorded. Apps read element 0 for log lines.
        return [Widget('Ljava/lang/StackTraceElement;','guest.Unknown.unknown(Unknown Source)') for _ in range(8)]
    if owner=='Ljava/lang/StackTraceElement;' and isinstance(obj,Widget):
        return {'getClassName':'guest.Unknown','getMethodName':'unknown','getFileName':0,'getLineNumber':-1,
                'toString':obj.text,'isNativeMethod':0}.get(name,NotImplemented)
    if name=='printStackTrace':
        return
    if owner=='Ljava/lang/Class;':
        if name in NO_REFLECTION:
            raise guest_error('lang/'+NO_REFLECTION[name]+'Exception','Reflection is unavailable in the guest')
        if name in ('getDeclaredFields','getFields','getMethods','getDeclaredMethods'):
            return []
    if owner=='Ljava/text/MessageFormat;':
        if name=='<init>' and isinstance(obj,Widget):
            message_format(args[1],[])  # Validate the pattern now, as the constructor does.
            obj.fields['pattern'] = args[1]
            return
        if name=='format' and isinstance(obj,str):  # static format(String, Object...)
            return message_format(obj,args[1] if len(args)>1 else [])
        if name=='format' and isinstance(obj,Widget) and 'pattern' in obj.fields and len(args)==2:
            return message_format(obj.fields['pattern'],args[1])
        if name in ('toPattern',) and isinstance(obj,Widget):
            return obj.fields.get('pattern','')
    if owner=='Ljava/net/URLConnection;' and name=='guessContentTypeFromName':
        extension = str(args[0]).rpartition('/')[2].rpartition('.')[2].lower() if '.' in str(args[0]) else ''
        return CONTENT_TYPES.get(extension,0)
    if owner in INET_OWNERS:
        return inet(name,args)
    if name=='newKeySet' and owner in ('Ljava/util/concurrent/ConcurrentHashMap;','Ljava/util/HashMap;'):
        return Widget('Ljava/util/HashSet;')
    if owner=='Ljava/util/concurrent/Semaphore;':
        if name=='<init>':
            obj.fields['permits'] = args[1]
            return
        if name=='availablePermits':
            return obj.fields['permits']
        if name=='release':
            obj.fields['permits'] += args[1] if len(args)>1 else 1
            return
        if name in ('acquire','tryAcquire'):
            count = args[1] if len(args)==2 and name=='acquire' else 1
            if obj.fields['permits']<count:
                if name=='tryAcquire':
                    return 0
                raise ValueError('Guest semaphore would block the only thread')
            obj.fields['permits'] -= count
            return 1 if name=='tryAcquire' else None
    if owner=='Ljava/security/SecureRandom;':
        from . import java_random
        if name=='<init>':
            obj.fields['rng'] = java_random.SecureRandom()
            return
        if name in ('getInstance','getInstanceStrong'):
            return Widget(owner,fields={'rng':java_random.SecureRandom()})
        if name=='generateSeed':
            seed = [0]*max(0,min(args[1],4096))
            obj.fields['rng'].next_bytes(seed)
            return seed
        from . import java
        return java.invoke('Ljava/util/Random;',name,args)
    if owner=='Ljava/text/DecimalFormatSymbols;':
        if name in ('getInstance','<init>'):
            return Widget(owner) if name=='getInstance' else None
        marks = {'getDecimalSeparator':'.','getGroupingSeparator':',','getMinusSign':'-','getZeroDigit':'0'}
        if name in marks:
            return ord(marks[name])
    if owner==DECIMAL:
        if name=='<init>':
            obj.fields['value'] = decimal(args[1])
            obj.text = str(obj.fields['value'])
            return
        if name=='valueOf':
            return boxed(decimal(obj))
        value = decimal(obj)
        if name in ('add','subtract','multiply'):
            other = decimal(args[1])
            return boxed(value+other if name=='add' else value-other if name=='subtract' else value*other)
        if name=='setScale' and 0<=args[1]<=64:
            mode = args[2] if len(args)>2 else 7
            mode = {'HALF_UP':4,'DOWN':1,'HALF_EVEN':6}.get(mode,mode)
            scaled = value.quantize(Decimal(1).scaleb(-args[1]),ROUNDING.get(mode),context=WIDE)
            if mode not in ROUNDING and scaled!=value:
                raise guest_error('lang/ArithmeticException','Rounding necessary')
            return boxed(scaled)
        if name=='compareTo':
            other = decimal(args[1])
            return int(value>other)-int(value<other)
        if name=='divide':
            other = decimal(args[1])
            if other==0:
                raise guest_error('lang/ArithmeticException','Division by zero')
            rest = args[2:]
            if len(rest)==2 and isinstance(rest[0],int):  # scale and rounding mode
                mode = {'HALF_UP':4,'DOWN':1,'HALF_EVEN':6,'UP':0,'CEILING':2,'FLOOR':3,'HALF_DOWN':5}.get(rest[1],rest[1])
                return boxed(WIDE.divide(value,other).quantize(Decimal(1).scaleb(-rest[0]),ROUNDING.get(mode),context=WIDE))
            quotient = value/other
            if not rest and quotient.as_tuple().exponent<-32:
                raise guest_error('lang/ArithmeticException','Non-terminating decimal expansion')
            return boxed(quotient)
        if name in ('negate','abs','signum'):
            return boxed(-value) if name=='negate' else boxed(abs(value)) if name=='abs' else (value>0)-(value<0)
        if name=='scale':
            return -value.as_tuple().exponent
        if name in ('doubleValue','floatValue'):
            return float(value)
        if name in ('intValue','longValue'):
            # Truncate toward zero, then keep the low 32 or 64 bits, as Java does.
            bits = 32 if name=='intValue' else 64
            whole = int(value)&((1<<bits)-1)
            return whole-(1<<bits) if whole>=1<<(bits-1) else whole
        if name in ('toString','toPlainString'):
            return format(value,'f')
    if owner=='Ljava/net/NetworkInterface;' and name=='getNetworkInterfaces':
        return 0  # The guest has no network interfaces.
    if owner=='Ljava/lang/Runtime;' and name=='exec':
        raise guest_error('io/IOException','No shell in the local guest')
    if owner=='Ljava/io/FileInputStream;' and name=='<init>':
        raise guest_error('io/FileNotFoundException','No such file in session storage')
    raise ValueError('Unsupported Java method '+owner+'.'+name)


DAY_NAMES = ('MONDAY','TUESDAY','WEDNESDAY','THURSDAY','FRIDAY','SATURDAY','SUNDAY')
# CLDR weekData: regions whose week starts on Sunday, and regions that need 4 days in the first week.
SUNDAY_FIRST = set('AG AS BD BR BS BT BW BZ CA CN CO DM DO ET GT GU HK HN ID IL IN JM JP KE KH KR LA MH MM MO MT '
                   'MX MZ NI NP PA PE PH PK PR PT PY SA SG SV TH TT TW UM US VE VI WS YE ZA ZW'.split())
FOUR_DAYS = set('AD AN AT AX BE BG CH CZ DE DK EE ES FI FJ FO FR GB GF GG GI GP GR HU IE IM IS IT JE LI LT LU MC '
                'MQ NL NO PL RE RU SE SJ SK SM VA'.split())


def day_of_week(ordinal):
    return Widget('Ljava/time/DayOfWeek;',DAY_NAMES[ordinal],fields={'name':DAY_NAMES[ordinal],'ordinal':ordinal})


def week_rule(name, args):
    """(first day ordinal, minimal days) for WeekFields.ISO, SUNDAY_START, of(Locale) or of(DayOfWeek, int)."""
    if name=='ISO':
        return 0,4
    if name=='SUNDAY_START':
        return 6,1
    if len(args)>=2 and isinstance(args[0],Widget) and args[0].kind=='Ljava/time/DayOfWeek;':
        return args[0].fields['ordinal'],args[1]
    from .java import locale_id
    region = locale_id(args[0] if args else None).partition('_')[2][:2]
    return (6 if region in SUNDAY_FIRST else 0),(4 if region in FOUR_DAYS else 1)


def day_call(obj, name, args):
    """java.time.DayOfWeek in English."""
    if name=='of':
        if not (isinstance(obj,int) and 1<=obj<=7):
            from .dalvik import GuestException
            raise GuestException('Ljava/time/DateTimeException;',f'Invalid value for DayOfWeek: {obj}')
        return day_of_week(obj-1)
    if name=='values':
        return [day_of_week(i) for i in range(7)]
    if not isinstance(obj,Widget) or 'ordinal' not in obj.fields:
        return NotImplemented
    ordinal = obj.fields['ordinal']
    if name=='getValue':
        return ordinal+1
    if name=='ordinal':
        return ordinal
    if name in ('name','toString'):
        return DAY_NAMES[ordinal]
    if name in ('plus','minus'):
        step = args[1] if name=='plus' else -args[1]
        return day_of_week((ordinal+step)%7)
    if name=='getDisplayName':
        full = DAY_NAMES[ordinal].title()
        style = args[1] if isinstance(args[1],str) else 'FULL'
        return full if style.startswith('FULL') else full[:3] if style.startswith('SHORT') else full[0]
    if name=='compareTo':
        return ordinal-args[1].fields['ordinal']
    return NotImplemented
