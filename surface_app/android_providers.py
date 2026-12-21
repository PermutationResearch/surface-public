"""ContentResolver calls to the app's own <provider>s.

On a phone a content:// URI whose authority the app declares reaches that app's ContentProvider. The
provider is created and its onCreate runs on first use, as the platform does lazily for its own process.
Authorities of other apps have no provider in the session: queries return no rows, as before.
"""
from .native import Widget

PROVIDER = 'Landroid/content/ContentProvider;'
URI = 'Landroid/net/Uri;'
VALUES = 'Landroid/content/ContentValues;'
CALLS = {
    'query':('Landroid/database/Cursor;',(URI,'[Ljava/lang/String;','Ljava/lang/String;','[Ljava/lang/String;','Ljava/lang/String;')),
    'insert':(URI,(URI,VALUES)),
    'update':('I',(URI,VALUES,'Ljava/lang/String;','[Ljava/lang/String;')),
    'delete':('I',(URI,'Ljava/lang/String;','[Ljava/lang/String;')),
    'bulkInsert':('I',(URI,'['+VALUES)),
    'getType':('Ljava/lang/String;',(URI,)),
}


def declared(vm):
    """{authority: provider class descriptor} from the manifest."""
    app = vm.application
    if 'providerAuthorities' in app.fields:
        return app.fields['providerAuthorities']
    from .android_services import manifest_identity
    from .android_xml import START_TAG, events
    package = manifest_identity(vm)['package']
    try:
        data = vm.read('AndroidManifest.xml') if vm.read else b''
    except KeyError:
        data = b''
    found = {}
    for event,tag,attributes,_ in (events(data) if data[:2]==bytes((3,0)) else ()):
        if event!=START_TAG or tag!='provider':
            continue
        values = {name:raw for name,_,_,raw in attributes}
        name = values.get('name') or ''
        if name.startswith('.') or '.' not in name:
            name = package+('' if name.startswith('.') else '.')+name
        for authority in (values.get('authorities') or '').split(';'):
            if authority:
                found[authority] = 'L'+name.replace('.','/')+';'
    app.fields['providerAuthorities'] = found
    return found


def authority(uri):
    text = uri.text if isinstance(uri,Widget) else uri
    if not isinstance(text,str) or not text.startswith('content://'):
        return None
    return text[10:].partition('/')[0].partition('?')[0]


def provider(vm, uri, depth):
    """The app's provider instance for the URI's authority, or None."""
    target = declared(vm).get(authority(uri))
    if target is None or target not in vm.parents and not any(k[0]==target for k in vm.code):
        return None
    running = vm.application.fields.setdefault('providers',{})
    if target not in running:
        from .android_device import lifecycle
        vm.initialize(target,depth)
        instance = Widget(target)
        running[target] = instance
        lifecycle(vm,instance,'<init>',depth)
        create = own_method(vm,instance,'onCreate',())
        if create is not None:
            vm.execute(create,[instance],depth+1)
    return running[target]


def own_method(vm, instance, name, params):
    """The provider's own override of a ContentProvider method, or None to use the platform default."""
    owner = instance.kind
    for _ in range(32):
        for key in vm.code:
            if key[0]==owner and key[1]==name and key[3]==params:
                return key
        if owner not in vm.parents or vm.parents[owner]==PROVIDER:
            return None
        owner = vm.parents[owner]
    return None


def resolve(vm, name, args, depth):
    """A ContentResolver call answered by the app's own provider, or NotImplemented."""
    if name not in CALLS or len(args)<2:
        return NotImplemented
    instance = provider(vm,args[1],depth)
    if instance is None:
        return NotImplemented
    if name=='query':
        given = list(args[1:6])+[0]*(5-len(args[1:6]))  # query(uri, projection, selection, selectionArgs, sortOrder)
        args = [args[0],*given[:5]]
    result,params = CALLS[name]
    key = own_method(vm,instance,name,params)
    if key is not None:
        return vm.execute(key,[instance,*args[1:1+len(params)]],depth+1)
    if name=='bulkInsert':
        # ContentProvider's default bulkInsert calls insert once per row.
        rows = args[2] if isinstance(args[2],list) else []
        for row in rows:
            resolve(vm,'insert',[args[0],args[1],row],depth+1)
        return len(rows)
    if name=='getType':
        return 0
    raise ValueError('Content provider does not implement '+name)
