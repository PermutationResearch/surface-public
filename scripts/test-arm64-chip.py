"""Compare Surface's ARM64 interpreter with a real ARM64 chip, on a Mac that has one.

Each case is a few instructions with chosen registers and memory. The chip and the interpreter both run it, and
every register, flag and byte of memory must end up the same. Some cases are instructions the interpreter is
meant to know, others are random ones: it may refuse those, but may not run them and get them wrong.

ARM64_SEED and ARM64_CASES choose other random cases and how many of each kind.
"""
from collections import Counter
import os
from pathlib import Path
import platform
import random
import shutil
from struct import calcsize, iter_unpack, pack, unpack_from
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.arm64 import execute
from surface_app.arm_memory import STACK, read, write

SEED = int(os.getenv('ARM64_SEED','1'))
CASES = int(os.getenv('ARM64_CASES','200'))
M64 = (1<<64)-1
SLOT, SAVED, NEAR = 256, 224, 256   # As in arm64-chip.c.
SP = STACK+0x100000
OUT = SP+0x1000
NOP, RET = 0xd503201f, 0xd65f03c0
LITERALS = 48   # The word of a slot where the constants for LDR (literal) begin.
REGISTERS = (0,1,2,3,4,6,31)   # What an instruction may name. x5 is an address in memory, x7 is OUT.

INTEGERS = [0,1,2,31,32,63,64,255,0x7fff,0x8000,0xffff,0x7fffffff,0x80000000,0xffffffff,0x100000000,(1<<62)+(1<<38)+1,
            0x7fffffffffffffff,0x8000000000000000,M64-1,M64]
DOUBLES = [unpack_from('<Q',pack('<d',n))[0] for n in
           (0.,-0.,.5,-.5,1.,-1.,1.5,2.5,-2.5,.49999999999999994,1e300,-1e300,2.**31,2.**32,2.**53+2,2.**63,2.**64,
            -2.**31,-2.**63,5e-324,1e-310,float('inf'),float('-inf'),float('nan'))]
SINGLES = [unpack_from('<I',pack('<f',n))[0] for n in
           (0.,-0.,.5,-.5,1.,-1.,1.5,2.5,-2.5,.49999997,3e38,-3e38,2.**24,2.**31,2.**32,2.**63,2.**64,-2.**31,
            1+2.**-12,2.**-60,-2.**-60,1e-45,1e-40,float('inf'),float('-inf'),float('nan'))]


def around():
    """Read the flags, then save x0-x6, the stack pointer, the flags and v0-v7 in OUT."""
    def pair(op,a,b,at,size):
        return op|at//size<<15|b<<10|7<<5|a
    code = [0x9a9f07e0|(cond^1)<<12|9+i for i,cond in enumerate((4,0,2,6))]   # CSET x9-x12 from N, Z, C, V.
    code.append(0x910003ed)                                                    # MOV x13, sp
    names = (0,1,2,3,4,5,6,13,9,10,11,12)
    code += [pair(0xa9000000,names[i],names[i+1],8*i,8) for i in range(0,12,2)]
    return code+[pair(0xad000000,i,i+1,96+16*i,16) for i in range(0,8,2)]+[RET]


AFTER = around()


