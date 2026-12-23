"""Register, vector and stack operations used by the ARM64 interpreter."""
from fractions import Fraction
import math
from math import ceil, floor, copysign, inf, isfinite, isnan, nan, nextafter
from struct import pack, unpack, unpack_from

from .native import signed

# Separate guest address ranges for method stacks and ObjC storage.
STACK = 1 << 44
HEAP = 1 << 45


def double(bits):
    return unpack('<d', pack('<Q',bits))[0]


def bits(number):
    return unpack('<Q',pack('<d',number))[0]


def read(image, addr, width=8):
    """A numeric store can be read back as narrower little-endian lanes."""
    if addr in image.memory:
        value = image.memory[addr]
        if not isinstance(value,int):
            return value
        if width<8:
            return value & ((1<<(width*8))-1)
        return value
    if (addr&7)+width>8:
        return sum(read(image,addr+i,1)<<(8*i) for i in range(width))
    if width < 8:
        aligned = addr & ~7
        value = image.memory.get(aligned)
        if isinstance(value,int):
            return (value >> (8*(addr-aligned))) & ((1<<(width*8))-1)
    if addr>=STACK or any(start<=addr<end for start,end in getattr(image,'bss',())):
        return 0
    return unpack_from({1:'<B',2:'<H',4:'<I',8:'<Q'}[width],image.data,image.offset(addr))[0]


def write(image,addr,value,width=8):
    # Packed C structs can straddle two slots and later be copied with LDP Q.
    if (addr&7)+width>8 and isinstance(value,int):
        for i in range(width):
            write(image,addr+i,value>>(8*i),1)
        return
    if width<8 and isinstance(value,int):
        mask = (1<<(width*8))-1
        value &= mask
        aligned = addr & ~7
        shift = 8*(addr-aligned)
        previous = image.memory.get(aligned,0)
        # Reusing a stack slot for bytes invalidates any opaque object in it.
        # A second key for a subword would mask subsequent writes to the slot.
        if not isinstance(previous,int):
            previous = 0
        image.memory[aligned] = (previous & ~(mask<<shift)) | (value<<shift)
        return
    image.memory[addr] = value


GLOBALS = {'_CGRectZero':0,'___stack_chk_guard': 0x9f761b236e200000,
           '_UITableViewAutomaticDimension':bits(-1.0),
           '_UIFontWeightBold':bits(0.4),'_UIFontWeightSemibold':bits(0.3),
           '_UIFontWeightMedium':bits(0.23)}


def transfer(image, x, v, sp, op):
    """LDR/STR, LDP/STP with signed, unsigned, indexed and writeback offsets."""
    d,n,m = op&31,(op>>5)&31,(op>>16)&31
    base = sp if n==31 else x[n]
    pair = op&0x3a000000==0x28000000
    vector = op&(1<<26)
    if not pair and op&0xc4c00000==0xc0800000 and (op&(1<<24) or op>>10&3==(2 if op&(1<<21) else 0)):
        return sp  # PRFM and PRFUM only advise the processor.
    if op&0x3ffffc00==0x38bfc000:
        x[d] = read(image,base,1<<(op>>30))  # LDAPR
        return sp
    writeback = post = False
    if pair:
        width = (4<<(op>>30) if vector else (8 if op>>31 else 4))
        regs = (d,(op>>10)&31)
        delta = signed((op>>15)&127,7)*width
        mode = (op>>23)&3
        writeback,post = mode in (1,3),mode==1
    else:
        regs = (d,)
        width = 16 if vector and op&(1<<23) else 1<<(op>>30)
        if op&(1<<24):
            delta = ((op>>10)&4095)*width
        elif op&(1<<21):
            if op>>10&3!=2:
                # Atomic operations and signed pointers share these encodings.
                raise ValueError(f'Unsupported ARM64 memory opcode {op:#010x}')
            index = x[m]
            if not op&(1<<13):
                index &= 0xffffffff
            if op&(1<<15):
                index = signed(index,64 if op&(1<<13) else 32)
            delta = index*(width if op&4096 else 1)
        else:
            delta = signed((op>>12)&511,9)
            mode = (op>>10)&3
            writeback,post = mode in (1,3),mode==1
    if isinstance(base,str) and base.startswith('_') and not writeback and op&(1<<22):
        if not hasattr(image,'external_data'):
            image.external_data = {}
        if base not in image.external_data:
            addr = HEAP+0x400000+512*len(image.external_data)
            image.memory[addr] = GLOBALS.get(base,base)
            image.external_data[base] = addr
        base = image.external_data[base]
    addr = (base if post else base+delta) & ((1<<56)-1)   # The top byte of an address is ignored.
    for reg in regs:
        if not vector and (pair and op>>30==1 or not pair and op&(1<<23)):
            if reg!=31:
                value = signed(read(image,addr,width),8*width)
                x[reg] = value&0xffffffff if not pair and op&(1<<22) else value
        elif op&(1<<22):
            value = read(image,addr,min(8,width))
            if vector:
                v[reg] = (value,read(image,addr+8) if width==16 else 0)
            elif reg!=31:
                x[reg] = value
        else:
            write(image,addr,v[reg][0] if vector else x[reg],min(8,width))
            if width==16:
                write(image,addr+8,v[reg][1])
        addr += width
    if writeback:
        if n==31:
            return base+delta
        x[n] = base+delta
    return sp


