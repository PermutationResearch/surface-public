"""Guest Java collection, string and numeric operations for DEX calls."""
import math
import re
from struct import pack, unpack

from . import java_random
from .java_random import JavaRandom
from .native import Widget, box, unbox


def wide(value):
    if isinstance(value,float):
        return value
    return unpack('<d',pack('<Q',value & ((1<<64)-1)))[0]


def calculate(kind,x,y):
    if kind==11:
        return x+y
    if kind==12:
        return x-y
    if kind==13:
        return x*y
    if kind==14:
        if y:
            return x/y
        return math.copysign(math.inf,x*math.copysign(1,y)) if x else math.nan
    return math.fmod(x,y) if y else math.nan


def array_item(value):
    if isinstance(value,Widget):
        return value
    return Widget('TextView',text=str(value),fields={'value':value})


def array_value(item):
    # Only array_item's text wrapper is unwrapped. A map entry also has a 'value' field.
    return item.fields.get('value',item) if item.kind=='TextView' else item


DEQUES = {'Ljava/util/ArrayDeque;','Ljava/util/LinkedList;','Ljava/util/concurrent/ConcurrentLinkedDeque;',
          'Ljava/util/concurrent/LinkedBlockingDeque;'}  # Kept in children, first element first.
SEQUENCED = {'addFirst','addLast','getFirst','getLast','removeFirst','removeLast'}  # Java 21, Android 15.


def sequenced(owner, name, obj):
    """SequencedCollection calls on a list kept in children, first element first."""
    return (name in SEQUENCED and owner in ('Ljava/util/List;','Ljava/util/LinkedList;','Ljava/util/ArrayList;')
            and isinstance(obj,Widget) and obj.kind in DEQUES|{'Ljava/util/ArrayList;'})


SET_TYPES = {'Ljava/util/HashSet;','Ljava/util/LinkedHashSet;','Ljava/util/TreeSet;',
             'Ljava/util/concurrent/CopyOnWriteArraySet;','Ljava/util/EnumSet;'}


def items(obj):
    if isinstance(obj,list):
        return obj[:]
    if obj.kind=='Ljava/util/TreeSet;':
        return sorted(obj.fields)
    if obj.kind=='Ljava/util/EnumSet;':
        return sorted(obj.fields,key=lambda item:item.fields['ordinal'])
    if obj.kind in SET_TYPES:
        return list(obj.fields)
    return [array_value(v) for v in obj.children]


SYSTEM_PROPERTIES = {'line.separator':'\n','file.separator':'/','path.separator':':','os.name':'Linux','os.arch':'aarch64'}


CHARACTER_TESTS = {'isWhitespace','isSpaceChar','isLetter','isDigit','isLetterOrDigit','isAlphabetic','isUpperCase',
                   'isLowerCase','isTitleCase','isISOControl','isDefined','isHighSurrogate','isLowSurrogate',
                   'isSurrogate','toUpperCase','toLowerCase','toTitleCase','getNumericValue','isJavaIdentifierStart',
                   'isJavaIdentifierPart','isIdeographic','isValidCodePoint','isBmpCodePoint','isSupplementaryCodePoint',
                   'charCount'}


def character(name, code):
    """Character's static tests by Unicode category, as Java defines each."""
    import unicodedata
    if name in ('isValidCodePoint','isBmpCodePoint','isSupplementaryCodePoint','charCount'):
        return {'isValidCodePoint':0<=code<=0x10ffff,'isBmpCodePoint':0<=code<=0xffff,
                'isSupplementaryCodePoint':0x10000<=code<=0x10ffff,'charCount':2 if code>=0x10000 else 1}[name]*1
    if not 0<=code<=0x10ffff:
        return 0 if name.startswith('is') else -1 if name=='getNumericValue' else code
    if name in ('isHighSurrogate','isLowSurrogate','isSurrogate'):
        low,high = {'isHighSurrogate':(0xd800,0xdbff),'isLowSurrogate':(0xdc00,0xdfff),'isSurrogate':(0xd800,0xdfff)}[name]
        return int(low<=code<=high)
    ch = chr(code)
    category = unicodedata.category(ch) if not 0xd800<=code<=0xdfff else 'Cs'
    if name in ('toUpperCase','toLowerCase','toTitleCase'):
        mapped = ch.lower() if name=='toLowerCase' else ch.upper() if name=='toUpperCase' else ch.title()
        return ord(mapped) if len(mapped)==1 else code  # A one-to-many mapping keeps the character.
    if name=='getNumericValue':
        if ch.isascii() and ch.isalnum():
            return int(ch,36)
        value = unicodedata.numeric(ch,-1)
        return int(value) if value>=0 and value==int(value) else -2 if value>=0 else -1
    if name=='isWhitespace':  # Space separators except no-break spaces, plus the ASCII controls Java lists.
        return int(category in ('Zs','Zl','Zp') and code not in (0xa0,0x2007,0x202f) or 9<=code<=13 or 0x1c<=code<=0x1f)
    tests = {'isSpaceChar':category in ('Zs','Zl','Zp'),'isLetter':category[0]=='L','isDigit':category=='Nd',
             'isLetterOrDigit':category[0]=='L' or category=='Nd','isAlphabetic':category[0]=='L' or category=='Nl',
             'isUpperCase':category=='Lu','isLowerCase':category=='Ll','isTitleCase':category=='Lt',
             'isISOControl':code<=0x1f or 0x7f<=code<=0x9f,'isDefined':category!='Cn',
             'isIdeographic':'CJK' in unicodedata.name(ch,'') and category=='Lo',
             'isJavaIdentifierStart':category[0]=='L' or category in ('Nl','Sc','Pc'),
             'isJavaIdentifierPart':category[0]=='L' or category in ('Nl','Sc','Pc','Nd','Mn','Mc')
                                    or code<=8 or 0xe<=code<=0x1b or 0x7f<=code<=0x9f or category=='Cf'}
    return int(tests[name])