class Maker:
    """Makes the instructions. Fields are random, within what the comparison can follow."""
    def __init__(self,rng):
        self.rng = rng

    def pick(self,*options):
        return self.rng.choice(options)

    def reg(self):
        return self.rng.choice(REGISTERS)

    def three(self,vector=False):
        r = (lambda: self.rng.randrange(5)) if vector else self.reg
        return r()|r()<<5|r()<<16

    # Integer instructions. The random words cover all of these encodings.
    def immediate(self):
        """Data processing with an immediate: ADD, AND, MOVZ, UBFM, EXTR, ADR and so on."""
        op = self.rng.getrandbits(32)&~(7<<26)|4<<26
        op = op&~0x3ff|self.reg()|self.reg()<<5
        return [op&~(31<<16)|self.reg()<<16 if op>>23&63==39 else op]

    def register(self):
        """Data processing with registers: ADD, ORR, CSEL, MADD, UDIV, LSLV and so on."""
        op = self.rng.getrandbits(32)&~(7<<25)|5<<25
        op = op&~(0x3ff|31<<16)|self.three()
        if op>>24&31==27:
            # The high multiplies have no third operand.
            op = op&~(31<<10)|(31 if op>>21&3==2 else self.reg())<<10
        return [op]

    def usual(self):
        """The register instructions that random words seldom hit."""
        wide = self.rng.getrandbits(1)<<31
        kind = self.pick('divide','shift','select','compare','multiply')
        if kind=='divide':
            return [wide|0x1ac00800|self.rng.getrandbits(1)<<10|self.three()]
        if kind=='shift':
            return [wide|0x1ac02000|self.rng.randrange(4)<<10|self.three()]
        if kind=='select':
            return [wide|0x1a800000|self.rng.getrandbits(1)<<30|self.rng.getrandbits(1)<<10|self.rng.randrange(16)<<12|self.three()]
        if kind=='compare':
            return [wide|0x3a400000|self.rng.getrandbits(1)<<30|self.rng.getrandbits(1)<<11|self.rng.randrange(16)<<12
                    |self.reg()<<16|self.reg()<<5|self.rng.randrange(16)]
        op = self.pick(0x1b000000,0x9b000000,0x9b200000,0x9ba00000,0x9b400000,0x9bc00000)
        if op in (0x9b400000,0x9bc00000):
            return [op|31<<10|self.three()]
        return [op|self.rng.getrandbits(1)<<15|self.reg()<<10|self.three()]

    # Memory. x5 and sp are the addresses, x6 a small index.
    def base(self):
        return self.pick(5,5,31)<<5

    def load(self):
        """LDR and STR of every size, signed or not, with every way to give the address."""
        size,kind = self.pick((0,0),(0,1),(0,2),(0,3),(1,0),(1,1),(1,2),(1,3),(2,0),(2,1),(2,2),(3,0),(3,1))
        op = 0x38000000|size<<30|kind<<22
        if self.rng.randrange(3)==0:
            size,kind = self.pick((0,0),(0,1),(1,0),(1,1),(2,0),(2,1),(3,0),(3,1),(0,2),(0,3))
            op = 0x3c000000|size<<30|kind<<22
            size = 4 if kind>1 else size
            register = self.rng.randrange(5)
        else:
            register = self.pick(0,1,2,3,4,31)
        op |= register|self.base()|self.address(size)
        if op&(1<<21) and not op&(1<<24) and op>>13&7==2:
            # UXTW uses the low half of x6: AND x6, x6, #7 and MOVK x6, #1, LSL #32 make that differ from the whole.
            return [0x924008c6,0xf2c00026,op]
        return [op]

    def address(self,size):
        how = self.rng.randrange(5)
        if how==0:
            return 1<<24|self.rng.randrange(128>>size)<<10
        if how==1:
            return 1<<21|6<<16|self.pick(2,3,6,7)<<13|self.rng.getrandbits(1)<<12|2<<10
        return (self.rng.randrange(-128,128)&511)<<12|{2:0,3:1,4:3}[how]<<10

    def pair(self):
        op,scale = self.pick((0x28000000,2),(0x68000000,2),(0xa8000000,3),(0x2c000000,2),(0x6c000000,3),(0xac000000,4))
        a,b = self.rng.sample((0,1,2,3,4),2)
        way = self.rng.randrange(1,4)
        load = 1 if op==0x68000000 else self.rng.getrandbits(1)
        offset = self.rng.randrange(-(128>>scale),128>>scale)&127
        return [op|way<<23|load<<22|offset<<15|b<<10|self.base()|a]

    def literal(self):
        op = self.pick(0x18000000,0x58000000,0x98000000,0x1c000000,0x5c000000,0x9c000000,0xd8000000)
        # Two words into the slot come the instructions; see Case.
        return [op|(LITERALS-2)<<5|self.rng.randrange(5)]

    def ordered(self):
        """LDAR, STLR, and an exclusive load with the store that follows it."""
        size = self.rng.randrange(4)<<30
        a,b,c = self.rng.sample((0,1,2,3,4),3)
        address = 0x910000c6|(5<<5)^(6<<5)|self.rng.randrange(8)*16<<10   # ADD x6, x5, #n
        if self.rng.getrandbits(1):
            return [address,0x089ffc00|size|self.rng.getrandbits(1)<<22|6<<5|a]
        if self.rng.getrandbits(1):
            size = self.pick(2,3)<<30
            return [address,0x887f0000&~(3<<30)|size|b<<10|6<<5|a,0x88200000&~(3<<30)|size|c<<16|a<<10|6<<5|b]
        order = self.rng.getrandbits(1)<<15
        return [address,0x085f7c00|size|order|6<<5|a,0x08007c00|size|order|c<<16|6<<5|b]

    def any_memory(self):
        """Random words from the load and store encodings, except literals and lone exclusive stores."""
        while True:
            op = self.rng.getrandbits(32)&~(1<<25)|1<<27
            group = op>>28&3
            if group==1 and not op>>24&1 or group==0 and not op>>26&1 and not op>>22&3:
                continue
            op = op&~0x3ff|self.base()|self.rng.randrange(5)
            if group==2:
                a,b = self.rng.sample((0,1,2,3,4),2)
                op = op&~(0x3fffff)|(self.rng.randrange(-6,6)&127)<<15|b<<10|op&0x3e0|a
            elif group==3 and op>>24&1:
                op = op&~(4095<<10)|self.rng.randrange(8)<<10
            elif group==3 and not op>>21&1:
                op = op&~(511<<12)|(self.rng.randrange(-128,128)&511)<<12
            else:
                op = op&~(31<<16)|6<<16
            if group==0 and not op>>26&1 and not op>>21&1 and op>>23&1:
                op |= 31<<16|31<<10   # LDAR and STLR name no other registers.
            return [op]

    # Branches, taken forwards and then backwards.
    def branch(self):
        kind = self.rng.randrange(4)
        test = self.reg()
        def go(words):
            if kind==0:
                return 0x54000000|(words&0x7ffff)<<5|cond
            if kind==1:
                return 0x36000000|flip<<24|(bit>>5)<<31|(bit&31)<<19|(words&0x3fff)<<5|test
            if kind==2:
                return 0x34000000|flip<<24|wide<<31|(words&0x7ffff)<<5|test
            return 0x14000000|words&0x3ffffff
        cond,bit,flip,wide = self.rng.randrange(16),self.rng.randrange(64),self.rng.getrandbits(1),self.rng.getrandbits(1)
        return [go(3),0xd2800024,0x14000004,0x14000002,0x14000002,go(-1)]

    def call(self):
        """BL or BLR to a subroutine that adds to x4, or BR over an instruction."""
        kind = self.rng.randrange(3)
        if kind==2:
            return [0x10000086,0xd61f00c0,0xd2800024,NOP,NOP]          # ADR x6; BR x6; MOV x4, #1
        jump = [0x94000004,NOP] if kind else [0x10000086,0xd63f00c0]  # BL, or ADR x6; BLR x6
        return [0xaa1e03ee,*jump,0xaa0e03fe,0x14000003,0x91000484,RET]

    # Floating point.
    def precision(self):
        return self.rng.getrandbits(1)<<22

    def arithmetic(self):
        return [self.pick(0x1e202800,0x1e203800,0x1e200800,0x1e201800,0x1e206800,0x1e207800,0x7ea0d400)
                |self.precision()|self.three(True)]

    def fused(self):
        return [0x1f000000|self.precision()|self.rng.getrandbits(1)<<21|self.rng.getrandbits(1)<<15
                |self.rng.randrange(5)<<10|self.three(True)]

    def rounding(self):
        """FABS, FNEG, FRINT and the conversion between single and double."""
        two = self.rng.randrange(5)|self.rng.randrange(5)<<5
        if self.rng.randrange(8)==0:
            return [self.pick(0x1e22c000,0x1e624000)|two]
        return [self.pick(0x1e204000,0x1e20c000,0x1e214000,0x1e24c000,0x1e254000,0x1e25c000,0x1e264000,0x1e274000)
                |self.precision()|two]

    def to_integer(self):
        way = self.pick(0x1e240000,0x1e280000,0x1e300000,0x1e380000)
        return [way|self.rng.getrandbits(1)<<31|self.rng.getrandbits(1)<<16|self.precision()
                |self.rng.randrange(5)<<5|self.pick(0,1,2,3,4,31)]

    def from_integer(self):
        if self.rng.randrange(3)==0:
            return [0x5e21d800|self.rng.getrandbits(1)<<29|self.precision()|self.rng.randrange(5)<<5|self.rng.randrange(5)]
        return [0x1e220000|self.rng.getrandbits(1)<<31|self.rng.getrandbits(1)<<16|self.precision()|self.reg()<<5|self.rng.randrange(5)]

    def move(self):
        a,b = self.rng.randrange(5),self.rng.randrange(5)
        return [self.pick(0x1e260000|b<<5|a,0x9e660000|b<<5|a,0x1e270000|b<<5|a,0x9e670000|b<<5|a,
                          0x1e201000|self.precision()|self.rng.randrange(256)<<13|a,
                          0x4ea01c00|b<<16|b<<5|a)]

    def compare(self):
        if self.rng.getrandbits(1):
            return [0x1e200400|self.precision()|self.rng.randrange(5)<<16|self.rng.randrange(16)<<12
                    |self.rng.randrange(5)<<5|self.rng.randrange(16)]
        zero = self.rng.getrandbits(1)
        return [0x1e202000|self.precision()|(0 if zero else self.rng.randrange(5)<<16)|self.rng.randrange(5)<<5|zero<<3]

    def select(self):
        return [0x1e200c00|self.precision()|self.rng.randrange(16)<<12|self.three(True)]

    def lanes(self):
        """SSHLL and USHLL of 32-bit lanes, and MOVI and FMOV to all lanes."""
        full = self.rng.getrandbits(1)<<30
        a,b = self.rng.randrange(5),self.rng.randrange(5)
        value = self.rng.randrange(256)
        value = value>>5<<16|(value&31)<<5
        return [self.pick(0x0f20a400|full|self.rng.getrandbits(1)<<29|self.rng.randrange(32)<<16|b<<5|a,
                          0x0f00e400|full|value|a,0x6f00e400|value|a,0x2f00e400|value|a,
                          0x0f00f400|full|value|a,0x6f00f400|value|a)]

    def any_vector(self):
        """Random words from the floating-point and vector encodings."""
        op = self.rng.getrandbits(32)&~(7<<25)|7<<25
        if self.rng.randrange(4):
            top = self.pick(0x1e,0x1f,0x4e,0x4f,0x6f,0x9e,0x2f,0x0f,0x7e,0x5e)
            op = op&0xffffff|top<<24
        op = op&~(0x3ff|31<<16)|self.three(True)
        if op>>24&31==31:
            op = op&~(31<<10)|self.rng.randrange(5)<<10
        return [op]

    def several(self):
        """A few integer instructions in a row, so that each gets what another left behind."""
        code = []
        for _ in range(5):
            code += getattr(self,self.pick('plain','plain','usual','load','pair','plain_vector'))()
        return code

    def plain(self):
        """ADD, SUB, AND, ORR, EOR, MOVK, UBFX and SBFX, always valid ones."""
        r = lambda: self.rng.randrange(5)
        top = self.rng.randrange(8)<<29
        kind = self.rng.randrange(5)
        if kind==0:
            return [top|0x11000000|self.rng.randrange(8192)<<10|r()<<5|r()]
        if kind==1:
            return [top|self.pick(0x0b000000,0x0a000000)|self.rng.randrange(3)<<22|self.rng.randrange(32)<<10
                    |r()<<16|r()<<5|r()]
        if kind==2:
            return [top|0x12000000|self.rng.randrange(32)<<16|self.rng.randrange(31)<<10|r()<<5|r()]
        if kind==3:
            return [self.pick(0x92800000,0xd2800000,0xf2800000)|self.rng.randrange(1<<18)<<5|r()]
        return [self.pick(0x13000000,0x33000000,0x53000000,0x93400000,0xb3400000,0xd3400000)
                |self.rng.randrange(32)<<16|self.rng.randrange(32)<<10|r()<<5|r()]

    def plain_vector(self):
        a,b = self.rng.randrange(5),self.rng.randrange(5)
        return [self.pick(0x9e660000,0x9e670000,0x1e260000,0x1e270000,0x0f20a400,0x2f20a400,0x4f20a400,0x6f20a400)|b<<5|a]


