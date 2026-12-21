"""java.util.regex on the linear-time engine in java_regex. Guest patterns never reach Python's backtracking re."""
from .native import Widget
from . import java_regex

PATTERN = 'Ljava/util/regex/Pattern;'
MATCHER = 'Ljava/util/regex/Matcher;'
CACHE = {}
CACHE_LIMIT = 256


def program(source, flags=0):
    key = source,flags
    found = CACHE.get(key)
    if found is None:
        found = java_regex.Program(source,flags)
        if len(CACHE)>=CACHE_LIMIT:
            CACHE.clear()
        CACHE[key] = found
    return found


def guest_error(kind, message):
    from .dalvik import GuestException
    return GuestException(kind,message)


def compile_pattern(source, flags=0):
    if not isinstance(source,str):
        raise guest_error('Ljava/lang/NullPointerException;','Null regular expression')
    try:
        program(source,flags)
    except ValueError as exc:
        if 'backtracking' in str(exc) and not flags & java_regex.LITERAL:
            # Java accepts the pattern. Only matching it is refused, when the app asks.
            import re
            try:
                re.compile(source)  # Syntax check only; Python's engine never runs a guest pattern.
            except (re.error,RecursionError,OverflowError):
                raise guest_error('Ljava/util/regex/PatternSyntaxException;',str(exc)) from None
        elif 'Unsupported' in str(exc) or 'limit' in str(exc) or 'large' in str(exc):
            raise
        else:
            raise guest_error('Ljava/util/regex/PatternSyntaxException;',str(exc)) from None
    return Widget(PATTERN,source,fields={'flags':flags})


def text_of(value):
    return value.text if isinstance(value,Widget) else value


def quote(text):
    return '\\Q'+text.replace('\\E','\\E\\\\E\\Q')+'\\E'


def replace_all(text, pattern, replacement, first=False):
    return java_regex.replace(program(pattern),text,text_of(replacement),first)


def split(text, pattern, limit=0):
    return java_regex.split(program(pattern),text,limit)


def matcher(pattern, text):
    return Widget(MATCHER,text,fields={'pattern':pattern,'caps':None,'offset':0,'append':0})


def caps(obj):
    found = obj.fields.get('caps')
    if found is None:
        raise guest_error('Ljava/lang/IllegalStateException;','No match found')
    return found


def group_index(obj, args, prog):
    if len(args)<2:
        return 0
    if isinstance(args[1],str):
        if args[1] not in prog.names:
            raise guest_error('Ljava/lang/IllegalArgumentException;','No group with name <'+args[1]+'>')
        return prog.names[args[1]]
    if not 0<=args[1]<=prog.groups:
        raise guest_error('Ljava/lang/IndexOutOfBoundsException;','No group '+str(args[1]))
    return args[1]


def invoke(owner, name, args):
    obj = args[0] if args else None
    if owner==PATTERN:
        if name=='compile':
            return compile_pattern(*args)
        if name=='quote':
            return quote(obj)
        if name=='matches' and isinstance(obj,str):
            return int(program(obj).match_all(text_of(args[1])) is not None)
        if name in ('pattern','toString'):
            return obj.text
        if name=='flags':
            return obj.fields['flags']
        if name=='matcher':
            return matcher(obj,text_of(args[1]))
        if name=='split':
            return java_regex.split(program(obj.text,obj.fields['flags']),text_of(args[1]),args[2] if len(args)>2 else 0)
    if owner==MATCHER:
        pattern = obj.fields['pattern']
        prog = program(pattern.text,pattern.fields['flags'])
        text = obj.text
        if name=='find':
            if len(args)>1:
                if not 0<=args[1]<=len(text):
                    raise guest_error('Ljava/lang/IndexOutOfBoundsException;','Illegal start index')
                obj.fields['offset'] = args[1]
                obj.fields['append'] = 0
            start = obj.fields['offset']
            found = prog.search(text,start) if start<=len(text) else None
            obj.fields['caps'] = found
            obj.fields['offset'] = found[1]+(found[0]==found[1]) if found else len(text)+1
            return int(found is not None)
        if name in ('matches','lookingAt'):
            found = prog.match_all(text) if name=='matches' else prog.match_prefix(text)
            obj.fields['caps'] = found
            if found:
                obj.fields['offset'] = found[1]+(found[0]==found[1])
            return int(found is not None)
        if name in ('group','start','end'):
            found = caps(obj)
            index = group_index(obj,args,prog)
            lo, hi = found[2*index], found[2*index+1]
            if name=='group':
                return text[lo:hi] if lo>=0 else 0
            return (lo if name=='start' else hi) if lo>=0 else -1
        if name=='groupCount':
            return prog.groups
        if name=='hitEnd':
            return int(obj.fields['offset']>=len(text))
        if name=='reset':
            if len(args)>1:
                obj.text = text_of(args[1])
            obj.fields.update(caps=None,offset=0,append=0)
            return obj
        if name=='usePattern':
            obj.fields['pattern'] = args[1]
            return obj
        if name in ('replaceAll','replaceFirst'):
            obj.fields.update(caps=None,offset=0,append=0)
            return java_regex.replace(prog,text,text_of(args[1]),name=='replaceFirst')
        if name=='appendReplacement':
            found = caps(obj)
            buffer = args[1]
            buffer.text += text[obj.fields['append']:found[0]]+java_regex.expand(prog,found,text,text_of(args[2]))
            obj.fields['append'] = found[1]
            return obj
        if name=='appendTail':
            args[1].text += text[obj.fields['append']:]
            return args[1]
        if name=='toMatchResult':
            return Widget(MATCHER,text,fields={'pattern':pattern,'caps':caps(obj),'offset':0,'append':0})
    if owner=='Ljava/util/regex/MatchResult;' and isinstance(obj,Widget) and obj.kind==MATCHER:
        return invoke(MATCHER,name,args)
    raise ValueError('Unsupported Java method '+owner+'.'+name)
