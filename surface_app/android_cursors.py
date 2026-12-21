"""The platform's CursorAdapter, ResourceCursorAdapter and SimpleCursorAdapter, as android.widget defines them.

A guest subclass supplies newView and bindView; the platform part keeps the cursor, counts its rows, moves it
to a row before binding, and reads row ids from its _id column.
"""
from .native import Widget

CURSOR_ADAPTER = 'Landroid/widget/CursorAdapter;'
RESOURCE = 'Landroid/widget/ResourceCursorAdapter;'
SIMPLE = 'Landroid/widget/SimpleCursorAdapter;'
OWNERS = {CURSOR_ADAPTER,RESOURCE,SIMPLE}
CURSOR = 'Landroid/database/Cursor;'
CONTEXT = 'Landroid/content/Context;'
VIEW_GROUP = 'Landroid/view/ViewGroup;'
VIEW = 'Landroid/view/View;'


def is_cursor_adapter(vm, adapter):
    return isinstance(adapter,Widget) and any(adapter.kind==o or vm.is_kind(adapter.kind,o) for o in OWNERS)


def cursor_call(vm, cursor, name, result, params, values, depth):
    return vm.invoke((CURSOR,name,result,params),[cursor,*values],depth+1,virtual=True)


def valid(adapter):
    return isinstance(adapter.fields.get('cursor'),Widget)  # mDataValid: the adapter holds a cursor.


def count(vm, adapter, depth):
    if not valid(adapter):
        return 0
    return cursor_call(vm,adapter.fields['cursor'],'getCount','I',(),[],depth)


def move(vm, adapter, position, depth):
    from .dalvik import GuestException
    if not valid(adapter):
        raise GuestException('Ljava/lang/IllegalStateException;','this should only be called when the cursor is valid')
    if not cursor_call(vm,adapter.fields['cursor'],'moveToPosition','Z',('I',),[position],depth):
        raise GuestException('Ljava/lang/IllegalStateException;',f"couldn't move cursor to position {position}")
    return adapter.fields['cursor']


def item_id(vm, adapter, position, depth):
    if not valid(adapter):
        return 0
    cursor = adapter.fields['cursor']
    if not cursor_call(vm,cursor,'moveToPosition','Z',('I',),[position],depth):
        return 0
    column = cursor_call(vm,cursor,'getColumnIndex','I',('Ljava/lang/String;',),['_id'],depth)
    return cursor_call(vm,cursor,'getLong','J',('I',),[column],depth) if column>=0 else 0


def new_view(vm, adapter, cursor, parent, depth, drop_down=False):
    """newView, through the guest's override when it has one."""
    name = 'newDropDownView' if drop_down else 'newView'
    return vm.invoke((adapter.kind,name,VIEW,(CONTEXT,CURSOR,VIEW_GROUP)),
                     [adapter,adapter.fields.get('context',vm.activity),cursor,parent],depth+1,virtual=True)


def get_view(vm, adapter, position, convert, parent, depth, drop_down=False):
    cursor = move(vm,adapter,position,depth)
    view = convert if isinstance(convert,Widget) else new_view(vm,adapter,cursor,parent,depth,drop_down)
    vm.invoke((adapter.kind,'bindView','V',(VIEW,CONTEXT,CURSOR)),
              [adapter,view,adapter.fields.get('context',vm.activity),cursor],depth+1,virtual=True)
    return view


def swap(vm, adapter, cursor):
    """swapCursor: the old cursor, or null when the same cursor is given again."""
    old = adapter.fields.get('cursor',0)
    if cursor is old:
        return 0
    adapter.fields['cursor'] = cursor if isinstance(cursor,Widget) else 0
    return old


