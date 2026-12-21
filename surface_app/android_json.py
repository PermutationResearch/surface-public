"""org.json objects for guest code, held as session values."""
import json

from .native import Widget

OBJECT = 'Lorg/json/JSONObject;'
ARRAY = 'Lorg/json/JSONArray;'
LIMIT = 1<<20


def error(message):
    from .dalvik import GuestException
    return GuestException('Lorg/json/JSONException;',message)


def wrap(value):
    if isinstance(value,dict):
        return Widget(OBJECT,fields={'map':{key:wrap(item) for key,item in value.items()}})
    if isinstance(value,list):
        return Widget(ARRAY,fields={'items':[wrap(item) for item in value]})
    if isinstance(value,bool):
        return int(value)
    return 0 if value is None else value


def plain(value):
    if isinstance(value,Widget):
        if value.kind==OBJECT:
            return {key:plain(item) for key,item in value.fields.get('map',{}).items()}
        if value.kind==ARRAY:
            return [plain(item) for item in value.fields.get('items',[])]
        return value.text
    return value


def parse(text,kind):
    if not isinstance(text,str) or len(text)>LIMIT:
        raise error('Unsupported JSON text')
    try:
        value = json.loads(text)
    except ValueError:
        raise error('Malformed JSON') from None
    if not isinstance(value,dict if kind==OBJECT else list):
        raise error('Unexpected JSON value')
    return wrap(value)


def typed(name,value,missing):
    suffix = name[3:]
    if value is missing:
        return missing
    try:
        if suffix=='String':
            return value if isinstance(value,str) else json.dumps(plain(value))
        if suffix in ('Int','Long'):
            return int(float(value))
        if suffix=='Double':
            return float(value)
        if suffix=='Boolean':
            return int(value in (1,'true',True))
    except (TypeError,ValueError):
        return missing
    if suffix in ('JSONObject','JSONArray') and getattr(value,'kind',None)!='Lorg/json/'+suffix+';':
        return missing
    return value


def invoke(owner,name,args):
    obj = args[0] if args else None
    if owner not in (OBJECT,ARRAY) or not isinstance(obj,Widget):
        return NotImplemented
    if owner==OBJECT:
        data = obj.fields.setdefault('map',{})
        if name=='<init>':
            if len(args)>1 and isinstance(args[1],str):
                data.update(parse(args[1],OBJECT).fields['map'])
            elif len(args)>1 and isinstance(args[1],Widget):
                data.update(args[1].fields.get('map',args[1].fields))
            return
        if name in ('put','putOpt','accumulate'):
            if len(data)>=4096 and args[1] not in data:
                raise error('JSON object exceeds size limit')
            data[args[1]] = args[2]
            return obj
        if name in ('has','isNull'):
            present = args[1] in data
            return int(present) if name=='has' else int(not present or data[args[1]]==0 and not isinstance(data[args[1]],int))
        if name=='length':
            return len(data)
        if name=='remove':
            return data.pop(args[1],0)
        if name=='keys':
            return list(reversed(data))
        if name=='names':
            return Widget(ARRAY,fields={'items':list(data)}) if data else 0
        if name=='toString':
            return json.dumps(plain(obj),indent=args[1] if len(args)>1 else None)
        key = args[1]
    else:
        data = obj.fields.setdefault('items',[])
        if name=='<init>':
            if len(args)>1:
                source = args[1]
                values = ([child.fields.get('value',child.text) for child in source.children] if isinstance(source,Widget)
                          else parse(source,ARRAY).fields['items'])
                if len(values)>4096:
                    raise error('JSON array exceeds size limit')
                data[:] = values
            return
        if name=='length':
            return len(data)
        if name=='put':
            if len(data)>=4096:
                raise error('JSON array exceeds size limit')
            if len(args)==3 and isinstance(args[1],int) and 0<=args[1]<len(data):
                data[args[1]] = args[2]
            else:
                data.append(args[-1])
            return obj
        if name=='toString':
            return json.dumps(plain(obj),indent=args[1] if len(args)>1 else None)
        if name=='join':
            return args[1].join(json.dumps(plain(item)) for item in data)
        key = args[1] if len(args)>1 else None
    if name.startswith(('get','opt')) and (name=='get' or name=='opt' or name[3:] in (
            'String','Int','Long','Double','Boolean','JSONObject','JSONArray')):
        missing = object()
        if owner==OBJECT:
            value = data.get(key,missing)
        else:
            value = data[key] if isinstance(key,int) and 0<=key<len(data) else missing
        if len(name)>3:
            value = typed(name,value,missing)
        if value is missing:
            if name.startswith('get'):
                raise error('No value for '+str(key))
            if len(args)>2:
                return args[2]
            return {'String':'','Double':float('nan')}.get(name[3:],0)
        return value
    return NotImplemented
