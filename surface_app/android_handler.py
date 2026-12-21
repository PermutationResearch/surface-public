"""android.os.Handler messages.

Immediate sends are delivered during the call, as the session has always done. Delayed sends wait
in the guest-time queue beside posted Runnables and are delivered when that time passes.
"""
from .native import Widget

HANDLER = 'Landroid/os/Handler;'
MESSAGE = 'Landroid/os/Message;'
CALLBACK = 'Landroid/os/Handler$Callback;'
DELIVERY = 'MessageDelivery'
OWNERS = {HANDLER,MESSAGE}
QUEUE_LIMIT = 128


def field(name, kind='I'):
    return MESSAGE,name,kind


def message(target=0, what=0, arg1=0, arg2=0, obj=0):
    item = Widget(MESSAGE)
    item.fields.update({field('what'):what,field('arg1'):arg1,field('arg2'):arg2,
                        field('obj','Ljava/lang/Object;'):obj,'target':target})
    return item


def obtain(target, values):
    """The what/obj and what/arg1/arg2[/obj] overloads shared by obtainMessage and Message.obtain."""
    what = values[0] if values else 0
    if len(values)==2:
        return message(target,what,obj=values[1])
    if len(values)>=3:
        return message(target,what,values[1],values[2],values[3] if len(values)>3 else 0)
    return message(target,what)


def deliver(vm, handler, item, depth):
    """Handler.dispatchMessage: the Callback first, then the handler's own handleMessage."""
    from .android_dispatch import override
    callback = handler.fields.get('callback')
    if callback is not None:
        handled = vm.invoke((callback.kind,'handleMessage','Z',(MESSAGE,)),[callback,item],depth+1,virtual=True)
        if handled:
            return
    override(vm,handler,'handleMessage','V',(MESSAGE,),[item],depth)


def enqueue(vm, handler, item, when):
    if len(vm.pending)>=QUEUE_LIMIT:
        raise ValueError('Too many guest callbacks')
    item.fields['target'] = handler
    vm.advance = vm.drain
    vm.pending.append((max(when,vm.clock),Widget(DELIVERY,fields={'handler':handler,'message':item}),False))
    return 1


def queued(vm, handler, test):
    return [entry for entry in vm.pending if entry[1].kind==DELIVERY and entry[1].fields['handler'] is handler
            and test(entry[1].fields['message'])]


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if owner==MESSAGE:
        if name=='obtain':
            if args and isinstance(args[0],Widget) and args[0].kind==MESSAGE:
                copy = Widget(MESSAGE,fields=dict(args[0].fields))
                return copy
            target = args[0] if args and isinstance(args[0],Widget) else 0
            return obtain(target,list(args[1:]))
        if name=='<init>':
            obj.fields.update(message().fields)
            return None
        if name=='sendToTarget':
            target = obj.fields.get('target')
            if not isinstance(target,Widget):
                from .dalvik import GuestException
                raise GuestException('Ljava/lang/NullPointerException;','Message has no target')
            deliver(vm,target,obj,depth)
            return None
        if name=='getTarget':
            return obj.fields.get('target',0)
        if name=='setTarget':
            obj.fields['target'] = args[1]
            return None
        if name in ('setData','getData','peekData'):
            if name=='setData':
                obj.fields['data'] = args[1]
                return None
            if name=='getData' and not obj.fields.get('data'):
                obj.fields['data'] = Widget('Landroid/os/Bundle;')
            return obj.fields.get('data',0)
        if name in ('recycle','setAsynchronous'):
            return None
        return NotImplemented
    if not isinstance(obj,Widget):
        return NotImplemented
    if name=='<init>':
        for value in args[1:]:
            if isinstance(value,Widget) and vm.is_kind(value.kind,CALLBACK):
                obj.fields['callback'] = value
            elif isinstance(value,Widget) and value.kind in ('Looper','Landroid/os/Looper;'):
                obj.fields['looper'] = value
        return None
    if name=='obtainMessage':
        return obtain(obj,list(args[1:]))
    if name in ('sendEmptyMessage','sendMessage','sendMessageAtFrontOfQueue','dispatchMessage'):
        item = message(obj,args[1]) if name=='sendEmptyMessage' else args[1]
        item.fields['target'] = obj
        deliver(vm,obj,item,depth)
        return None if name=='dispatchMessage' else 1
    if name in ('sendEmptyMessageDelayed','sendMessageDelayed','sendEmptyMessageAtTime','sendMessageAtTime'):
        item = message(obj,args[1]) if 'Empty' in name else args[1]
        when = args[2] if name.endswith('AtTime') else vm.clock+max(0,args[2])
        return enqueue(vm,obj,item,when)
    if name in ('removeMessages','hasMessages','removeEqualMessages','hasEqualMessages'):
        what = args[1]
        token = args[2] if len(args)>2 else 0
        def matches(item):
            return item.fields[field('what')]==what and (not token or item.fields[field('obj','Ljava/lang/Object;')] is token)
        found = queued(vm,obj,matches)
        if name.startswith('has'):
            return int(bool(found))
        vm.pending = [entry for entry in vm.pending if entry not in found]
        return None
    if name=='removeCallbacksAndMessages':
        token = args[1]
        found = queued(vm,obj,lambda item:not token or item.fields[field('obj','Ljava/lang/Object;')] is token)
        vm.pending = [entry for entry in vm.pending if entry not in found]
        return NotImplemented  # Posted Runnables are removed by the general handler that follows.
    if name=='getLooper':
        return obj.fields.get('looper') or main_looper(vm)
    return NotImplemented


def main_looper(vm):
    """The main thread's Looper: one object, so Looper.myLooper() == handler.getLooper() holds on it."""
    return vm.application.fields.setdefault('mainLooper',Widget('Looper'))
