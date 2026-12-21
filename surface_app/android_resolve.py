"""PackageManager intent resolution against the app's own manifest, the only package in the session.

queryIntentActivities and resolveActivity match an intent to the <intent-filter>s of the app's activities
the way the platform does: the action must be listed, every category of the intent must be listed, and the
data scheme and MIME type must fit. Other apps' activities are not installed, so they never match.
"""
from urllib.parse import urlsplit

from .native import Widget

MATCH_DEFAULT_ONLY = 0x10000
DEFAULT = 'android.intent.category.DEFAULT'
FILTER_LIMIT = 256


def filters(vm):
    """[(component tag, class descriptor, actions, categories, schemes, mime types)] from the manifest."""
    app = vm.application
    if 'intentFilters' in app.fields:
        return app.fields['intentFilters']
    from .android_services import manifest_identity
    from .android_xml import END_TAG, START_TAG, events
    package = manifest_identity(vm)['package']
    try:
        data = vm.read('AndroidManifest.xml') if vm.read else b''
    except KeyError:
        data = b''
    found,component,current = [],None,None
    for event,tag,attributes,_ in (events(data) if data[:2]==bytes((3,0)) else ()):
        values = {name:raw for name,_,_,raw in attributes}
        if event==END_TAG:
            if tag in ('activity','activity-alias','service','receiver'):
                component = None
            elif tag=='intent-filter' and current is not None:
                found.append(current)
                current = None
            continue
        if event!=START_TAG:
            continue
        if tag in ('activity','activity-alias','service','receiver'):
            name = values.get('targetActivity' if tag=='activity-alias' else 'name') or ''
            if name.startswith('.') or '.' not in name:
                name = package+('' if name.startswith('.') else '.')+name
            component = tag.replace('activity-alias','activity'),'L'+name.replace('.','/')+';'
        elif tag=='intent-filter' and component and len(found)<FILTER_LIMIT:
            current = (*component,set(),set(),set(),set())
        elif current is not None and tag in ('action','category','data'):
            if tag=='action' and values.get('name'):
                current[2].add(values['name'])
            elif tag=='category' and values.get('name'):
                current[3].add(values['name'])
            elif tag=='data':
                if values.get('scheme'):
                    current[4].add(values['scheme'])
                if values.get('mimeType'):
                    current[5].add(values['mimeType'])
    app.fields['intentFilters'] = found
    return found


def mime_fits(wanted, offered):
    if wanted in offered or '*/*' in offered:
        return True
    major = wanted.split('/')[0]
    return major+'/*' in offered or wanted.endswith('/*') and any(m.split('/')[0]==major for m in offered)


def matches(intent, entry, default_only=False):
    _,_,actions,categories,schemes,mimes = entry
    fields = intent.fields
    action = fields.get('action')
    if action is not None and action not in actions or action is None and not actions:
        return False
    wanted = set(fields.get('categories') or ())
    if default_only:
        wanted.add(DEFAULT)
    if not wanted<=categories:
        return False
    data = fields.get('data')
    url = data.text if isinstance(data,Widget) else data if isinstance(data,str) else ''
    scheme = urlsplit(url).scheme if url else ''
    mime = fields.get('type')
    if scheme or schemes:
        if scheme not in schemes and not (not schemes and scheme in ('content','file') and mimes):
            return False
    if mime or mimes:
        if not mime or not mime_fits(mime,mimes):
            return False
    return True


def resolve_info(vm, kind, descriptor):
    """A ResolveInfo for one of the app's components, with its ActivityInfo or ServiceInfo filled in."""
    from .android_services import manifest_identity, package_info, set_field
    info_kind = {'activity':'ActivityInfo','service':'ServiceInfo','receiver':'ActivityInfo'}[kind]
    component = Widget('Landroid/content/pm/'+info_kind+';')
    set_field(vm,component,'name',descriptor[1:-1].replace('/','.'))
    set_field(vm,component,'packageName',manifest_identity(vm)['package'])
    set_field(vm,component,'applicationInfo',package_info(vm,'ApplicationInfo'))
    set_field(vm,component,'enabled',1)
    set_field(vm,component,'exported',1)
    info = Widget('Landroid/content/pm/ResolveInfo;')
    set_field(vm,info,'serviceInfo' if kind=='service' else 'activityInfo',component)
    return info


def query(vm, name, intent, flags=0):
    """queryIntentActivities, queryIntentServices and queryBroadcastReceivers: a List of ResolveInfo."""
    kind = {'queryIntentActivities':'activity','queryIntentServices':'service','queryBroadcastReceivers':'receiver'}[name]
    if not isinstance(intent,Widget):
        return []
    target = intent.fields.get('target')
    if target:
        found = [target] if (target,'<init>','V',()) in vm.code or (target,'onCreate') in vm.names else []
    else:
        default_only = kind=='activity' and bool(flags&MATCH_DEFAULT_ONLY)
        found = []
        for entry in filters(vm):
            if entry[0]==kind and entry[1] not in found and matches(intent,entry,default_only):
                found.append(entry[1])
    return [resolve_info(vm,kind,descriptor) for descriptor in found]


def resolve_activity(vm, intent, flags=0):
    """PackageManager.resolveActivity: the activity startActivity would open, or null."""
    found = query(vm,'queryIntentActivities',intent,flags|MATCH_DEFAULT_ONLY)
    return found[0] if found else 0