def away(value):
    whole = int(abs(value))
    return int(copysign(whole+(abs(value)-whole>=0.5),value))


def fused(n,m,a,wide):
    """n*m+a, rounded once."""
    if not (isfinite(n) and isfinite(m)):
        return n*m+a
    if not isfinite(a):
        return a
    if not wide:
        # The product of two singles is exact. When the sum is not, an odd last bit keeps the second rounding right.
        product = n*m
        total = product+a
        part = total-product
        error = (product-(total-part))+(a-part)
        return nextafter(total,copysign(inf,error)) if error and not bits(total)&1 else total
    try:
        return math.fma(n,m,a)
    except (AttributeError,OverflowError):   # Python before 3.13 has no fma.
        exact = Fraction(n)*Fraction(m)+Fraction(a)
    try:
        # A result of zero takes its sign from the operands, a tiny one from the exact value.
        return copysign(float(exact),exact) if exact else n*m+a
    except OverflowError:
        return inf if exact>0 else -inf


def extreme(values,raw,wide,largest):
    """FMAXNM and FMINNM: a quiet NaN loses to a number, and -0 is less than 0."""
    quiet = 1<<(51 if wide else 22)
    numbers = [value for value in values if not isnan(value)]
    if len(numbers)<2:
        signalling = any(isnan(value) and not bit&quiet for value,bit in zip(values,raw))
        return nan if signalling or not numbers else numbers[0]
    return (max if largest else min)(numbers,key=lambda value: (value,copysign(1,value)))


def float_immediate(imm):
    exponent = (imm>>4 & 7) - (7 if imm&64 else -1)
    return (-1 if imm&128 else 1)*(1+(imm&15)/16)*2**exponent


