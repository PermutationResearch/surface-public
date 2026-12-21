"""Default preference XML and single-content PreferenceFragment transactions."""
from struct import unpack_from

from . import resources
from .native import Widget, signed


PREFIX = 'Landroid/preference/'
FRAGMENT = PREFIX+'PreferenceFragment;'
ATTRS = {'key','title','summary','defaultValue','enabled','selectable','persistent',
         'summaryOn','summaryOff','entries','entryValues','dependency','action','data'}
TOGGLES = {'CheckBoxPreference','SwitchPreference'}


def _store(vm):
    return vm.preferences.setdefault(None,Widget('SharedPreferences'))


def _read(vm,key,store):
    table = vm.read('resources.arsc')
    xml = vm.read(resources.resource(table,key))
    kind,header,doc = next(resources.chunks(memoryview(xml)))
    if kind!=3:
        raise ValueError('Expected preference XML')
    wrapper = Widget('View')
    stack = [wrapper]
    count = 0
    for kind,h,node in resources.chunks(doc,header):
        if kind==1:
            string = resources.strings(node)
        elif kind==0x102:
            tag,start,stride,n = unpack_from('<IHHH',node,h+4)
            tag = string(tag)
            count += 1
            if count>192 or n>128 or len(stack)>32 or stride<20:
                raise ValueError('Oversized Android preference XML')
            attrs = {}
            for i in range(n):
                index,dtype,value = unpack_from('<I7xBI',node,h+start+i*stride+4)
                name = string(index)
                if name not in ATTRS:
                    continue
                if dtype==1:
                    value = resources.resource(table,value) if value else ''
                elif dtype==3:
                    value = string(value)
                elif dtype==16:
                    value = signed(value)
                elif dtype==18:
                    value = int(bool(value))
                attrs[name] = value
            if tag=='intent':
                stack[-1].fields['intent'] = Widget('Intent',fields=attrs)
                stack.append(stack[-1])
                continue
            cls = ('L'+tag.replace('.','/') if '.' in tag else PREFIX+tag)+';'
            short = tag.rsplit('.',1)[-1]
            pref = Widget(cls,fields=attrs)
            attrs['type'] = short
            if 'defaultValue' in attrs:
                value = attrs['defaultValue']
                if short in ('ListPreference','EditTextPreference'):
                    value = str(value)
                attrs['defaultValue'] = value
                if attrs.get('key') and attrs.get('persistent',1):
                    store.fields.setdefault(attrs['key'],value)
            stack[-1].children.append(pref)
            stack.append(pref)
        elif kind==0x103:
            if len(stack)==1:
                raise ValueError('Unbalanced preference XML')
            stack.pop()
    if len(stack)!=1 or len(wrapper.children)!=1 or wrapper.children[0].kind!=PREFIX+'PreferenceScreen;':
        raise ValueError('Invalid preference screen')
    return wrapper.children[0]


def _all(pref):
    pending = [pref]
    seen = set()
    while pending:
        current = pending.pop()
        if current in seen or len(seen)>=192:
            raise ValueError('Invalid Android preference tree')
        seen.add(current)
        yield current
        pending.extend(reversed(current.children))


def _value(vm,pref):
    fields = pref.fields
    if fields.get('persistent',1):
        return _store(vm).fields.get(fields.get('key'),fields.get('defaultValue',0))
    return fields.get('defaultValue',0)


def _entry(vm,pref):
    values = pref.fields.get('entryValues',[])
    entries = pref.fields.get('entries',[])
    value = _value(vm,pref)
    if value in values and values.index(value)<len(entries):
        return entries[values.index(value)]
    return 0


def _views(vm,screen):
    views = []
    store = _store(vm).fields
    pending = list(reversed(screen.children))
    seen = set()
    while pending:
        pref = pending.pop()
        if pref in seen or len(seen)>=192:
            raise ValueError('Invalid Android preference group')
        seen.add(pref)
        if pref.fields['type']!='PreferenceScreen':
            pending.extend(reversed(pref.children))
        fields = pref.fields
        kind = fields['type']
        title = fields.get('title','')
        summary = fields.get('summary','')
        active = fields.get('enabled',1) and fields.get('selectable',1)
        if fields.get('dependency'):
            active = active and store.get(fields['dependency'],0)
        view = Widget('TextView',title,fields={'preferenceTap':pref})
        if kind in TOGGLES:
            checked = int(bool(_value(vm,pref)))
            view.fields['checked'] = checked
            summary = fields.get('summaryOn' if checked else 'summaryOff',summary)
        if kind=='ListPreference':
            summary = summary.replace('%s',_entry(vm,pref) or '')
        if active and (kind in TOGGLES or kind=='ListPreference' or fields.get('listener')
                       or (kind=='PreferenceScreen' and pref.children)):
            view.handler = True
        if title:
            views.append(view)
        if summary:
            views.append(Widget('TextView',summary))
    return views