class Case:
    def __init__(self,family,maker):
        rng = maker.rng
        self.family = family
        self.body = getattr(maker,family)()
        self.x = [rng.choice(INTEGERS) if rng.getrandbits(1) else rng.getrandbits(rng.choice((8,32,64))) for _ in range(8)]
        self.x[5:] = SP,rng.randrange(-8,8)&M64,OUT
        self.v = [(self.number(rng),rng.getrandbits(64)) for _ in range(8)]
        self.memory = rng.randbytes(2*NEAR)
        # CMP xzr, xzr and a CCMP that is never met set the flags.
        words = [0xeb1f03ff,0xfa5f13e0|rng.randrange(16),*self.body,*AFTER]
        assert len(words)<=LITERALS
        words += [NOP]*(LITERALS-len(words))
        self.code = pack(f'<{LITERALS}I',*words)+rng.randbytes(SLOT-4*LITERALS)

    @staticmethod
    def number(rng):
        kind = rng.randrange(6)
        if kind<2:
            return rng.choice(DOUBLES)
        if kind<4:
            return rng.choice(SINGLES)|rng.getrandbits(32)<<32
        if kind==4:
            return unpack_from('<Q',pack('<d',rng.uniform(-1,1)*2.**rng.randrange(-4,70)))[0]
        return unpack_from('<I',pack('<f',rng.uniform(-1,1)*2.**rng.randrange(-4,70)))[0]|rng.getrandbits(32)<<32

    def record(self):
        return pack('<24Q',*self.x,*(half for q in self.v for half in q))+self.memory

    def interpret(self,address):
        image = SimpleNamespace(data=self.code,memory={},calls={},offset=lambda pc: pc-address,step=lambda: None,
                                uint=lambda at: unpack_from('<I',self.code,at)[0])
        steps = iter(range(500))
        image.step = lambda: next(steps)
        for i,(n,) in enumerate(iter_unpack('<Q',self.memory)):
            write(image,SP-NEAR+8*i,n)
        execute(image,address,list(self.x),0,list(self.v))
        def numbers(at,count):
            return tuple(read(image,at+8*i)&M64 for i in range(count))
        return numbers(OUT,SAVED//8),numbers(SP-NEAR,NEAR//4)


NAMES = [*(f'x{i}' for i in range(7)),'sp','N','Z','C','V',*(f'v{i//2}'+'.low .high'.split()[i%2] for i in range(16))]
MUST = ('usual','load','pair','literal','ordered','branch','call','arithmetic','fused','rounding','to_integer',
        'from_integer','move','compare','select','lanes')
MAY = ('immediate','register','any_memory','any_vector','several')
REFUSALS = ('Unsupported','Invalid')


def same(name,a,b):
    """Equal, or both not a number: which of the many NaNs comes out is not compared."""
    if a==b:
        return True
    nan = lambda n,exponent,bits: n>>bits&exponent==exponent and n&((1<<bits)-1)
    if not name.startswith('v'):
        return False
    return bool(nan(a,0x7ff,52) and nan(b,0x7ff,52)
                or a>>32==b>>32 and nan(a&0xffffffff,0xff,23) and nan(b&0xffffffff,0xff,23))


@unittest.skipUnless(sys.platform=='darwin' and platform.machine()=='arm64' and shutil.which('clang'),
                     'needs a Mac with an ARM64 chip, and clang')
class ChipTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = []
        for family in MUST+MAY:
            maker = Maker(random.Random(f'{SEED} {family}'))
            cls.cases += [Case(family,maker) for _ in range(CASES*(10 if family in MAY else 1))]
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            (folder/'cases').write_bytes(b''.join(c.code for c in cls.cases))
            (folder/'input').write_bytes(b''.join(c.record() for c in cls.cases))
            subprocess.run(['clang','-O1','-Wall','-Werror',f'-DCASES="{folder/"cases"}"','-o',folder/'chip',
                            ROOT/'scripts/arm64-chip.c'],check=True)
            subprocess.run([folder/'chip',folder/'input',folder/'output'],check=True)
            data = (folder/'output').read_bytes()
        layout = f'<2Q{SAVED//8}Q{NEAR//4}Q'
        assert len(data)==calcsize(layout)*len(cls.cases)
        for case,values in zip(cls.cases,iter_unpack(layout,data)):
            case.address,case.signal = values[:2]
            case.chip = values[2:2+SAVED//8],values[2+SAVED//8:]

    def check(self,family):
        counts,wrong = Counter(),[]
        for case in (c for c in self.cases if c.family==family):
            if case.signal:
                # The chip does not have this instruction, or it is no instruction.
                counts['not on this chip'] += 1
                continue
            try:
                got = case.interpret(case.address)
            except Exception as exc:
                if family in MAY and str(exc).startswith(REFUSALS):
                    counts['refused'] += 1
                    continue
                difference = f'{type(exc).__name__}: {exc}'
            else:
                pairs = [*zip(NAMES,got[0],case.chip[0]),
                         *((f'[sp{8*i-NEAR:+}]',a,b) for i,(a,b) in enumerate(zip(got[1],case.chip[1])))]
                difference = ', '.join(f'{name} is {a:#x}, chip says {b:#x}' for name,a,b in pairs if not same(name,a,b))
            counts['compared'] += 1
            if difference:
                wrong.append(' '.join(f'{op:08x}' for op in case.body)+': '+difference)
        print(f'{family}: {dict(counts)}, {len(wrong)} wrong',file=sys.stderr)
        if family in MUST:
            self.assertFalse(counts['not on this chip'],'These cases must all run on the chip')
        self.assertGreater(counts['compared'],CASES//2 if family in MUST else 0,'Too few cases were compared')
        self.assertFalse(wrong,f'{len(wrong)} of {counts["compared"]} differ, such as\n'+'\n'.join(wrong[:12]))


for name in MUST+MAY:
    setattr(ChipTests,'test_'+name,lambda self,family=name: self.check(family))


if __name__=='__main__':
    unittest.main()