def floating(op, x, v):
    d,n,m,a = op&31,(op>>5)&31,(op>>16)&31,(op>>10)&31
    unary = op&0xffbffc00
    binary = op&0xffa0fc00
    convert = unary&0x7fffffff
    width = 64 if op>>31 else 32
    if op&0xffa01fe0==0x1e201000:
        value = scalar(op,float_immediate(op>>13 & 255))
    elif convert==0x1e270000:
        value = x[n]&((1<<width)-1)
    elif convert==0x1e260000:
        x[d] = v[n][0]&((1<<width)-1)
        return
    elif convert in (0x1e220000,0x1e230000):
        number = x[n]&((1<<width)-1)
        value = scalar(op,number if op&(1<<16) else signed(number,width))
    elif op&0xdfbffc00==0x5e21d800:
        # SIMD scalar SCVTF/UCVTF read integer bits from the FP register file.
        size = 64 if op&(1<<22) else 32
        number = v[n][0] & ((1<<size)-1)
        value = scalar(op,number if op&(1<<29) else signed(number,size))
    elif op&0x9fe0fc00==0x0f20a400:
        # SSHLL/USHLL (and their high-half forms), two 32-bit lanes to 64.
        source = v[n][op>>30&1]
        lanes = (source&0xffffffff,source>>32)
        if not op&(1<<29):
            lanes = tuple(signed(lane) for lane in lanes)
        v[d] = tuple((lane<<m)&0xffffffffffffffff for lane in lanes)
        return
    elif convert&0xfffeffff in (0x1e240000,0x1e280000,0x1e300000,0x1e380000):
        number = real(op,v[n][0])
        unsigned = bool(op&(1<<16))
        limit = 1<<(width if unsigned else width-1)
        method = {4:away,8:ceil,16:floor,24:int}[op>>16&30]
        result = method(number) if isfinite(number) else (0 if isnan(number) else copysign(limit,number))
        x[d] = int(min(limit-1,max(0 if unsigned else -limit,result))) & ((1<<width)-1)
        return
    elif unary in (0x1e22c000,0x1e224000):
        value = scalar(op^0x400000,real(op,v[n][0]))
    elif unary==0x1e204000:
        value = low(op,v[n][0])
    elif unary in (0x1e20c000,0x1e214000,0x1e24c000,0x1e254000,0x1e25c000,0x1e264000,0x1e274000):
        number = real(op,v[n][0])
        if unary==0x1e20c000:
            number = abs(number)
        elif unary==0x1e214000:
            number = -number
        elif isfinite(number):
            function = {0x1e24c000:ceil,0x1e254000:floor,0x1e25c000:int,0x1e264000:away,0x1e274000:round}[unary]
            number = copysign(function(number),number)
        value = scalar(op,number)
    elif op&0xffe0fc00==0x4ea01c00 and n==m:
        v[d] = v[n]
        return
    elif op&0x9ff8fc00==0x0f00e400:
        imm = (op>>5&31) | (op>>11&224)
        value = (sum(255<<(8*i) for i in range(8) if imm&(1<<i)) if op&(1<<29)
                 else imm*0x0101010101010101)
        v[d] = (value,value if op&(1<<30) else 0)
        return
    elif op&0x9ff8fc00==0x0f00f400:
        immediate = float_immediate((op>>5&31)|(op>>11&224))
        value = bits(immediate) if op&(1<<29) else scalar(0,immediate)*0x100000001
        v[d] = (value,value if op&(1<<30) else 0)
        return
    elif op>>24==0x1f and not op&(1<<23):
        left,right,add = (real(op,v[i][0]) for i in (n,m,a))
        if op&(1<<21):
            add = -add
        if bool(op&(1<<21))!=bool(op&32768):
            left = -left
        value = scalar(op,fused(left,right,add,op&0x400000))
    else:
        left,right = real(op,v[n][0]),real(op,v[m][0])
        if binary==0x1e202800:
            result = left+right
        elif binary==0x1e203800:
            result = left-right
        elif binary==0x1e200800:
            result = left*right
        elif binary==0x1e201800:
            result = (left/right if right else nan if isnan(left) or not left
                      else copysign(inf,left)*copysign(1,right))
        elif binary in (0x1e206800,0x1e207800):
            result = extreme((left,right),(v[n][0],v[m][0]),op&0x400000,binary==0x1e206800)
        elif binary==0x7ea0d400:
            result = abs(left-right)
        else:
            raise ValueError(f'Unsupported floating opcode {op:#010x}')
        value = scalar(op,result)
    v[d] = (value,0)


def real(op,value):
    if op&0x400000:
        return double(value&0xffffffffffffffff)
    return unpack('<f',pack('<I',value&0xffffffff))[0]


def low(op,value):
    """The part of a register that a single or a double takes up."""
    return value&(0xffffffffffffffff if op&0x400000 else 0xffffffff) if isinstance(value,int) else value


def scalar(op,value):
    if op&0x400000:
        return bits(value)
    if isinstance(value,int) and value.bit_length()>53:
        # Python rounds to a double first. An odd last bit keeps the second rounding right.
        spare = value.bit_length()-53
        value = (value>>spare | bool(value&((1<<spare)-1)))<<spare
    try:
        return unpack('<I',pack('<f',value))[0]
    except OverflowError:
        return unpack('<I',pack('<f',copysign(inf,value)))[0]
