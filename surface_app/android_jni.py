"""Interpreted APK-local ARM64 functions. No host loader or host symbols."""
import re
from struct import unpack_from

from .arm64 import execute
from .arm_memory import read, write
from .dalvik_file import decode_mutf8
from .native import signed

STRING = 'Ljava/lang/String;'
ENV = 1<<42
TABLE = ENV+4096
CALLS = ('NewStringUTF','GetStringUTFLength','GetStringUTFChars','ReleaseStringUTFChars')


def mangle(value):
    escapes = {'/':'_', '_':'_1', ';':'_2', '[':'_3'}
    return ''.join(c if c.isascii() and c.isalnum() else escapes.get(c,f'_0{ord(c):04x}')
                   for c in value)


class Library:
    def __init__(self,program,data):
        self.step = program.step
        self.data = data
        self.segments = []
        self.symbols = {}
        self.calls = {}
        self.memory = {}
        if data[:7]!=b'\x7fELF\x02\x01\x01' or unpack_from('<HH',data,16)!=(3,183):
            raise ValueError('JNI requires an Android AArch64 shared object')
        ph,sh = unpack_from('<QQ',data,32)
        psize,pcount,ssize,scount = unpack_from('<4H',data,54)
        if psize!=56 or pcount>128 or ssize!=64 or not 0<scount<=4096:
            raise ValueError('Unsupported JNI ELF layout')
        for i in range(pcount):
            kind,flags,start,base,_,length,memsize,_ = unpack_from('<II6Q',data,ph+i*psize)
            if kind==1:
                if length>memsize or start+length>len(data):
                    raise ValueError('Invalid JNI ELF segment')
                self.segments.append((base,start,length,flags))
        sections = [unpack_from('<II4QIIQQ',data,sh+i*ssize) for i in range(scount)]
        for _,kind,_,_,off,size,link,_,_,stride in sections:
            if kind!=11:  # SHT_DYNSYM
                continue
            if stride!=24 or size%24 or off+size>len(data):
                raise ValueError('Invalid JNI symbol table')
            strings,length = sections[link][4:6]
            if strings+length>len(data):
                raise ValueError('Invalid JNI string table')
            for pos in range(off,off+size,stride):
                self.step()
                name,info,_,section,addr,_ = unpack_from('<IBBHQQ',data,pos)
                if not section or info&15!=2 or info>>4 not in (1,2):
                    continue
                start = strings+name
                end = data.index(0,start,min(start+4096,strings+length))
                symbol = data[start:end]
                if symbol==b'JNI_OnLoad':
                    raise ValueError('JNI_OnLoad and dynamic registration are unsupported')
                if symbol.startswith(b'Java_'):
                    self.symbols[symbol.decode('ascii')] = addr

    def offset(self,addr):
        for base,start,length,_ in self.segments:
            if base<=addr<base+length:
                return start+addr-base
        raise ValueError('JNI access outside mapped ELF data')

    def uint(self,offset):
        if offset%4 or not any(flags&1 and start<=offset<=start+length-4
                               for _,start,length,flags in self.segments):
            raise ValueError('JNI instruction outside executable ELF segment')
        return unpack_from('<I',self.data,offset)[0]

    def reference(self,text):
        if len(self.strings)>=256 or len(text)>4096:
            raise ValueError('JNI string limit exceeded')
        handle = ENV+65536*(len(self.strings)+1)
        self.strings[handle] = text
        return handle

    def dispatch(self,name,r,params,depth,vectors):
        # All handles, buffers and function pointers live in guest space.
        if r[0]!=ENV:
            raise ValueError('Invalid JNI environment')
        if name=='NewStringUTF':
            raw = bytearray()
            for i in range(16384):
                self.step()
                byte = read(self,r[1]+i,1)
                if byte==0:
                    return self.reference(decode_mutf8(bytes(raw)))
                raw.append(byte)
            raise ValueError('Unterminated JNI string')
        handle = r[1]
        if handle not in self.strings:
            raise ValueError('Invalid JNI string handle')
        if name=='ReleaseStringUTFChars':
            return 0
        text = self.strings[handle]
        utf16 = text.encode('utf-16-le')
        units = unpack_from(f'<{len(utf16)//2}H',utf16)
        raw = ''.join(map(chr,units)).encode('utf8','surrogatepass').replace(b'\0',b'\xc0\x80')
        if name=='GetStringUTFLength':
            return len(raw)
        if name=='GetStringUTFChars':
            if r[2]:
                write(self,r[2],1,1)
            for i,b in enumerate(raw+b'\0'):
                self.step()
                write(self,handle+8+i,b,1)
            return handle+8
        raise ValueError('Unsupported JNI callback')

    def call(self,address,args,depth,result):
        self.memory = {ENV:TABLE}
        self.strings = {}
        for i,name in enumerate(CALLS,167):
            token = TABLE+8192+8*i
            self.memory[TABLE+8*i] = token
            self.calls[token] = name
        values = [self.reference(v) if isinstance(v,str) else v for v in args]
        value = execute(self,address,[ENV,1<<43,*values],depth)
        if result==STRING and value:
            if value not in self.strings:
                raise ValueError('Invalid JNI result handle')
            return self.strings[value]
        return value


def load(program,name):
    if not isinstance(name,str) or not re.fullmatch(r'[A-Za-z0-9_+.-]{1,128}',name):
        raise ValueError('Invalid JNI library name')
    if name in program.libraries:
        return
    if not program.read or len(program.libraries)>=8:
        raise ValueError('JNI requires APK-local arm64-v8a libraries (maximum 8)')
    try:
        data = program.read('lib/arm64-v8a/lib'+name+'.so')
    except KeyError:
        raise ValueError('Missing APK arm64-v8a library '+name) from None
    program.libraries[name] = Library(program,data)


def invoke(program,key,args,depth):
    owner,name,result,params = key
    widths = {'Z':8,'B':8,'C':16,'S':16,'I':32,'J':64}
    if len(params)>6 or any(t not in (*widths,STRING) for t in params) or result not in (*widths,STRING,'V'):
        raise ValueError('JNI supports up to six integer or String arguments and integer, String or void results')
    # DEX uses two words for longs. Instance calls have a leading receiver.
    count = sum(2 if t=='J' else 1 for t in params)
    if len(args) not in (count,count+1):
        raise ValueError('Invalid JNI argument count')
    pos = len(args)-count
    values = []
    for t in params:
        value = args[pos]
        if t==STRING and (isinstance(value,str) or value==0):
            values.append(value)
        elif isinstance(value,int) and t!=STRING:
            values.append(value&((1<<64)-1))
        else:
            raise ValueError('Invalid JNI argument')
        pos += 2 if t=='J' else 1
    short = 'Java_'+mangle(owner[1:-1])+'_'+mangle(name)
    for symbol in (short,short+'__'+mangle(''.join(params))):
        for library in program.libraries.values():
            if symbol in library.symbols:
                value = library.call(library.symbols[symbol],values,depth,result)
                if result==STRING:
                    return value
                if result=='V':
                    return None
                if result in ('Z','C'):
                    return value&((1<<widths[result])-1)
                return signed(value,widths[result])
    raise ValueError('Unsupported JNI native method '+owner+'.'+name)