def _render(vm):
    if 'prefScreen' not in vm.activity.fields:
        return  # A screen built in code renders once it is attached.
    vm.custom_ui = True
    vm.root = Widget('View',children=_views(vm,vm.activity.fields['prefScreen']))
    if vm.dialog and vm.dialog.kind=='PreferenceScreen':
        vm.dialog.children = _views(vm,vm.dialog.fields['group'])


def tap(vm,view):
    pref = view.fields['preferenceTap']
    fields = pref.fields
    if 'choice' in view.fields:
        vm.dialog = vm.dialog.fields['parent']
        value = view.fields['choice']
    elif fields['type']=='PreferenceScreen' and pref.children:
        vm.dialog = Widget('PreferenceScreen',children=_views(vm,pref),
                           fields={'setTitle':fields.get('title',''),'group':pref})
        vm.back = vm.back_stack
        return
    elif fields['type'] in TOGGLES:
        value = int(not _value(vm,pref))
    elif fields['type']=='ListPreference':
        entries,values = fields.get('entries',[]),fields.get('entryValues',[])
        if not entries or len(entries)!=len(values) or len(entries)>256:
            raise ValueError('Invalid Android list preference entries')
        vm.dialog = Widget('PreferenceDialog',fields={'setTitle':fields.get('title',''),'parent':vm.dialog},
            children=[Widget('Button',label,handler=True,fields={'preferenceTap':pref,'choice':choice})
                      for label,choice in zip(entries,values)])
        vm.back = vm.back_stack
        return
    else:
        listener = fields['listener']
        key = listener.kind,'onPreferenceClick','Z',(PREFIX+'Preference;',)
        vm.invoke(key,[listener,pref],0,virtual=True)
        return
    if fields.get('persistent',1) and fields.get('key'):
        store = _store(vm)
        if store.fields.get(fields['key'])!=value:
            store.fields[fields['key']] = value
            for listener in tuple(store.fields.get(('listeners',),())):
                key = listener.kind,'onSharedPreferenceChanged','V',('Landroid/content/SharedPreferences;','Ljava/lang/String;')
                vm.invoke(key,[listener,store,fields['key']],0,virtual=True)
    else:
        fields['defaultValue'] = value
    _render(vm)


def _rows(screen):
    """The screen's list rows in order: each category, then its preferences; a sub-screen is one row."""
    rows = []
    for pref in screen.children:
        rows.append(pref)
        if pref.fields.get('type')=='PreferenceCategory':
            rows.extend(_rows(pref))
        if len(rows)>256:
            raise ValueError('Invalid Android preference group')
    return rows


def item_click(vm,screen,position):
    """PreferenceScreen.onItemClick: click the preference in that row, as a tap on it would."""
    rows = _rows(screen)
    if not 0<=position<len(rows):
        return None  # The platform ignores a row outside the adapter.
    pref = rows[position]
    fields = pref.fields
    if not (fields.get('enabled',1) and fields.get('selectable',1)):
        return None
    if (fields.get('type') in TOGGLES or fields.get('type')=='ListPreference' or fields.get('listener')
            or fields.get('type')=='PreferenceScreen' and pref.children):
        tap(vm,Widget('TextView',fields.get('title',''),fields={'preferenceTap':pref}))
    return None


def _commit(vm,transaction,depth):
    fragment = transaction.fields['fragment']
    if not vm.is_kind(fragment.kind,FRAGMENT):
        raise ValueError('Unsupported Android fragment '+fragment.kind)
    vm.activity.fields['fragment'] = fragment
    for name in ('onCreate','onActivityCreated','onStart','onResume'):
        params = ('Landroid/os/Bundle;',) if name in ('onCreate','onActivityCreated') else ()
        key = fragment.kind,name,'V',params
        if key in vm.code:
            vm.execute(key,[fragment,0] if params else [fragment],depth+1)
    return -1


