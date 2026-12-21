"""Runtime-visible annotations and declared methods of guest classes, read from the DEX as ART reads them.

Reflection over guest classes (getDeclaredMethods, getAnnotation) is what libraries such as EventBus use
to find their subscriber methods. Only RUNTIME-visible annotations are returned, as on a phone.
"""
from struct import unpack_from

from .native import Widget

METHOD = 'Ljava/lang/reflect/Method;'
FIELD = 'Ljava/lang/reflect/Field;'
VISIBILITY_RUNTIME = 1
LIMIT = 256  # Annotations or elements read from one set.


def encoded_value(image, pos):
    """(value, next position) for a DEX encoded_value. Enums and types are tagged for later resolution."""
    tag = image.data[pos]
    kind,arg = tag&31,tag>>5
    pos += 1
    size = arg+1
    if kind in (0x00,0x02,0x03,0x04,0x06):  # byte, short, char, int, long
        raw = int.from_bytes(image.data[pos:pos+size],'little',signed=kind!=0x03)
        return raw,pos+size
    if kind==0x10:  # float: the high-order bytes are given
        raw = image.data[pos:pos+size].rjust(4,b'\0')
        return unpack_from('<f',raw)[0],pos+size
    if kind==0x11:
        raw = image.data[pos:pos+size].rjust(8,b'\0')
        return unpack_from('<d',raw)[0],pos+size
    index = int.from_bytes(image.data[pos:pos+size],'little') if kind<0x1c else 0
    if kind==0x17:
        return image.string(index),pos+size
    if kind==0x18:
        return ('type',image.typename(index)),pos+size
    if kind in (0x19,0x1b):
        return ('enum' if kind==0x1b else 'field',image.field(index)),pos+size
    if kind in (0x15,0x16,0x1a):
        return ('member',index),pos+size  # Method types, handles and methods: identities only.
    if kind==0x1c:
        count,pos = image.integer(pos)
        values = []
        for _ in range(min(count,LIMIT)):
            value,pos = encoded_value(image,pos)
            values.append(value)
        return values,pos
    if kind==0x1d:
        return encoded_annotation(image,pos)
    if kind==0x1e:
        return None,pos
    if kind==0x1f:
        return bool(arg),pos
    raise ValueError('Invalid DEX encoded value')


def encoded_annotation(image, pos):
    type_index,pos = image.integer(pos)
    count,pos = image.integer(pos)
    elements = {}
    for _ in range(min(count,LIMIT)):
        name,pos = image.integer(pos)
        elements[image.string(name)],pos = encoded_value(image,pos)
    return ('annotation',image.typename(type_index),elements),pos


def annotation_set(image, offset):
    """[(type descriptor, elements)] of the runtime-visible annotations in an annotation_set_item."""
    if not offset:
        return []
    found = []
    for i in range(min(image.word(offset),LIMIT)):
        item = image.word(offset+4+4*i)
        if image.data[item]!=VISIBILITY_RUNTIME:
            continue  # BUILD and SYSTEM annotations are not visible to reflection.
        (_,kind,elements),_ = encoded_annotation(image,item+1)
        found.append((kind,elements))
    return found


def directory(image, class_offset):
    """(class annotations offset, {method index: annotation set offset}) from the class's directory."""
    base = image.word(class_offset+20)
    if not base:
        return 0,{}
    class_set,fields,methods,_ = unpack_from('<4I',image.data,base)
    pos = base+16+8*fields
    found = {}
    for i in range(min(methods,4096)):
        index,offset = unpack_from('<2I',image.data,pos+8*i)
        found[index] = offset
    return class_set,found


def declared_methods(image, class_offset):
    """[(method index, (owner, name, result, params), access flags)] for every method the class declares."""
    pos = image.word(class_offset+24)
    if not pos:
        return []
    counts = []
    for _ in range(4):
        n,pos = image.integer(pos)
        counts.append(min(n,4096))
    for count in counts[:2]:
        for _ in range(count):
            _,pos = image.integer(pos)
            _,pos = image.integer(pos)
    found = []
    for count in counts[2:]:
        index = 0
        for _ in range(count):
            delta,pos = image.integer(pos)
            index += delta
            flags,pos = image.integer(pos)
            _,pos = image.integer(pos)
            found.append((index,image.method(index),flags))
    return found


def declared_fields(image, class_offset):
    """[((owner, name, type), access flags)] for the class's static, then instance, fields."""
    pos = image.word(class_offset+24)
    if not pos:
        return []
    counts = []
    for _ in range(4):
        n,pos = image.integer(pos)
        counts.append(min(n,65536))
    found = []
    for count in counts[:2]:
        index = 0
        for _ in range(count):
            delta,pos = image.integer(pos)
            index += delta
            flags,pos = image.integer(pos)
            found.append((image.field(index),flags))
    return found


def fields(vm, owner, public_only):
    """getDeclaredFields: this class's fields. getFields: public ones, inherited guest ones included."""
    found,target = [],owner
    for _ in range(32):
        place = getattr(vm,'class_defs',{}).get(target)
        if place is None:
            break
        for key,flags in declared_fields(*place):
            if not public_only or flags&1:
                found.append(Widget(FIELD,key[1],fields={'cls':key[0],'fname':key[1],'type':key[2],'flags':flags}))
        if not public_only or target not in vm.parents:
            break
        target = vm.parents[target]
    return found


