"""java.util.PriorityQueue and PriorityBlockingQueue: a binary heap ordered by the queue's Comparator or by the
elements' natural order (compareTo), as the platform orders them. Iteration follows the heap array, which
Java leaves unspecified."""
from functools import cmp_to_key

from .native import Widget

OWNERS = {'Ljava/util/PriorityQueue;','Ljava/util/concurrent/PriorityBlockingQueue;'}
LIMIT = 4096


def compare(vm, queue, a, b, depth):
    from .android_dispatch import override
    comparator = queue.fields.get('comparator')
    if isinstance(comparator,Widget):
        return override(vm,comparator,'compare','I',('Ljava/lang/Object;','Ljava/lang/Object;'),[a,b],depth,0)
    if isinstance(a,Widget):
        return override(vm,a,'compareTo','I',('Ljava/lang/Object;',),[b],depth,0)
    return (a>b)-(a<b)  # Boxed numbers and Strings.


def ordered(vm, queue, values, depth):
    return sorted(values,key=cmp_to_key(lambda a,b:compare(vm,queue,a,b,depth)))


def sift_up(vm, queue, heap, index, depth):
    item = heap[index]
    while index>0:
        parent = (index-1)//2
        if compare(vm,queue,item,heap[parent],depth)>=0:
            break
        heap[index] = heap[parent]
        index = parent
    heap[index] = item


def sift_down(vm, queue, heap, index, depth):
    """Java's siftDown: move the item toward the leaves past its smaller child."""
    item,size = heap[index],len(heap)
    half = size//2
    while index<half:
        child = 2*index+1
        if child+1<size and compare(vm,queue,heap[child],heap[child+1],depth)>0:
            child += 1
        if compare(vm,queue,item,heap[child],depth)<=0:
            break
        heap[index] = heap[child]
        index = child
    heap[index] = item


def remove_at(vm, queue, heap, index, depth):
    last = heap.pop()
    if index<len(heap):
        heap[index] = last
        sift_down(vm,queue,heap,index,depth)
        if heap[index] is last:
            sift_up(vm,queue,heap,index,depth)


def offer(vm, queue, item, depth):
    from .dalvik import GuestException
    if item is None or type(item) is int and item==0:
        raise GuestException('Ljava/lang/NullPointerException;','')  # A plain 0 is null; a boxed 0 is BoxedZero.
    heap = queue.fields['heap']
    if len(heap)>=LIMIT:
        raise ValueError('Java collection exceeds size limit')
    if not heap and 'comparator' not in queue.fields:
        compare(vm,queue,item,item,depth)  # A lone element must still be Comparable, as on the platform.
    heap.append(item)
    sift_up(vm,queue,heap,len(heap)-1,depth)
    return 1


def is_comparator(vm, value):
    """A guest object whose class defines compare(Object, Object), as Comparators and their lambdas do."""
    owner = value.kind
    for _ in range(32):
        if (owner,'compare','I',('Ljava/lang/Object;','Ljava/lang/Object;')) in vm.code:
            return True
        if owner not in vm.parents:
            return False
        owner = vm.parents[owner]
    return False


def same(a, b):
    return a is b if isinstance(a,Widget) else a==b


def invoke(vm, owner, name, args, depth):
    from .dalvik import GuestException
    obj = args[0] if args else None
    if not isinstance(obj,Widget):
        return NotImplemented
    fields = obj.fields
    if name=='<init>':
        fields['heap'] = []
        for value in args[1:]:
            if isinstance(value,Widget) and value.kind in OWNERS:
                if 'comparator' in value.fields:
                    fields['comparator'] = value.fields['comparator']
                for item in value.fields.get('heap',[]):
                    offer(vm,obj,item,depth)
            elif isinstance(value,Widget) and is_comparator(vm,value):
                fields['comparator'] = value
            elif isinstance(value,(list,Widget)):
                from .java import items
                for item in items(value):  # PriorityQueue(Collection)
                    offer(vm,obj,item,depth)
            elif isinstance(value,int) and value<1:
                raise GuestException('Ljava/lang/IllegalArgumentException;','')  # initialCapacity < 1
        return None
    heap = fields.setdefault('heap',[])
    if name in ('add','offer','put'):
        offer(vm,obj,args[1],depth)
        return None if name=='put' else 1
    if name in ('peek','element'):
        if not heap:
            if name=='element':
                raise GuestException('Ljava/util/NoSuchElementException;','')
            return 0
        return heap[0]
    if name in ('poll','take') or name=='remove' and len(args)==1:
        if not heap:
            if name=='remove':
                raise GuestException('Ljava/util/NoSuchElementException;','')
            if name=='take':
                vm.block(lambda:bool(heap))  # take() waits for an element.
            elif len(args)==3:
                from .java_sync import millis
                vm.block(lambda:bool(heap),millis(args[1],args[2]))  # poll(timeout, unit)
            else:
                return 0
        if not heap:
            return 0
        top = heap[0]
        remove_at(vm,obj,heap,0,depth)
        return top
    if name=='remove':
        for index,value in enumerate(heap):
            if same(value,args[1]):
                remove_at(vm,obj,heap,index,depth)
                return 1
        return 0
    if name=='size':
        return len(heap)
    if name=='isEmpty':
        return int(not heap)
    if name=='clear':
        heap.clear()
        return None
    if name=='contains':
        return int(any(same(value,args[1]) for value in heap))
    if name=='toArray':
        return heap[:]
    if name=='iterator':
        return heap[::-1]  # Host iterators pop from the end.
    if name=='comparator':
        return fields.get('comparator',0)
    if name=='addAll':
        from .java import items
        added = 0
        for item in items(args[1]):
            added |= offer(vm,obj,item,depth)
        return added
    if name in ('drainTo',):
        target = args[1]
        limit = args[2] if len(args)>2 else len(heap)
        moved = 0
        while heap and moved<limit:
            top = heap[0]
            remove_at(vm,obj,heap,0,depth)
            vm.invoke((target.kind if isinstance(target,Widget) else 'Ljava/util/Collection;','add','Z',
                       ('Ljava/lang/Object;',)),[target,top],depth+1,virtual=True)
            moved += 1
        return moved
    if name=='remainingCapacity':
        return 0x7fffffff
    return NotImplemented