def invoke(vm,owner,name,args,depth):
    obj = args[0] if args else None
    if owner=='Landroid/content/SharedPreferences;' and name=='unregisterOnSharedPreferenceChangeListener':
        obj.fields.get(('listeners',),set()).discard(args[1])
        return
    if name=='getFragmentManager' and obj is getattr(vm,'activity',None):
        return obj.fields.setdefault('fragmentManager',Widget('FragmentManager'))
    if owner=='Landroid/app/FragmentManager;' and name=='findFragmentByTag':
        fragment = vm.activity.fields.get('fragment')
        return fragment if fragment and fragment.fields.get('tag')==args[1] else 0
    if owner=='Landroid/app/FragmentManager;' and name=='beginTransaction':
        return Widget('FragmentTransaction')
    if owner=='Landroid/app/FragmentTransaction;':
        if name=='replace' and vm.is_kind(args[2].kind,FRAGMENT):
            obj.fields['fragment'] = args[2]
            return obj
        if name=='commit' and 'fragment' in obj.fields:
            return _commit(vm,obj,depth)
    if owner in (FRAGMENT,'Landroid/app/Fragment;') and name in ('onCreate','onActivityCreated','onStart','onResume'):
        return
    if name in ('getActivity','getContext','getView') and isinstance(obj,Widget) and vm.is_kind(obj.kind,FRAGMENT):
        if name=='getView':
            return vm.root if 'prefScreen' in vm.activity.fields else 0
        return vm.activity
    if owner==PREFIX+'PreferenceManager;' and name=='setDefaultValues':
        store = _store(vm) if len(args)==3 else vm.preferences.setdefault(args[1],Widget('SharedPreferences'))
        _read(vm,args[-2],store)
        return
    if name=='addPreferencesFromResource':
        vm.activity.fields['prefScreen'] = _read(vm,args[1],_store(vm))
        _render(vm)
        return
    if name=='findPreference':
        screen = vm.activity.fields.get('prefScreen')
        if not screen:
            return 0
        return next((p for p in _all(screen) if p.fields.get('key')==args[1]),0)
    if name=='getPreferenceScreen':
        return vm.activity.fields.get('prefScreen',0)
    if not owner.startswith(PREFIX) or not isinstance(obj,Widget):
        return NotImplemented
    if name=='<init>' and (owner.endswith('Preference;') or owner in (PREFIX+'PreferenceCategory;',PREFIX+'PreferenceScreen;')):
        obj.fields['type'] = owner[len(PREFIX):-1]
        return
    if name=='getSharedPreferences':
        return _store(vm)
    if name=='getEntry':
        return _entry(vm,obj)
    if name in ('getTitle','getSummary','getKey'):
        return obj.fields.get(name[3:].lower(),0)
    if name=='onItemClick' and obj.fields.get('type')=='PreferenceScreen':
        return item_click(vm,obj,args[3])
    if name=='getPreferenceCount':
        return len(obj.children)
    if name=='getPreference':
        return obj.children[args[1]]
    if name=='removeAll':
        obj.children.clear()
        _render(vm)
        return
    if name=='addPreference':
        if args[1] in obj.children:
            return 1
        if len(obj.children)>=192:
            raise ValueError('Android preference group full')
        obj.children.append(args[1])
        obj.children.sort(key=lambda item:item.fields.get('order',0x7fffffff))
        _render(vm)
        return 1
    if name=='removePreference':
        if args[1] not in obj.children:
            return 0
        obj.children.remove(args[1])
        _render(vm)
        return 1
    updates = {'setKey':'key','setOrder':'order','setDefaultValue':'defaultValue',
               'setDialogLayoutResource':'dialogLayout','setDialogTitle':'dialogTitle',
               'setTitle':'title','setSummary':'summary','setEntries':'entries','setEntryValues':'entryValues',
               'setOnPreferenceClickListener':'listener','setIntent':'intent'}
    if name in updates:
        value = args[1]
        if name in ('setTitle','setSummary','setEntries','setEntryValues'):
            value = vm.text(value) if isinstance(value,int) else value
        obj.fields[updates[name]] = value
        if 'prefScreen' in vm.activity.fields:
            _render(vm)
        return
    return NotImplemented