def simple_bind(vm, adapter, view, cursor, depth):
    """SimpleCursorAdapter.bindView: each 'from' column's text into the matching 'to' view."""
    from .android_dispatch import override
    columns = adapter.fields.get('from') or []
    targets = adapter.fields.get('to') or []
    for column,target in zip(columns,targets):
        child = vm.invoke((VIEW,'findViewById',VIEW,('I',)),[view,target],depth+1,virtual=True)
        if not isinstance(child,Widget):
            continue
        index = cursor_call(vm,cursor,'getColumnIndexOrThrow','I',('Ljava/lang/String;',),[column],depth)
        text = cursor_call(vm,cursor,'getString','Ljava/lang/String;',('I',),[index],depth)
        text = '' if text in (0,None) else text
        binder = adapter.fields.get('binder')
        if isinstance(binder,Widget) and override(vm,binder,'setViewValue','Z',(VIEW,CURSOR,'I'),[child,cursor,index],depth,0):
            continue
        if child.kind in ('ImageView','ImageButton') or vm.is_kind(child.kind,'Landroid/widget/ImageView;'):
            try:
                vm.invoke(('Landroid/widget/ImageView;','setImageResource','V',('I',)),[child,int(text)],depth+1,virtual=True)
            except ValueError:
                vm.invoke(('Landroid/widget/ImageView;','setImageURI','V',('Landroid/net/Uri;',)),
                          [child,Widget('Uri',text)],depth+1,virtual=True)
        else:
            vm.invoke(('Landroid/widget/TextView;','setText','V',('Ljava/lang/CharSequence;',)),[child,text],depth+1,virtual=True)


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if not isinstance(obj,Widget):
        return NotImplemented
    state = obj.fields
    if name=='<init>':
        values = list(args[1:])
        state['context'] = values[0]
        if owner==CURSOR_ADAPTER:
            cursor = values[1] if len(values)>1 else 0
            flags = values[2] if len(values)>2 else 1  # (Context, Cursor) requeries automatically.
        elif owner==RESOURCE:
            state['layout'] = state['dropDownLayout'] = values[1]
            cursor = values[2] if len(values)>2 else 0
            flags = values[3] if len(values)>3 else 1
        else:
            state['layout'] = state['dropDownLayout'] = values[1]
            cursor = values[2]
            state['from'],state['to'] = list(values[3] or []),list(values[4] or [])
            flags = values[5] if len(values)>5 else 1
        state['flags'] = flags
        state['cursor'] = cursor if isinstance(cursor,Widget) else 0
        return None
    if name=='swapCursor':
        return swap(vm,obj,args[1])
    if name=='changeCursor':
        old = swap(vm,obj,args[1])
        if isinstance(old,Widget):
            cursor_call(vm,old,'close','V',(),[],depth)
        return None
    if name=='getCursor':
        return state.get('cursor',0)
    if name=='getCount':
        return count(vm,obj,depth)
    if name=='getItem':
        if not valid(obj):
            return 0
        cursor_call(vm,state['cursor'],'moveToPosition','Z',('I',),[args[1]],depth)
        return state['cursor']
    if name=='getItemId':
        return item_id(vm,obj,args[1],depth)
    if name=='hasStableIds':
        return 1
    if name in ('getView','getDropDownView'):
        return get_view(vm,obj,args[1],args[2],args[3],depth,name=='getDropDownView')
    if name in ('newView','newDropDownView') and 'layout' in state:
        layout = state['dropDownLayout' if name=='newDropDownView' else 'layout']
        return vm.inflate(layout,depth)
    if name=='newDropDownView':
        return new_view(vm,obj,args[2],args[3],depth)
    if name=='bindView' and (owner==SIMPLE or vm.is_kind(obj.kind,SIMPLE)):
        return simple_bind(vm,obj,args[1],args[3],depth)
    if name in ('setDropDownViewResource','setViewResource'):
        state['dropDownLayout' if name=='setDropDownViewResource' else 'layout'] = args[1]
        return None
    if name=='setViewBinder':
        state['binder'] = args[1]
        return None
    if name=='convertToString':
        cursor = args[1]
        return 'null' if cursor in (0,None) else cursor_call(vm,cursor,'toString','Ljava/lang/String;',(),[],depth)
    if name in ('setFilterQueryProvider','getFilterQueryProvider'):
        return None if name.startswith('set') else 0
    return NotImplemented
