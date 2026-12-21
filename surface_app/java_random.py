"""java.util.Random with the platform's exact algorithm, so seeded sequences match a phone."""
import math
import os

MULTIPLIER = 0x5DEECE66D
MASK = (1<<48)-1


def signed32(value):
    value &= 0xffffffff
    return value-(1<<32) if value>=1<<31 else value


class JavaRandom:
    def __init__(self, seed=None):
        if seed is None:
            seed = int.from_bytes(os.urandom(8),'big')
        self.set_seed(seed)

    def set_seed(self, seed):
        self.seed = (seed^MULTIPLIER)&MASK
        self.gaussian = None

    def next(self, bits):
        self.seed = (self.seed*MULTIPLIER+0xB)&MASK
        return signed32(self.seed>>(48-bits)) if bits==32 else self.seed>>(48-bits)

    def next_int(self, bound=None):
        if bound is None:
            return self.next(32)
        if bound<=0:
            raise ValueError('bound must be positive')
        if bound&-bound==bound:
            return (bound*self.next(31))>>31
        while True:
            bits = self.next(31)
            value = bits%bound
            if bits-value+(bound-1)<1<<31:
                return value

    def next_int_range(self, origin, bound):
        """Random.nextInt(origin, bound), as RandomSupport.boundedNextInt."""
        r = self.next(32)
        if origin>=bound:
            raise ValueError('bound must be greater than origin')
        n = signed32(bound-origin)
        m = n-1
        if n>0 and n&m==0:
            return signed32((r&m)+origin)
        if n>0:
            u = (r&0xffffffff)>>1
            while True:
                r = u%n
                if signed32(u+m-r)>=0:
                    return signed32(r+origin)
                u = (self.next(32)&0xffffffff)>>1
        while not origin<=r<bound:
            r = self.next(32)
        return r

    def next_long(self):
        value = (self.next(32)<<32)+self.next(32)
        value &= (1<<64)-1
        return value-(1<<64) if value>=1<<63 else value

    def next_boolean(self):
        return int(self.next(1)!=0)

    def next_float(self):
        return self.next(24)/float(1<<24)

    def next_double(self):
        return ((self.next(26)<<27)+self.next(27))*(1.0/(1<<53))

    def next_gaussian(self):
        if self.gaussian is not None:
            value,self.gaussian = self.gaussian,None
            return value
        while True:
            v1 = 2*self.next_double()-1
            v2 = 2*self.next_double()-1
            s = v1*v1+v2*v2
            if 0<s<1:
                break
        multiplier = math.sqrt(-2*math.log(s)/s)
        self.gaussian = v2*multiplier
        return v1*multiplier

    def next_bytes(self, out):
        i = 0
        while i<len(out):
            value = self.next(32)
            for _ in range(min(4,len(out)-i)):
                byte = value&255
                out[i] = byte-256 if byte>127 else byte
                value >>= 8
                i += 1


class SecureRandom(JavaRandom):
    """java.security.SecureRandom: every bit from the host's CSPRNG. A seed only adds to it, never replaces it."""

    def set_seed(self, seed):
        self.gaussian = None

    def next(self, bits):
        value = int.from_bytes(os.urandom(4),'big')>>(32-bits)
        return signed32(value) if bits==32 else value

    def next_bytes(self, out):
        for i,byte in enumerate(os.urandom(len(out))):
            out[i] = byte-256 if byte>127 else byte


SHARED = JavaRandom()  # Math.random's generator.


def invoke(rng, name, args):
    """Random's instance methods; args exclude the receiver."""
    if name=='nextInt':
        if len(args)==2:
            return rng.next_int_range(*args)
        return rng.next_int(args[0] if args else None)
    simple = {'nextLong':rng.next_long,'nextBoolean':rng.next_boolean,'nextFloat':rng.next_float,
              'nextDouble':rng.next_double,'nextGaussian':rng.next_gaussian}
    if name in simple and not args:
        return simple[name]()
    if name=='setSeed':
        rng.set_seed(args[0])
        return None
    if name=='nextBytes':
        rng.next_bytes(args[0])
        return None
    return NotImplemented
