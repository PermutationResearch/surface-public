"""Bounded ARM64 interpreter with independent register frames and guest memory."""
from .arm_memory import STACK, floating, low, transfer, read, write, real
from .native import divide, signed

MASK = (1 << 32)-1


def arithmetic(a,b,width,subtract):
    """Return a truncated result and ARM NZCV flags for ADD/SUB."""
    if not isinstance(a,int) or not isinstance(b,int):
        if subtract:
            # Objective-C objects may be compared to each other or nil.
            return (0 if a==b else 1), (False,a==b,True,False)
        raise ValueError('Expected integer arguments')
    modulus = 1<<width
    a,b = a%modulus,b%modulus
    total = a-b if subtract else a+b
    result = total%modulus
    overflow = ((a^b) if subtract else ~(a^b)) & (a^result)
    carry = a>=b if subtract else total>=modulus
    return result, (result>=modulus//2,result==0,carry,bool(overflow&(modulus//2)))


def shifted(value, mode, shift, width):
    value &= (1<<width)-1
    if mode==0:
        return value<<shift
    if mode==1:
        return value>>shift
    if mode==2:
        return signed(value,width)>>shift
    return (value>>shift) | (value<<(width-shift))


def bitfield(op, source, previous, width):
    rotate, end = (op>>16)&63,(op>>10)&63
    if end>=width or rotate>=width:
        raise ValueError('Invalid bitfield')
    if end>=rotate:
        start, count, value = 0, end-rotate+1, source>>rotate
    else:
        start, count, value = width-rotate, end+1, source
    field = (1<<count)-1
    value &= field
    kind = op>>29&3
    if kind==0:
        value = signed(value,count)
    preserve = previous & ~(field<<start) if kind==1 else 0
    return (preserve | (value<<start)) & ((1<<width)-1)


def condition(flags, code):
    n,z,c,v = flags
    result = (z,c,n,v,c and not z,n==v,n==v and not z,True)[code>>1]
    return not result if code&1 and code!=15 else result


def execute(image, pc, args, depth, vectors=None, *, context=None, output=None):
    if depth>32 or len(args)>8:
        raise ValueError('Unsupported native call depth or arity')
    x = args+[0]*(32-len(args))
    if context is not None:
        x[20] = context  # swiftself
    if output is not None:
        x[8] = output    # indirect result
    returns = []
    flags = (False,)*4
    sp = STACK+0x100000-depth*0x4000
    v = [(0,0)]*32
    if vectors is not None:
        v[:8] = vectors[:8]
    while True:
        image.step()
        op = image.uint(image.offset(pc))
        d,n,m = op&31,(op>>5)&31,(op>>16)&31
        top = op>>24
        width = 64 if op>>31 else 32
        mask = (1<<width)-1
        x[31] = 0
        next_pc = pc+4
        if op==0xd65f03c0:
            if returns:
                pc = returns.pop()
                continue
            if vectors is not None:
                vectors[:4] = v[:4]
            return x[0]
        if op&0x3a000000==0x28000000 or op&0x3a000000==0x38000000:
            sp = transfer(image,x,v,sp,op)
        elif op&0x3f000000==0x08000000:
            # Acquire/release and exclusive loads/stores are serialized by the interpreter.
            if op&(1<<23) and op&(1<<21):
                raise ValueError(f'Unsupported ARM64 compare and swap {op:#010x} at {pc:#x}')
            base = sp if n==31 else x[n]
            size = 1<<(op>>30)
            regs = [d,(op>>10)&31] if op&(1<<21) else [d]
            if op&(1<<22):
                for i,reg in enumerate(regs):
                    x[reg] = read(image,base+i*size,size)
            else:
                for i,reg in enumerate(regs):
                    write(image,base+i*size,x[reg],size)
                if m!=31:
                    x[m] = 0
        elif op&0xffa0fc17==0x1e202000 or op&0xffa00c10==0x1e200400:
            if op&1024 and not condition(flags,op>>12&15):
                flags = tuple(bool(op&bit) for bit in (8,4,2,1))
            else:
                a = real(op,v[n][0])
                b = 0. if op&8 and not op&1024 else real(op,v[m][0])
                flags = a<b,a==b,not a<b,not (a<=b or a>b)
        elif op&0xffa00c00==0x1e200c00:
            v[d] = (low(op,v[n if condition(flags,op>>12&15) else m][0]),0)
        elif top in (0x1e,0x1f,0x4e,0x4f,0x6f,0x9e,0x2f,0x0f,0x7e,0x5e):
            floating(op,x,v)
        elif op==0xd503201f:
            pass
        elif op&0xffe0ffe0 in (0xaa0003e0,0x2a0003e0):
            x[d] = x[m]&mask if isinstance(x[m],int) else x[m]
        elif op&0x9f000000 in (0x90000000,0x10000000):
            imm = signed(((op>>5)&0x7ffff)*4+((op>>29)&3),21)
            x[d] = (pc&~4095)+imm*4096 if op>>31 else pc+imm
        elif op&0x1f800000==0x12800000:
            shift = ((op>>21)&3)*16
            immediate = ((op>>5)&65535)<<shift
            if top&0x60==0:
                x[d] = ~immediate & mask
            elif top&0x60==0x60:
                x[d] = (x[d] & ~(65535<<shift) | immediate) & mask
            else:
                x[d] = immediate
        elif op&0x1f000000 in (0x11000000,0x0b000000):
            immediate = bool(op&(1<<28))
            extended = not immediate and op&(1<<21)
            lhs = sp if n==31 and (immediate or extended) else x[n]
            if immediate:
                rhs = ((op>>10)&4095) << (12 if op&(1<<22) else 0)
            elif extended:
                size = 8<<((op>>13)&3)
                rhs = signed(x[m],size) if op&(1<<15) else x[m]&((1<<size)-1)
                rhs <<= (op>>10)&7
            elif (op>>10)&63:
                rhs = shifted(x[m],op>>22&3,op>>10&63,width)
            else:
                rhs = x[m]
            result,nzcv = arithmetic(lhs,rhs,width,top&64)
            if top&32:
                flags = nzcv
            if d!=31:
                x[d] = result
            elif not top&32 and (immediate or extended):
                sp = result
        elif top&0x7e==0x36:
            if (x[d]>>((op>>19&31)+32*(op>>31)))&1==top&1:
                next_pc = pc+4*signed((op>>5)&0x3fff,14)
        elif op&0x1f800000==0x13000000:
            x[d] = bitfield(op,x[n],x[d],width)
        elif op&0x1fa00000==0x13800000:
            x[d] = (((x[n]<<width) | (x[m]&mask)) >> (op>>10&63)) & mask
        elif op&0x1f800000==0x12000000 or op&0x1f000000==0x0a000000:
            if op&(1<<28):
                # Logical immediate: repeated rotated runs of one bits.
                imms = (op>>10)&63
                length = (((op>>22&1)<<6) | (63-imms)).bit_length()-1
                if length<1 or 1<<length>width:
                    raise ValueError('Invalid logical immediate')
                size = 1<<length
                rotate = (op>>16)&(size-1)
                ones = (1<<((imms&(size-1))+1))-1
                pattern = shifted(ones,3,rotate,size) & ((1<<size)-1)
                value = sum(pattern<<i for i in range(0,width,size))
            else:
                value = shifted(x[m],op>>22&3,op>>10&63,width)
                if op&(1<<21):
                    value = ~value
            kind = op>>29&3
            lhs = x[n]
            result = ((lhs|value) if kind==1 else (lhs^value) if kind==2 else (lhs&value)) & mask
            if kind==3:
                flags = bool(result>>(width-1)),result==0,False,False
            elif d==31 and op&(1<<28):
                sp = result
            x[d] = result
        elif top==0x54:
            if condition(flags,op&15):
                next_pc = pc+4*signed((op>>5)&0x7ffff,19)
        elif top in (0x34,0x35,0xb4,0xb5):
            if bool((x[d] & mask) if isinstance(x[d],int) else True)==bool(top&1):
                next_pc = pc+4*signed((op>>5)&0x7ffff,19)
        elif op>>26 in (5,37) or op&0xfffffc1f in (0xd61f0000,0xd63f0000):
            direct = op>>26 in (5,37)
            target = pc+4*signed(op&0x3ffffff,26) if direct else x[n]
            link = op>>31 if direct else op&(1<<21)
            if link:
                x[30] = next_pc
            if target in image.calls or isinstance(target,str):
                params = [image.memory.get(sp+8*i) for i in range(32)]
                x[0] = image.dispatch(image.calls.get(target,target),x,params,depth,v)
                if not link:
                    if not returns:
                        if vectors is not None:
                            vectors[:4] = v[:4]
                        return x[0]
                    next_pc = returns.pop()
            else:
                if link:
                    if len(returns)>=32:
                        raise ValueError('Native subroutine nesting exceeded')
                    returns.append(next_pc)
                next_pc = target
        elif op>>24==0xd8:
            pass   # PRFM only advises the processor.
        elif op&0x3b000000==0x18000000:
            addr = pc+4*signed((op>>5)&0x7ffff,19)
            if op&(1<<26):
                v[d] = (read(image,addr,min(8,4<<(op>>30))),read(image,addr+8) if op>>30==2 else 0)
            else:
                value = read(image,addr,8 if op>>30==1 else 4)
                x[d] = signed(value) if op>>30==2 else value
        elif op&0x3fe00410==0x3a400000:
            if condition(flags,(op>>12)&15):
                rhs = m if op&2048 else x[m]
                _,flags = arithmetic(x[n],rhs,width,top&64)
            else:
                flags = tuple(bool(op&bit) for bit in (8,4,2,1))
        elif op&0x3fe00800==0x1a800000:
            if condition(flags,op>>12&15):
                result = x[n]
            else:
                result = ~x[m] if top&64 else x[m]
                if op&1024:
                    result += 1
            x[d] = result & mask if isinstance(result,int) else result
        elif op&0x1f000000==0x1b000000:
            operation = (op>>21)&7
            if operation in (1,5):
                product = ((x[n]&MASK)*(x[m]&MASK) if operation==5 else signed(x[n])*signed(x[m]))
            elif operation in (2,6):
                product = ((x[n]&mask)*(x[m]&mask) if operation==6 else signed(x[n],64)*signed(x[m],64))>>64
            elif operation==0:
                product = x[n]*x[m]
            else:
                raise ValueError('Unsupported ARM64 multiply')
            x[d] = (x[(op>>10)&31]+(-product if op&32768 else product))&mask
        elif op&0x7fe0f800==0x1ac00800:
            lhs, rhs = x[n]&mask,x[m]&mask
            if op&1024:
                lhs,rhs = signed(lhs,width),signed(rhs,width)
            x[d] = divide(lhs,rhs)&mask if rhs else 0
        elif op&0x7fe0f000==0x1ac02000:
            x[d] = shifted(x[n],op>>10&3,x[m]&(width-1),width)&mask
        else:
            raise ValueError(f'Unsupported ARM64 opcode {op:#010x} at {pc:#x}')
        pc = next_pc
