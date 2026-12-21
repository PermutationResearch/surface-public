"""One DEX file's index tables, class data and encoded constants."""
from struct import unpack_from


def decode_mutf8(raw):
    # DEX modified UTF-8 encodes NUL and supplementary UTF-16 pairs.
    text = raw.replace(b'\xc0\x80',b'\0').decode('utf8','surrogatepass')
    if b'\xed' in raw:
        text = text.encode('utf-16-le','surrogatepass').decode('utf-16-le','surrogatepass')
    return text


class DexFile:
    def __init__(self,data):
        self.data = data
        if len(data)<112 or data[:4] != b'dex\n' or data[7] or self.word(40) != 0x12345678:
            raise ValueError('Expected a little-endian DEX file')
        self.strings = self.word(60)
        self.types = self.word(68)
        self.methods = self.word(92)
        self.descriptors = {}
        self.method_refs = {}
        self.field_refs = {}
        self.instance_fields = set()

    def word(self, pos):
        return unpack_from('<I', self.data, pos)[0]

    def integer(self, pos):
        result = 0
        for shift in range(0, 35, 7):
            byte = self.data[pos]
            pos += 1
            result |= (byte & 127) << shift
            if byte < 128:
                return result, pos
        raise ValueError('Invalid DEX length')

    def string(self, index):
        _, start = self.integer(self.word(self.strings + 4*index))
        end = self.data.find(0,start,start+65536)
        if end<0:
            raise ValueError('Unterminated DEX string or over 65535 bytes')
        raw = self.data[start:end]
        return decode_mutf8(raw)

    def typename(self, index):
        if index not in self.descriptors:
            self.descriptors[index] = self.string(self.word(self.types + 4*index))
        return self.descriptors[index]

    def method(self,index):
        """Canonical identities link calls across different local index tables."""
        if index not in self.method_refs:
            owner,proto,name = unpack_from('<HHI',self.data,self.methods+8*index)
            offset = self.word(76)+12*proto
            result = self.typename(self.word(offset+4))
            pos = self.word(offset+8)
            count = self.word(pos) if pos else 0
            if count>255:
                raise ValueError('Invalid DEX prototype')
            params = tuple(self.typename(i) for i in unpack_from(f'<{count}H',self.data,pos+4))
            self.method_refs[index] = self.typename(owner),self.string(name),result,params
        return self.method_refs[index]

    def field(self,index):
        if index not in self.field_refs:
            owner,kind,name = unpack_from('<HHI',self.data,self.word(84)+8*index)
            self.field_refs[index] = self.typename(owner),self.string(name),self.typename(kind)
        return self.field_refs[index]

    def methods_for(self, offset):
        pos = self.word(offset+24)
        if not pos:
            return
        counts = []
        for _ in range(4):
            n, pos = self.integer(pos)
            if n > 4096:
                raise ValueError('Class exceeds method limit')
            counts.append(n)
        for section,count in enumerate(counts[:2]):
            index = 0
            for _ in range(count):
                delta, pos = self.integer(pos)
                _, pos = self.integer(pos)
                index += delta
                if section==1:
                    self.instance_fields.add(self.field(index))
        for count in counts[2:]:
            index = 0
            for _ in range(count):
                delta, pos = self.integer(pos)
                index += delta
                flags, pos = self.integer(pos)
                code, pos = self.integer(pos)
                if code or flags&0x100:
                    yield self.method(index),code

    def inner_class_flags(self, offset):
        """accessFlags of the class's dalvik.annotation.InnerClass annotation, or None for a top-level class."""
        directory = self.word(offset+20)
        if not directory or not self.word(directory):
            return None
        entries = self.word(directory)
        for i in range(min(self.word(entries),64)):
            item = self.word(entries+4+4*i)
            kind,pos = self.integer(item+1)  # After the visibility byte.
            if self.typename(kind)!='Ldalvik/annotation/InnerClass;':
                continue
            count,pos = self.integer(pos)
            for _ in range(min(count,8)):
                name,pos = self.integer(pos)
                tag = self.data[pos]
                value_type,size = tag&31,(tag>>5)+1
                pos += 1
                if self.string(name)=='accessFlags' and value_type==4:
                    return int.from_bytes(self.data[pos:pos+size],'little',signed=True)
                if value_type in (28,29):
                    return None  # Arrays and nested annotations: not part of InnerClass.
                if value_type not in (30,31):
                    pos += size
            return None
        return None

    def constants(self,offset,program):
        # Encoded initial values correspond to static fields in class data order.
        values = self.word(offset+28)
        if not values:
            return
        pos = self.word(offset+24)
        for _ in range(4):
            _,pos = self.integer(pos)
        count,values = self.integer(values)
        index = 0
        for _ in range(count):
            program.step()
            delta,pos = self.integer(pos)
            index += delta
            _,pos = self.integer(pos)
            tag = self.data[values]
            kind,n = tag&31,1+(tag>>5)
            values += 1
            if kind in (30,31):
                program.statics[self.field(index)] = tag>>5
                continue
            if kind in (28,29):
                break
            raw = int.from_bytes(self.data[values:values+n],'little',signed=kind==4)
            if kind in (4,23):
                program.statics[self.field(index)] = self.string(raw) if kind==23 else raw
            values += n