def java_math(name, x):
    """java.lang.Math on doubles: IEEE results (Infinity, NaN, signed zero) where Python's math raises."""
    if name in ('floor','ceil'):
        if not math.isfinite(x) or x==0:
            return x  # Infinity, NaN and both zeros are their own floor and ceiling.
        result = float(getattr(math,name)(x))
        return -0.0 if result==0 and x<0 else result  # Math.ceil(-0.5) is -0.0.
    if math.isnan(x):
        return math.nan
    if name in ('log','log10'):
        return -math.inf if x==0 else math.nan if x<0 else math.inf if math.isinf(x) else getattr(math,name)(x)
    if name=='sqrt':
        return math.nan if x<0 else math.sqrt(x)
    if name in ('exp','expm1'):
        if x==math.inf:
            return math.inf
        try:
            return getattr(math,name)(x)
        except OverflowError:
            return math.inf
    try:
        return float(getattr(math,name)(x))
    except ValueError:
        return math.nan  # asin/acos outside [-1, 1], and sin/cos/tan of Infinity.


def java_pow(x, y):
    try:
        return math.pow(x,y)
    except ZeroDivisionError:
        return math.inf
    except ValueError:
        if x==0 and y<0:
            # 0 to a negative power: Infinity, negative for -0.0 raised to an odd integer.
            return -math.inf if math.copysign(1,x)<0 and y==int(y) and int(y)%2 else math.inf
        return math.nan  # A negative base to a non-integer power.
    except OverflowError:
        return -math.inf if x<0 and y==int(y) and int(y)%2 else math.inf


IDENTITY = {}  # id(object) -> (object, hash); the object is kept so its id is never reused while hashed.


def identity_hash(obj):
    """System.identityHashCode: stable for an object's life, 0 for null, distinct per object."""
    if obj in (0,None) and not isinstance(obj,(Widget,list)):
        return 0
    entry = IDENTITY.get(id(obj))
    if entry is None or entry[0] is not obj:
        if len(IDENTITY)>=1<<16:
            IDENTITY.clear()
        entry = IDENTITY[id(obj)] = obj,(0x9e3779b1*(len(IDENTITY)+1))&0x7fffffff or 1
    return entry[1]


def string_hash(text):
    """String.hashCode: s[0]*31^(n-1) + ... in 32-bit arithmetic."""
    h = 0
    for ch in text:
        h = (31*h+ord(ch))&0xffffffff
    return h if h<0x80000000 else h-0x100000000


LOCALE_CONSTANTS = {'US':'en_US','UK':'en_GB','ENGLISH':'en','ROOT':'','CANADA':'en_CA','CANADA_FRENCH':'fr_CA',
                    'FRENCH':'fr','FRANCE':'fr_FR','GERMAN':'de','GERMANY':'de_DE','ITALIAN':'it','ITALY':'it_IT',
                    'JAPANESE':'ja','JAPAN':'ja_JP','KOREAN':'ko','KOREA':'ko_KR','CHINESE':'zh','CHINA':'zh_CN',
                    'PRC':'zh_CN','SIMPLIFIED_CHINESE':'zh_CN','TAIWAN':'zh_TW','TRADITIONAL_CHINESE':'zh_TW'}
LANGUAGES = {'en':'English','fr':'French','de':'German','it':'Italian','es':'Spanish','pt':'Portuguese','nl':'Dutch',
             'ja':'Japanese','ko':'Korean','zh':'Chinese','ru':'Russian','pl':'Polish','cs':'Czech','sv':'Swedish'}
COUNTRIES = {'US':'United States','GB':'United Kingdom','CA':'Canada','FR':'France','DE':'Germany','IT':'Italy',
             'JP':'Japan','KR':'South Korea','CN':'China','TW':'Taiwan','ES':'Spain','AU':'Australia'}
ISO3 = {'en':'eng','fr':'fra','de':'deu','it':'ita','es':'spa','pt':'por','nl':'nld','ja':'jpn','ko':'kor','zh':'zho'}


def locale_id(value):
    """A Locale as 'lang_COUNTRY'. Constants arrive as their field names; built locales as Widgets."""
    if isinstance(value,Widget):
        return value.text or ''
    if isinstance(value,str):
        return LOCALE_CONSTANTS.get(value,value)
    return 'en_US'


def locale(owner,name,args):
    """java.util.Locale. The session runs in en_US; other locales are identifiers only."""
    obj = args[0] if args else None
    if name=='getDefault':
        return 'US'
    if name=='<init>' and isinstance(obj,Widget):
        parts = [part for part in args[1:] if isinstance(part,str)]
        obj.text = '_'.join([parts[0].lower()]+[part.upper() for part in parts[1:2]]+parts[2:3]) if parts else ''
        return None
    if name=='forLanguageTag':
        parts = obj.replace('_','-').split('-') if isinstance(obj,str) else []
        language = parts[0].lower() if parts and parts[0]!='und' else ''
        region = next((part.upper() for part in parts[1:] if len(part)==2 or part.isdigit()),'')
        return Widget(owner,language+('_'+region if region else ''))
    if name=='getAvailableLocales':
        return [Widget(owner,tag) for tag in ('en_US','en_GB','fr_FR','de_DE')]
    tag = locale_id(obj)
    language,_,rest = tag.partition('_')
    country = rest.split('_')[0]
    if name=='getLanguage':
        return language
    if name=='getCountry':
        return country
    if name in ('getVariant','getScript'):
        return rest.split('_')[1] if name=='getVariant' and '_' in rest else ''
    if name=='toString':
        return tag
    if name=='toLanguageTag':
        return '-'.join(part for part in (language or 'und',country) if part)
    if name=='getISO3Language':
        return ISO3.get(language,language)
    if name in ('getDisplayLanguage','getDisplayCountry','getDisplayName'):
        language_name = LANGUAGES.get(language,language)
        country_name = COUNTRIES.get(country,country)
        if name=='getDisplayLanguage':
            return language_name
        if name=='getDisplayCountry':
            return country_name
        return language_name+(f' ({country_name})' if country else '')
    if name=='equals':
        return int(isinstance(args[1],(str,Widget)) and locale_id(args[1])==tag)
    if name=='hashCode':
        return string_hash(tag)
    return NotImplemented