def class_info(vm, owner):
    found = getattr(vm,'class_defs',{}).get(owner)
    if found is None:
        return None
    image,offset = found
    cache = vm.application.fields.setdefault('reflection',{}) if hasattr(vm,'application') else {}
    if owner not in cache:
        class_set,method_sets = directory(image,offset)
        cache[owner] = dict(image=image,annotations=annotation_set(image,class_set),
                            methods=[(key,flags,annotation_set(image,method_sets.get(index,0)))
                                     for index,key,flags in declared_methods(image,offset)])
    return cache[owner]


def resolve(vm, value, depth):
    """A decoded element value as the guest sees it: enum constants, Class objects, nested annotations."""
    if isinstance(value,tuple):
        if value[0]=='enum':
            owner,name,_ = value[1]
            vm.initialize(owner,depth+1)
            return next((v for k,v in vm.statics.items() if k[0]==owner and k[1]==name),name)
        if value[0]=='type':
            return value[1]
        if value[0]=='annotation':
            return instance(vm,value[1],value[2],depth)
        if value[0]=='field':
            return Widget('Ljava/lang/reflect/Field;',value[1][1],fields={'cls':value[1][0],'fname':value[1][1]})
        return 0
    if isinstance(value,list):
        return [resolve(vm,v,depth) for v in value]
    if value is None:
        return 0
    if isinstance(value,bool):
        return int(value)
    return value


def defaults(vm, kind):
    """The annotation type's element defaults, from its dalvik.annotation.AnnotationDefault."""
    info = class_info(vm,kind)
    if info is None:
        return {}
    image,offset = vm.class_defs[kind]
    class_set,_ = directory(image,offset)
    if not class_set:
        return {}
    for i in range(min(image.word(class_set),LIMIT)):
        item = image.word(class_set+4+4*i)
        (_,found,elements),_ = encoded_annotation(image,item+1)
        if found=='Ldalvik/annotation/AnnotationDefault;' and isinstance(elements.get('value'),tuple):
            return elements['value'][2]
    return {}


def instance(vm, kind, elements, depth):
    """An annotation object: its element methods answer from the given values, then the defaults."""
    values = dict(defaults(vm,kind))
    values.update(elements)
    return Widget(kind,fields={'annotationType':kind,'elements':values,'depth':depth})


def find(vm, sets, wanted, depth):
    for kind,elements in sets:
        if kind==wanted:
            return instance(vm,kind,elements,depth)
    return 0


def method_widget(key, flags, annotations):
    return Widget(METHOD,key[1],fields={'key':key,'flags':flags,'annotations':annotations})


def methods(vm, owner, public_only):
    """getDeclaredMethods: this class's methods. getMethods: public ones, inherited guest ones included."""
    found,seen,target = [],set(),owner
    for _ in range(32):
        info = class_info(vm,target)
        if info is None:
            break
        for key,flags,annotations in info['methods']:
            if key[1] in ('<init>','<clinit>') or (public_only and not flags&1):
                continue
            signature = key[1],key[2],key[3]
            if signature in seen:
                continue
            seen.add(signature)
            found.append(method_widget(key,flags,annotations))
        if not public_only or target not in vm.parents:
            break
        target = vm.parents[target]
    return found


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if owner=='Ljava/lang/Class;' and isinstance(obj,str) and class_info(vm,obj) is not None:
        if name in ('getDeclaredMethods','getMethods'):
            return methods(vm,obj,name=='getMethods')
        if name in ('getDeclaredFields','getFields'):
            return fields(vm,obj,name=='getFields')
        if name in ('getAnnotation','getDeclaredAnnotation','isAnnotationPresent'):
            found = find(vm,class_info(vm,obj)['annotations'],args[1],depth)
            return int(found!=0) if name=='isAnnotationPresent' else found
        if name in ('getAnnotations','getDeclaredAnnotations'):
            return [instance(vm,k,e,depth) for k,e in class_info(vm,obj)['annotations']]
    if owner==METHOD and isinstance(obj,Widget) and 'flags' in obj.fields:
        key = obj.fields['key']
        if name in ('getAnnotation','getDeclaredAnnotation','isAnnotationPresent'):
            found = find(vm,obj.fields['annotations'],args[1],depth)
            return int(found!=0) if name=='isAnnotationPresent' else found
        if name in ('getAnnotations','getDeclaredAnnotations'):
            return [instance(vm,k,e,depth) for k,e in obj.fields['annotations']]
        if name=='getModifiers':
            return obj.fields['flags']&0xffff
        if name=='getName':
            return key[1]
        if name in ('getParameterTypes','getGenericParameterTypes'):
            return list(key[3])
        if name=='getParameterCount':
            return len(key[3])
        if name in ('getReturnType','getGenericReturnType'):
            return key[2]
        if name=='getDeclaringClass':
            return key[0]
        if name in ('isBridge','isSynthetic','isVarArgs'):
            return int(bool(obj.fields['flags']&{'isBridge':0x40,'isSynthetic':0x1000,'isVarArgs':0x80}[name]))
        if name=='setAccessible':
            return None
    if owner==FIELD and isinstance(obj,Widget) and 'flags' in obj.fields:
        if name=='getModifiers':
            return obj.fields['flags']&0xffff
        if name in ('getType','getGenericType'):
            return obj.fields['type']
        if name=='getDeclaringClass':
            return obj.fields['cls']
    if isinstance(obj,Widget) and 'elements' in obj.fields and 'annotationType' in obj.fields:
        if name=='annotationType':
            return obj.fields['annotationType']
        if name in obj.fields['elements']:
            return resolve(vm,obj.fields['elements'][name],depth)
    return NotImplemented
