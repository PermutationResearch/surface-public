"""java.util.concurrent.CountDownLatch over the session's blocking-wait model (Framework.block)."""
from .native import Widget

LATCH = 'Ljava/util/concurrent/CountDownLatch;'


def millis(amount, unit):
    """A (long, TimeUnit) timeout in milliseconds, rounded up so a short wait is not zero."""
    from .java_more import TIME_UNITS
    nanos = amount*TIME_UNITS.get(unit,10**6)
    return max(0,-(-nanos//10**6))


def invoke(vm, name, args):
    from .dalvik import GuestException
    obj = args[0] if args else None
    if not isinstance(obj,Widget):
        return NotImplemented
    state = obj.fields
    if name=='<init>':
        if args[1]<0:
            raise GuestException('Ljava/lang/IllegalArgumentException;','count < 0')
        state['count'] = args[1]
        return None
    if name=='countDown':
        state['count'] = max(0,state['count']-1)
        return None
    if name=='getCount':
        return state['count']
    if name=='await':
        ready = lambda:state['count']==0
        if len(args)==1:
            vm.block(ready)
            return None
        return int(vm.block(ready,millis(args[1],args[2])))
    if name=='toString':
        from .java import identity_hash
        return f"java.util.concurrent.CountDownLatch@{identity_hash(obj):x}[Count = {state['count']}]"
    return NotImplemented