def invoke(owner,name,args):
    obj = args[0] if args else None
    if owner=='Ljava/util/GregorianCalendar;':
        owner = 'Ljava/util/Calendar;'
    if owner in ('Ljava/util/Calendar;','Ljava/util/Date;','Ljava/text/SimpleDateFormat;','Ljava/text/DateFormat;',
                 'Ljava/text/DateFormatSymbols;'):
        from .java_dates import date_call
        return date_call(owner,name,args)
    if owner.startswith('Ljava/util/regex/'):
        from . import java_patterns
        return java_patterns.invoke(owner,name,args)
    if owner=='Ljava/lang/String;' and name in ('replaceAll','replaceFirst') and isinstance(obj,str):
        from .java_patterns import replace_all
        return replace_all(obj,args[1],args[2],name=='replaceFirst')
    if owner=='Ljava/net/URL;' and name=='<init>' and len(args)==2 and isinstance(args[1],str):
        if not args[1].startswith(('https://','http://')):
            from .dalvik import GuestException
            raise GuestException('Ljava/net/MalformedURLException;', 'Unsupported URL scheme')
        obj.text = args[1]
        return
    if (owner=='Ljava/net/Socket;' and (name=='connect' or (name=='<init>' and len(args)>=3))
            or owner=='Ljava/net/URL;' and name in ('openConnection','openStream')):
        from .dalvik import GuestException
        raise GuestException('Ljava/io/IOException;', 'Network unavailable in local guest')
    if owner=='Ljava/lang/Class;':
        if name=='forName' and obj=='android.os.Build$VERSION':
            return 'Landroid/os/Build$VERSION;'
        if name in ('getField','getDeclaredField') and obj=='Landroid/os/Build$VERSION;' and args[1]=='SDK_INT':
            return Widget('Ljava/lang/reflect/Field;',fields={'value':28})
    if owner=='Ljava/lang/reflect/Field;' and name in ('get','getInt') and isinstance(obj,Widget) and 'value' in obj.fields:
        return obj.fields['value']
    if owner=='Ljava/util/concurrent/ThreadLocalRandom;':
        if name=='current':
            return Widget(owner,fields={'rng':JavaRandom()})
        owner = 'Ljava/util/Random;'
    if owner=='Ljava/lang/System;' and name=='gc':
        return  # Advisory only. Guest allocation accounting still applies.
    if owner=='Ljava/lang/System;' and name=='arraycopy':
        src,start,dst,pos,count = args
        if (not isinstance(src,list) or not isinstance(dst,list) or min(start,pos,count)<0
                or start+count>len(src) or pos+count>len(dst)):
            raise ValueError('Invalid Java arraycopy bounds')
        dst[pos:pos+count] = src[start:start+count]
        return
    if owner=='Ljava/util/Map$Entry;' and name in ('getKey','getValue'):
        return obj.fields['key' if name=='getKey' else 'value']
    if owner in ('Ljava/util/Map$Entry;','Ljava/util/AbstractMap$SimpleEntry;') and name=='setValue' and isinstance(obj,Widget):
        # An entry from entrySet writes through to its map, as the platform's entries do.
        previous,obj.fields['value'] = obj.fields['value'],args[1]
        if isinstance(obj.fields.get('map'),Widget):
            obj.fields['map'].fields[obj.fields['key']] = args[1]
        return previous
    if owner.startswith('Ljava/') and owner.endswith('Exception;') and name=='<init>':
        obj.text = args[1] if len(args)>1 and isinstance(args[1],str) else ''
        return
    if owner=='Ljava/lang/System;' and name=='lineSeparator':
        return '\n'
    if owner=='Ljava/util/Arrays;' and name=='fill':
        start,end = (0,len(obj)) if len(args)==2 else args[1:3]
        if not 0<=start<=end<=len(obj):
            raise ValueError('Java array fill bounds')
        obj[start:end] = [args[-1]]*(end-start)
        return
    if owner=='Ljava/util/TimerTask;':
        if name=='<init>':
            obj.fields['cancelled'] = False
            return
        if name=='cancel':
            active = not obj.fields.get('cancelled') and obj.fields.get('scheduled',False)
            obj.fields['cancelled'] = True
            return int(active)
    if owner=='Ljava/util/ArrayDeque;' or (owner in ('Ljava/util/Deque;','Ljava/util/Queue;') and isinstance(obj,Widget)
                                         and obj.kind in DEQUES and name!='<init>') or sequenced(owner,name,obj):
        if name=='<init>':
            obj.children.clear()
            return
        if name in ('push','addFirst','addLast','add','offer'):
            obj.children.insert(0 if name in ('push','addFirst') else len(obj.children),array_item(args[1]))
            return 1 if name in ('offer','add') else None
        if name=='isEmpty':
            return int(not obj.children)
        if name in ('iterator','descendingIterator'):
            values = [array_value(c) for c in obj.children]
            return values[::-1] if name=='iterator' else values  # Host iterators pop from the end.
        if name in ('poll','pop','peek'):
            if not obj.children and name!='pop':
                return 0
            return array_value(obj.children[0] if name=='peek' else obj.children.pop(0))
    if owner=='Ljava/lang/Runtime;':
        if name=='maxMemory':
            return 64*1024*1024
        if name=='getRuntime':
            return Widget(owner)
        if name=='availableProcessors':
            return 1  # DEX execution is single threaded.
    if owner=='Ljava/util/Timer;':
        if name=='<init>':
            obj.fields['cancelled'] = False
            return
        if name=='cancel':
            obj.fields['cancelled'] = True
            return
        if name.startswith('schedule') and obj.fields['cancelled']:
            raise ValueError('Timer cancelled')
    if owner=='Ljava/lang/invoke/VarHandle;' and name in ('storeStoreFence','fullFence','loadLoadFence'):
        return  # No concurrent guest memory access.
    if owner=='Ljava/util/concurrent/locks/ReentrantReadWriteLock;':
        # Guest threads run one slice at a time, so a lock is never contended; holds are counted.
        if name=='<init>':
            obj.fields['read'] = Widget(owner[:-1]+'$ReadLock;',fields={'holds':0})
            obj.fields['write'] = Widget(owner[:-1]+'$WriteLock;',fields={'holds':0})
            return
        if name in ('readLock','writeLock'):
            return obj.fields[name[:-4]]
        if name=='isWriteLocked':
            return int(bool(obj.fields['write'].fields['holds']))
        if name in ('getReadLockCount','getReadHoldCount'):
            return obj.fields['read'].fields['holds']
        if name=='getWriteHoldCount':
            return obj.fields['write'].fields['holds']
    if owner in ('Ljava/util/concurrent/locks/ReentrantLock;','Ljava/util/concurrent/locks/Lock;',
                 'Ljava/util/concurrent/locks/ReentrantReadWriteLock$ReadLock;',
                 'Ljava/util/concurrent/locks/ReentrantReadWriteLock$WriteLock;') and isinstance(obj,Widget):
        if name=='<init>':
            obj.fields['holds'] = 0
            return
        if name in ('lock','tryLock','lockInterruptibly'):
            obj.fields['holds'] = obj.fields.get('holds',0)+1
            return 1 if name=='tryLock' else None
        if name=='unlock':
            if not obj.fields.get('holds'):
                from .dalvik import GuestException
                raise GuestException('Ljava/lang/IllegalMonitorStateException;','')
            obj.fields['holds'] -= 1
            return
        if name=='getHoldCount':
            return obj.fields['holds']
        if name in ('isLocked','isHeldByCurrentThread'):
            return int(bool(obj.fields['holds']))
    if owner=='Ljava/lang/Character;':
        if name=='valueOf':
            return chr(obj & 65535)
        if name=='charValue':
            return ord(obj)
        if name=='digit':
            if 2<=args[1]<=36 and 0<=obj<=0x10ffff:
                try:
                    return int(chr(obj),args[1])
                except ValueError:
                    pass
            return -1
    if (owner,name)==('Ljava/lang/Object;','hashCode') or (owner,name)==('Ljava/lang/System;','identityHashCode'):
        if owner=='Ljava/lang/System;' or isinstance(obj,(Widget,list)):
            return identity_hash(obj)
        if isinstance(obj,str):
            return string_hash(obj)  # A String's own hashCode, reached through Object.
        if isinstance(obj,bool) or isinstance(obj,int):
            return int(obj)&0xffffffff if -(1<<31)<=obj<(1<<31) else ((obj^(obj>>32))&0xffffffff)  # Integer/Long.
    if owner=='Ljava/util/StringJoiner;' and isinstance(obj,Widget):
        fields = obj.fields
        if name=='<init>':
            fields.update(parts=[],delimiter=str(args[1]),prefix=str(args[2]) if len(args)>3 else '',
                          suffix=str(args[3]) if len(args)>3 else '',empty=None)
            return None
        if name=='add':
            part = args[1]
            fields['parts'].append('null' if part in (0,None) else part.text if isinstance(part,Widget) else str(part))
            return obj
        if name=='setEmptyValue':
            fields['empty'] = str(args[1])
            return obj
        if name in ('toString','length'):
            if not fields['parts'] and fields['empty'] is not None:
                text = fields['empty']
            else:
                text = fields['prefix']+fields['delimiter'].join(fields['parts'])+fields['suffix']
            return text if name=='toString' else len(text)
        if name=='merge':
            other = args[1].fields
            if other['parts']:
                fields['parts'].append(other['delimiter'].join(other['parts']))
            return obj
    if owner=='Ljava/time/format/DateTimeFormatter;' or isinstance(obj,Widget) and obj.kind=='DateTimeFormatter':
        from .java_dates import date_time_formatter
        value = date_time_formatter(name,args)
        if value is not NotImplemented:
            return value
    if owner=='Ljava/util/Map;' and name=='of':
        return Widget('MapView',fields=dict(zip(args[::2],args[1::2])))
    if owner=='Ljava/util/Collections;' and name=='unmodifiableList':
        return Widget('ListView',children=list(obj.children))
    if owner=='Ljava/io/InputStreamReader;' and name=='<init>' and getattr(args[1],'kind',None)=='InputStream':
        stream = args[1].fields
        encoding = args[2] if len(args)>2 else 'utf-8'
        encoding = encoding.text if isinstance(encoding,Widget) else encoding
        codecs = {'utf-8':'utf8','utf8':'utf8','utf_8':'utf8','us-ascii':'ascii','ascii':'ascii',
                  'iso-8859-1':'latin1','latin1':'latin1','utf-16':'utf16','utf-16le':'utf-16-le','utf-16be':'utf-16-be'}
        if not isinstance(encoding,str) or encoding.lower() not in codecs:
            raise ValueError('Unsupported Android asset encoding')
        obj.fields['text'] = bytes(stream['data'][stream['pos']:]).decode(codecs[encoding.lower()],'replace')
        return
    if owner=='Ljava/io/Closeable;' and name=='close' and obj.kind in (
            'Ljava/io/BufferedReader;','Ljava/io/InputStreamReader;'):
        obj.fields.clear()
        return
    if owner=='Ljava/io/BufferedReader;':
        if name=='<init>':
            source = args[1].fields
            obj.fields.update(text=source['text'][source.get('pos',0):],pos=0)
            return
        if name=='readLine':
            if 'text' not in obj.fields:
                raise ValueError('Closed Java reader')
            text,pos = obj.fields['text'],obj.fields['pos']
            if pos>=len(text):
                return 0
            end = min((i for i in (text.find('\n',pos),text.find('\r',pos)) if i>=0),default=len(text))
            obj.fields['pos'] = end+(2 if text.startswith('\r\n',end) else 1)
            return text[pos:end]
        if name=='close':
            obj.fields.clear()
            return
    if owner=='Ljava/util/List;' and name=='of':
        values = args[0] if len(args)==1 and isinstance(args[0],list) else args
        return Widget(owner,children=[array_item(value) for value in values])
    if owner=='Ljava/util/Collections;' and name=='unmodifiableMap':
        return Widget('MapView',fields=obj.fields.copy())
    if owner=='Ljava/util/Collections;' and name=='sort':
        if len(obj.children)<2:
            return
        if len(args)>1 and args[1]:
            raise ValueError('Unsupported Java comparator')
        obj.children.sort(key=array_value)
        return
    if owner=='Ljava/lang/String;' and name=='split':
        from .java_patterns import split
        return split(obj,args[1],args[2] if len(args)>2 else 0)
    if owner=='Ljava/lang/System;':
        if name=='getProperty':
            return SYSTEM_PROPERTIES.get(obj,args[1] if len(args)>1 else 0)
        if name=='getProperties':
            return Widget('Ljava/util/Properties;',fields={'properties':dict(SYSTEM_PROPERTIES)})
        if name=='currentTimeMillis':
            import time
            return time.time_ns()//1_000_000
        if name=='getenv':
            if obj=='PATH':
                return '/system/bin:/system/xbin'
            return 0 if args else Widget('Ljava/util/Map;')  # Otherwise empty guest environment.
    if owner=='Ljava/util/UUID;' and name=='randomUUID':
        import uuid
        return Widget('UUID',str(uuid.uuid4()))
    if owner=='Ljava/lang/ThreadLocal;':
        if name in ('<init>','remove'):
            obj.fields.pop('local',None)
            return
        if name=='set':
            obj.fields['local'] = args[1]
            return
        if name=='get':
            return obj.fields.get('local',0)
    if owner=='Ljava/lang/Character;' and name in CHARACTER_TESTS and isinstance(obj,(int,str)):
        return character(name,ord(obj) if isinstance(obj,str) else obj)
    if owner in ('Ljava/util/AbstractMap$SimpleImmutableEntry;','Ljava/util/Map$Entry;'):
        if name=='<init>':
            obj.fields.update(key=args[1],value=args[2])
            return
        if name in ('getKey','getValue'):
            return obj.fields['key' if name=='getKey' else 'value']
    if owner=='Ljava/lang/Class;' and name=='getPackage' and isinstance(obj,str):
        package = obj.removeprefix('L').rpartition('/')[0]
        return Widget('Ljava/lang/Package;',package.replace('/','.')) if package else 0
    if owner=='Ljava/lang/Package;' and name=='getName':
        return obj.text
    if owner=='Ljava/lang/Number;' and name in ('doubleValue','intValue','longValue','floatValue'):
        value = obj.fields['value'] if isinstance(obj,Widget) else obj
        return float(value) if name in ('doubleValue','floatValue') else int(value)
    if owner=='Ljava/lang/Float;' and name=='parseFloat':
        return unpack('<f',pack('<f',float(obj)))[0]
    if owner=='Ljava/lang/Class;' and name=='getName' and isinstance(obj,str):
        return obj.removeprefix('L').removesuffix(';').replace('/','.')
    if owner=='Ljava/lang/Float;' and name=='isNaN':
        from .dalvik import as_float
        return int(math.isnan(as_float(obj)))
    if owner in ('Ljava/lang/ref/WeakReference;','Ljava/lang/ref/Reference;'):
        if name=='<init>':
            obj.fields['referent'] = args[1]
            return
        if name=='get':
            return obj.fields.get('referent',0)
        if name=='clear':
            obj.fields.clear()
            return
    if owner=='Ljava/util/Objects;' and name=='requireNonNull':
        if obj is None or obj==0:
            raise ValueError('Null Java reference')
        return obj
    if owner=='Ljava/util/Collections;' and name in ('synchronizedList','synchronizedMap','synchronizedSet'):
        return obj  # Guest bytecode runs serially.
    if owner.startswith('Ljava/util/concurrent/atomic/Atomic') and owner.endswith(('Integer;','Reference;','Boolean;','Long;')):
        if name in ('<init>','set','lazySet'):
            obj.fields['value'] = args[1] if len(args)>1 else 0
            return
        value = obj.fields['value']
        if name=='get':
            return value
        if name=='getAndSet':
            obj.fields['value'] = args[1]
            return value
        if name=='compareAndSet':
            if value!=args[1]:
                return 0
            obj.fields['value'] = args[2]
            return 1
        increments = {'incrementAndGet':1,'getAndIncrement':1,'decrementAndGet':-1,'getAndDecrement':-1}
        if name in increments:
            obj.fields['value'] += increments[name]
            return value if name.startswith('get') else obj.fields['value']
    if owner in ('Ljava/util/TreeMap;','Ljava/util/concurrent/ConcurrentHashMap;','Ljava/util/LinkedHashMap;','Ljava/util/WeakHashMap;',
                 'Ljava/util/EnumMap;','Ljava/util/SortedMap;','Ljava/util/NavigableMap;','Ljava/util/AbstractMap;',
                 'Ljava/util/IdentityHashMap;'):
        # IdentityHashMap: objects hash by identity here, and Class objects are interned descriptors.
        owner = 'Ljava/util/HashMap;'
    if owner=='Ljava/util/EnumSet;' and name=='noneOf':
        return Widget(owner)
    if owner in ('Ljava/util/AbstractCollection;','Ljava/util/AbstractSet;') and isinstance(obj,Widget):
        # The abstract bases dispatch to the concrete collection's own methods.
        owner = 'Ljava/util/HashSet;' if obj.kind in SET_TYPES or owner.endswith('Set;') else 'Ljava/util/List;'
    if owner=='Ljava/util/Set;' or owner in SET_TYPES:
        if name=='<init>' and len(args)==2 and isinstance(args[1],(Widget,list)):
            source = args[1]
            if isinstance(source,Widget) and source.kind.startswith('Ljava/util/') is False and source.kind not in (
                    'MapView','ListView','Stream','TextView') and not source.children and not source.fields:
                raise ValueError('Unsupported set constructor')
            obj.fields.update(dict.fromkeys(items(source),True))
            return
        owner = 'Ljava/util/HashSet;'
    if owner in ('Ljava/util/AbstractList;','Ljava/util/LinkedList;','Ljava/util/Collection;','Ljava/lang/Iterable;','Ljava/util/concurrent/CopyOnWriteArrayList;'):
        owner = 'Ljava/util/List;'
    if name=='iterator' and isinstance(obj,list):
        return obj[::-1]
    if owner in ('Ljava/util/HashSet;','Ljava/util/List;','Ljava/util/ArrayList;') and name in (
            'contains','iterator','size','isEmpty','toArray','indexOf','addAll'):
        if name=='addAll' and len(args)==2:
            additions = items(args[1])
            if len(additions)+len(obj.children)+len(obj.fields)>4096:
                raise ValueError('Java collection exceeds size limit')
            changed = 0
            for item in additions:
                changed |= invoke(owner,'add',[obj,item])
            return changed
        values = items(obj)
        if name=='indexOf':
            return values.index(args[1]) if args[1] in values else -1
        if name=='toArray':
            return values
        if name=='contains':
            return int(args[1] in values)
        if name=='iterator':
            return values[::-1]
        return len(values) if name=='size' else int(not values)
    if owner=='Ljava/util/Arrays;' and name=='sort' and len(args) in (1,2):
        if len(obj)>1:
            if len(args)==2 and args[1]:
                raise ValueError('Unsupported Java comparator')
            obj.sort()
        return
    if owner=='Ljava/util/Arrays;' and name=='equals':
        return int(obj==args[1])
    if owner=='Ljava/util/Arrays;' and name=='copyOf' and 0<=args[1]<=4096:
        return obj[:args[1]] + [0]*max(0,args[1]-len(obj))
    if owner=='Ljava/util/Collections;' and name=='singletonList':
        return [obj]
    if owner=='Ljava/lang/Math;' and name=='random':
        return java_random.SHARED.next_double()
    if owner=='Ljava/util/Random;':
        if name=='<init>':
            obj.fields['rng'] = JavaRandom(args[1] if len(args)>1 else None)
            return
        try:
            value = java_random.invoke(obj.fields['rng'],name,args[1:])
        except ValueError as exc:
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/IllegalArgumentException;',str(exc)) from None
        if value is not NotImplemented:
            return value
    if owner=='Ljava/util/Locale;':
        value = locale(owner,name,args)
        if value is not NotImplemented:
            return value
    if owner=='Ljava/lang/Enum;':
        if name=='<init>':
            obj.text = args[1]
            obj.fields['ordinal'] = args[2]
            return
        if name=='name':
            return obj.text
        if name=='compareTo' and obj.kind==args[1].kind:
            return obj.fields['ordinal']-args[1].fields['ordinal']
        if name=='ordinal':
            return obj.fields['ordinal']
    if owner=='Ljava/lang/Object;' and name=='equals':
        return int(obj==args[1])
    if owner=='Ljava/lang/Class;' and name=='getSimpleName' and isinstance(obj,str):
        return obj.rstrip(';').split('/')[-1].split('$')[-1]
    if owner=='Ljava/util/Arrays;' and name=='asList' and isinstance(obj,list):
        return Widget('Ljava/util/List;',children=[array_item(value) for value in obj])
    if owner in ('Ljava/util/HashMap;','Ljava/util/Map;'):
        if name=='<init>':
            if len(args)==2 and isinstance(args[1],Widget):
                obj.fields.update(args[1].fields)
            return
        if name=='entrySet':
            return Widget('ListView',children=[Widget('Ljava/util/Map$Entry;',fields={'key':k,'value':v,'map':obj})
                                               for k,v in obj.fields.items()])
        if name=='put':
            previous=obj.fields.get(args[1],0)
            obj.fields[args[1]]=args[2]
            return previous
        if name=='get':
            return obj.fields.get(args[1],0)
        if name=='size':
            return len(obj.fields)
        if name in ('keySet','values'):
            keys = sorted(obj.fields) if obj.kind=='Ljava/util/TreeMap;' else list(obj.fields)
            if name=='keySet':
                return Widget('Ljava/util/LinkedHashSet;',fields=dict.fromkeys(keys,True))
            return Widget('Ljava/util/List;',children=[array_item(obj.fields[k]) for k in keys])
        if name=='containsKey':
            return int(args[1] in obj.fields)
        if name in NAVIGATION and isinstance(obj,Widget) and obj.kind in SORTED_MAPS:
            return navigate(obj,name,args)
        if name=='remove':
            return obj.fields.pop(args[1],0)
        if name=='clear':
            obj.fields.clear()
            return
    if name=='getClass':
        return getattr(obj,'kind','Ljava/lang/String;')
    if name=='valueOf' and owner=='Ljava/lang/Integer;' and isinstance(obj,str):
        from .java_more import parse_integer
        return box(parse_integer(obj,args[1] if len(args)>1 else 10))
    if name=='valueOf' and owner in ('Ljava/lang/Integer;','Ljava/lang/Boolean;','Ljava/lang/Float;'):
        return box(obj)
    if name in ('floatValue','booleanValue','intValue') and not isinstance(obj,Widget) and owner!='Ljava/util/logging/Level;':
        return unbox(obj)  # Boxed primitives are their raw values in the guest.
    if owner=='Ljava/lang/String;':
        if name=='contains':
            return int(args[1] in obj)
        if name=='indexOf':
            target = chr(args[1]) if isinstance(args[1],int) else args[1]
            return obj.find(target,args[2] if len(args)>2 else 0)
        if name=='subSequence':
            return obj[args[1]:args[2]]
        if name=='concat':
            return obj+args[1]
        if name=='valueOf':
            return obj.text if isinstance(obj,Widget) else str(obj)
        if name=='getBytes':
            return obj.encode()
        if name=='toLowerCase':
            return obj.lower()
        if name=='toUpperCase':
            return obj.upper()
        if name=='replace' and isinstance(args[1],int):
            return obj.replace(chr(args[1]),chr(args[2]))
        if name=='replace':
            return obj.replace(args[1],args[2])
        if name=='hashCode':
            return string_hash(obj)
        if name in ('format','formatted'):
            from .java_more import java_format
            fmt,values = args[-2:]  # formatted(Object...) is format(this, Object...).
            return java_format(fmt,values)
        if name=='trim':
            return obj.strip()
        if name=='charAt':
            if not 0<=args[1]<len(obj):
                raise ValueError('String index outside input')
            return ord(obj[args[1]])
        if name=='substring':
            return obj[args[1]:args[2] if len(args)>2 else None]
        if name=='equals':
            return int(obj==args[1])
    if owner=='Ljava/lang/Math;':
        if name in ('min','max'):
            op = min if name=='min' else max
            return op(wide(obj),wide(args[2])) if len(args)==4 else op(obj,args[1])
        if name=='round':
            from .dalvik import as_float
            return math.floor((wide(obj) if len(args)==2 else as_float(obj))+.5)
        if name=='rint':
            return float(round(wide(obj)))
        if name in ('toDegrees','toRadians'):
            return (math.degrees if name=='toDegrees' else math.radians)(wide(obj))
        if name=='atan2':
            return math.atan2(wide(obj),wide(args[2]))
        if name=='floorDiv':
            return obj//args[2 if len(args)>2 else 1]
        if name=='sqrt' and wide(obj)<0:
            return math.nan
        if name=='abs':
            return abs(obj)
        if name=='pow':
            return java_pow(wide(obj),wide(args[2]))
        if name in ('cos','sin','acos','asin','atan','exp','expm1','log','log10','sqrt','tan','floor','ceil'):
            return java_math(name,wide(obj))
    if owner=='Ljava/lang/Long;':
        if name=='<init>':
            obj.fields['value'] = int(args[1])
            obj.text = str(obj.fields['value'])
            return
        if isinstance(obj,Widget):
            obj = obj.fields['value']
    if owner in ('Ljava/lang/Double;','Ljava/lang/Long;'):
        if name=='isNaN':
            return int(math.isnan(wide(obj)))
        if name=='toString':
            if owner=='Ljava/lang/Double;':
                value = wide(obj)
                if math.isnan(value):
                    return 'NaN'
                if math.isinf(value):
                    return 'Infinity' if value>0 else '-Infinity'
                return str(value)
            return str(obj)
        if name=='valueOf':
            return float(obj) if owner=='Ljava/lang/Double;' else box(int(obj))
        if name=='doubleValue':
            return float(obj)
        if name=='longValue':
            return int(obj)
    if owner=='Ljava/io/File;':
        if name in ('listFiles','list'):
            return []  # Session storage contains no host files.
        if name=='isFile':
            return 0
    if owner in ('Ljava/io/File;','Ljava/io/FileOutputStream;'):
        if name=='<init>' and owner=='Ljava/io/File;':
            parts = [part.text if isinstance(part,Widget) else part for part in args[1:]]
            if parts and all(isinstance(part,str) for part in parts):
                obj.text = '/'.join(part.rstrip('/') if i<len(parts)-1 else part for i,part in enumerate(parts))
            return
        if name in ('<init>','write','close'):
            return
        if name=='mkdirs':
            return 1
        if name=='getPath':
            return obj.text or 'guest-cache'
    if owner=='Ljava/nio/ByteBuffer;':
        if name=='allocate':
            return Widget('ByteBuffer')
        if name in ('order','put','putInt','putShort'):
            return obj
        if name=='array':
            return b''
    if owner=='Ljava/util/ListIterator;' and isinstance(obj,list):
        owner = 'Ljava/util/Iterator;'
    if owner=='Ljava/util/Iterator;':
        if name=='hasNext':
            return int(bool(obj))
        if name=='next':
            return obj.pop()
    if isinstance(obj,list) and name=='get' and owner in ('Ljava/util/ArrayList;','Ljava/util/List;'):
        return obj[args[1]]  # A fixed-size list view of a guest array.
    if owner in ('Ljava/util/ArrayList;','Ljava/util/List;'):
        if name=='iterator':
            return [array_value(item) for item in reversed(obj.children)]
        if name=='<init>' and len(args)==2 and isinstance(args[1],Widget):
            # ArrayList(Collection): a set keeps its elements in fields, a list in children.
            obj.children = [array_item(item) for item in items(args[1])] if args[1].kind in SET_TYPES else args[1].children[:]
            return
        if name=='size':
            return len(obj.children)
        if name=='add' and len(args)==3:
            obj.children.insert(args[1],array_item(args[2]))
            return
        if name=='get':
            return array_value(obj.children[args[1]])
        if name=='set':
            child = obj.children[args[1]]
            old,obj.children[args[1]] = array_value(child),array_item(args[2])
            return old
        if name=='remove':
            if isinstance(args[1],int):
                if not 0<=args[1]<len(obj.children):
                    from .dalvik import GuestException
                    raise GuestException('Ljava/lang/IndexOutOfBoundsException;',
                                         f'Index: {args[1]}, Size: {len(obj.children)}')
                return array_value(obj.children.pop(args[1]))
            for i,child in enumerate(obj.children):
                if array_value(child)==args[1]:
                    del obj.children[i]
                    return 1
            return 0
    if owner=='Ljava/util/Enumeration;':
        if name=='hasMoreElements':
            return int(bool(obj))
        if name=='nextElement':
            return obj.pop()
    if owner in ('Ljava/util/ArrayList;','Ljava/util/List;','Ljava/util/HashSet;','Ljava/util/Hashtable;'):
        if name=='<init>':
            return
        if name=='keys':
            return list(reversed(obj.fields))
        if name=='clear':
            obj.fields.clear()
            obj.children.clear()
            return
        if name=='add':
            if obj.kind in SET_TYPES:
                new = args[1] not in obj.fields
                obj.fields[args[1]] = True
                return int(new)
            obj.children.append(array_item(args[1]))
            return 1
        if name=='remove':
            return int(obj.fields.pop(args[1],False))
        if name=='get':
            return obj.fields.get(args[1],0)
        if name=='put':
            prev = obj.fields.get(args[1],0)
            obj.fields[args[1]] = args[2]
            return prev
    from . import java_more
    return java_more.invoke(owner,name,args)


def color(value):
    palette = dict(black=0, white=0xffffff, red=0xff0000, green=0x00ff00, blue=0x0000ff,
                   yellow=0xffff00, cyan=0x00ffff, magenta=0xff00ff, gray=0x888888)
    if re.fullmatch(r'#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?',value):
        return int(value[1:],16)
    if value.lower() in palette:
        return palette[value.lower()]
    raise ValueError('Unknown Android color')


SORTED_MAPS = ('Ljava/util/TreeMap;','Ljava/util/concurrent/ConcurrentSkipListMap;')
NAVIGATION = {'firstKey','lastKey','firstEntry','lastEntry','floorKey','ceilingKey','lowerKey','higherKey',
              'floorEntry','ceilingEntry','lowerEntry','higherEntry','pollFirstEntry','pollLastEntry',
              'headMap','tailMap','subMap','descendingKeySet','navigableKeySet','descendingMap'}


def navigate(obj, name, args):
    """NavigableMap on a TreeMap in natural key order (Integer, Long, String...)."""
    from .dalvik import GuestException
    try:
        keys = sorted(obj.fields)
    except TypeError:
        raise ValueError('Unsupported TreeMap keys without a natural order') from None
    def entry(key):
        return 0 if key is None else Widget('Ljava/util/Map$Entry;',fields={'key':key,'value':obj.fields[key]})
    def submap(chosen,descending=False):
        return Widget(obj.kind,fields={k:obj.fields[k] for k in (reversed(chosen) if descending else chosen)})
    if name in ('firstKey','lastKey'):
        if not keys:
            raise GuestException('Ljava/util/NoSuchElementException;','')
        return keys[0] if name=='firstKey' else keys[-1]
    if name in ('firstEntry','lastEntry','pollFirstEntry','pollLastEntry'):
        if not keys:
            return 0
        key = keys[0] if 'First' in name else keys[-1]
        found = entry(key)
        if name.startswith('poll'):
            del obj.fields[key]
        return found
    if name[:-3] in ('floor','ceiling','lower','higher') or name[:-5] in ('floor','ceiling','lower','higher'):
        kind = name[:-3] if name.endswith('Key') else name[:-5]
        wanted = args[1]
        tests = {'floor':lambda k: k<=wanted,'lower':lambda k: k<wanted,'ceiling':lambda k: k>=wanted,'higher':lambda k: k>wanted}
        pick = [k for k in keys if tests[kind](k)]
        key = (pick[-1] if kind in ('floor','lower') else pick[0]) if pick else None
        return (0 if key is None else key) if name.endswith('Key') else entry(key)
    if name in ('headMap','tailMap','subMap'):
        if name=='subMap':
            low,low_in,high,high_in = (args[1],1,args[2],0) if len(args)==3 else args[1:5]
        elif name=='headMap':
            low,low_in,high,high_in = None,1,args[1],args[2] if len(args)>2 else 0
        else:
            low,low_in,high,high_in = args[1],args[2] if len(args)>2 else 1,None,1
        chosen = [k for k in keys if (low is None or k>low or low_in and k==low) and (high is None or k<high or high_in and k==high)]
        return submap(chosen)
    if name=='descendingMap':
        return submap(keys,True)
    if name in ('descendingKeySet','navigableKeySet'):
        order = keys[::-1] if name=='descendingKeySet' else keys
        return Widget('Ljava/util/LinkedHashSet;',fields=dict.fromkeys(order,True))
    return NotImplemented
