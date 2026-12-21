"""AdapterView rows and taps: ListView and GridView, including the lists of ListActivity and ListFragment.

Rows come from the adapter: a guest adapter's getView, or the text of a platform ArrayAdapter's items.
A tap on a row calls the list's OnItemClickListener, or else onListItemClick of the ListActivity or
ListFragment that owns the list, with the row's position and the adapter's item ID.
"""
from .native import Widget
from .android_dispatch import override

ROW_LIMIT = 32
LIST_ID = 0x0102000a   # android.R.id.list
EMPTY_ID = 0x01020004  # android.R.id.empty
ITEM_CLICK = ('Landroid/widget/AdapterView;','Landroid/view/View;','I','J')
LIST_CLICK = ('Landroid/widget/ListView;','Landroid/view/View;','I','J')
LIST_FRAGMENTS = ('Landroid/app/ListFragment;','Landroidx/fragment/app/ListFragment;',
                  'Landroid/support/v4/app/ListFragment;')
GROUP_CLICK = ('Landroid/widget/ExpandableListView;','Landroid/view/View;','I','J')
CHILD_CLICK = ('Landroid/widget/ExpandableListView;','Landroid/view/View;','I','I','J')
EXPANDABLE_CALLS = {'expandGroup','collapseGroup','isGroupExpanded','setOnGroupClickListener','setOnChildClickListener',
                    'setOnGroupExpandListener','setOnGroupCollapseListener','getExpandableListAdapter'}
NAMES = EXPANDABLE_CALLS|{'filter','setOnItemClickListener','getOnItemClickListener','performItemClick','getItemAtPosition',
         'getItemIdAtPosition','getCount','getListView','setListAdapter','getListAdapter','setListShown',
         'setListShownNoAnimation','setEmptyText','setSelection','getSelectedItemPosition','getSelectedItemId'}
FRAGMENT_CALLS = {'getListView','setListAdapter','getListAdapter','setListShown','setListShownNoAnimation',
                  'setEmptyText','setSelection','getSelectedItemPosition','getSelectedItemId'}


def count(vm, adapter, depth):
    from . import android_cursors
    if android_cursors.is_cursor_adapter(vm,adapter) and vm.find_method(adapter.kind,'getCount') is None:
        return android_cursors.count(vm,adapter,depth)
    items = adapter.fields.get('items')
    fallback = len(items.children) if isinstance(items,Widget) else 0
    return override(vm,adapter,'getCount','I',(),[],depth,fallback)


def item_id(vm, adapter, position, depth):
    from . import android_cursors
    if android_cursors.is_cursor_adapter(vm,adapter) and vm.find_method(adapter.kind,'getItemId') is None:
        return android_cursors.item_id(vm,adapter,position,depth)
    return override(vm,adapter,'getItemId','J',('I',),[position],depth,position)


def label(vm, value, depth):
    """String.valueOf(item), as ArrayAdapter shows it."""
    from .java import array_value
    value = array_value(value) if isinstance(value,Widget) else value
    if isinstance(value,str):
        return value
    if isinstance(value,Widget):
        text = override(vm,value,'toString','Ljava/lang/String;',(),[],depth,None)
        return text if isinstance(text,str) else value.text or ''
    return repr(value) if isinstance(value,float) else 'null' if value is None else str(value)


def mark(row, view, position):
    """Make a row tappable: its first text leaf without a handler of its own carries the row."""
    pending = [row]
    for _ in range(256):
        if not pending:
            break
        leaf = pending.pop(0)
        if leaf.children:
            pending[:0] = leaf.children
        elif not leaf.handler and (leaf.text or leaf.identifier):
            leaf.handler = True
            leaf.fields['listRow'] = view,position,row
            return
    if not row.handler:
        row.handler = True
        row.fields['listRow'] = view,position,row


def expandable_rows(vm, view, depth):
    """Group rows, each followed by its children when expanded, from a guest ExpandableListAdapter."""
    adapter = view.fields['adapter']
    expanded = view.fields.setdefault('expanded',set())
    groups = min(ROW_LIMIT,override(vm,adapter,'getGroupCount','I',(),[],depth,0))
    out = []
    for group in range(groups):
        row = override(vm,adapter,'getGroupView','Landroid/view/View;',('I','Z','Landroid/view/View;',
                       'Landroid/view/ViewGroup;'),[group,int(group in expanded),0,view],depth,None)
        if isinstance(row,Widget):
            mark(row,view,(group,None))
            out.append(row)
        if group not in expanded:
            continue
        children = min(ROW_LIMIT,override(vm,adapter,'getChildrenCount','I',('I',),[group],depth,0))
        for child in range(children):
            row = override(vm,adapter,'getChildView','Landroid/view/View;',('I','I','Z','Landroid/view/View;',
                           'Landroid/view/ViewGroup;'),[group,child,int(child==children-1),0,view],depth,None)
            if isinstance(row,Widget):
                mark(row,view,(group,child))
                out.append(row)
        if len(out)>=2*ROW_LIMIT:
            break
    return out


def toggle(vm, view, group, expand, depth):
    expanded = view.fields.setdefault('expanded',set())
    if expand==(group in expanded):
        return 0
    (expanded.add if expand else expanded.discard)(group)
    listener = view.fields.get('groupExpand' if expand else 'groupCollapse')
    if isinstance(listener,Widget):
        override(vm,listener,'onGroupExpand' if expand else 'onGroupCollapse','V',('I',),[group],depth)
    return 1


def expandable_tap(vm, view, place, row):
    adapter = view.fields.get('adapter')
    group,child = place
    if child is None:
        ident = override(vm,adapter,'getGroupId','J',('I',),[group],0,group)
        listener = view.fields.get('groupClick')
        if isinstance(listener,Widget) and override(vm,listener,'onGroupClick','Z',GROUP_CLICK,
                                                    [view,row,group,ident,0],0,0):
            return None  # The listener handled the click.
        toggle(vm,view,group,group not in view.fields.get('expanded',set()),0)
        return None
    ident = override(vm,adapter,'getChildId','J',('I','I'),[group,child],0,child)
    listener = view.fields.get('childClick')
    if isinstance(listener,Widget):
        override(vm,listener,'onChildClick','Z',CHILD_CLICK,[view,row,group,child,ident,0],0,0)
    return None


def expandable_call(vm, view, name, args, depth):
    if name in ('expandGroup','collapseGroup'):
        return toggle(vm,view,args[1],name=='expandGroup',depth)
    if name=='isGroupExpanded':
        return int(args[1] in view.fields.get('expanded',set()))
    if name=='getExpandableListAdapter':
        return view.fields.get('adapter',0)
    keys = {'setOnGroupClickListener':'groupClick','setOnChildClickListener':'childClick',
            'setOnGroupExpandListener':'groupExpand','setOnGroupCollapseListener':'groupCollapse'}
    view.fields[keys[name]] = args[1]
    return None


def tappable(vm, view):
    owner = view.fields.get('listOwner')
    return bool(view.fields.get('itemClick')) or isinstance(owner,Widget) and owner.kind in vm.parents


def rows(vm, view, depth=0):
    """The first rows of a list as views, the way the adapter would draw them."""
    adapter = view.fields.get('adapter')
    if not isinstance(adapter,Widget):
        return []
    if view.kind=='ExpandableListView' and vm.find_method(adapter.kind,'getGroupView') is not None:
        return expandable_rows(vm,view,depth)
    total = min(ROW_LIMIT,count(vm,adapter,depth))
    getter = vm.find_method(adapter.kind,'getView')
    items = adapter.fields.get('items')
    out = []
    from . import android_cursors
    cursor_rows = getter is None and android_cursors.is_cursor_adapter(vm,adapter)
    for position in range(total):
        if cursor_rows:
            row = android_cursors.get_view(vm,adapter,position,0,view,depth)
        elif getter is not None:
            row = vm.execute(getter,[adapter,position,0,view],depth+1)
        elif isinstance(items,Widget) and position<len(items.children):
            row = Widget('TextView',text=label(vm,items.children[position],depth))
        else:
            break
        if not isinstance(row,Widget):
            continue
        if (getter is not None or cursor_rows) and row.handler and row.children:
            row.children[0].handler = row.handler  # A row's own click listener, as the old projection kept it.
        elif tappable(vm,view):
            mark(row,view,position)
        out.append(row)
    return out


def tap(vm, view):
    """A tap on a list row: AdapterView.performItemClick."""
    listing,position,row = view.fields['listRow']
    if isinstance(position,tuple):
        return expandable_tap(vm,listing,position,row)
    adapter = listing.fields.get('adapter')
    ident = item_id(vm,adapter,position,0) if isinstance(adapter,Widget) else position
    listener = listing.fields.get('itemClick')
    if isinstance(listener,Widget):
        return override(vm,listener,'onItemClick','V',ITEM_CLICK,[listing,row,position,ident,0],0)
    owner = listing.fields.get('listOwner')
    if isinstance(owner,Widget):
        return override(vm,owner,'onListItemClick','V',LIST_CLICK,[listing,row,position,ident,0],0)
    return None


def list_view(vm, fragment):
    """The ListView a ListFragment shows by default, inside its own container."""
    listing = fragment.fields.get('listView')
    if listing is None:
        listing = Widget('ListView',fields={'listOwner':fragment})
        listing.tag = LIST_ID
        empty = Widget('TextView')
        empty.tag = EMPTY_ID
        empty.visible = False
        fragment.fields.update(listView=listing,emptyView=empty,
                               listRoot=Widget('FrameLayout',children=[listing,empty]))
    return listing


def adopt(vm, fragment, view):
    """ListFragment's view: the app's own layout with its android.R.id.list, or the platform default."""
    if isinstance(view,Widget):
        pending = [view]
        for _ in range(4096):
            if not pending:
                break
            found = pending.pop()
            if found.tag==LIST_ID:
                found.fields.setdefault('listOwner',fragment)
                previous = fragment.fields.get('listView')
                if isinstance(previous,Widget) and 'adapter' in previous.fields:
                    found.fields.setdefault('adapter',previous.fields['adapter'])
                    found.fields.setdefault('items',previous.fields['items'])
                fragment.fields['listView'] = found
                return view
            pending.extend(found.children)
        return view
    list_view(vm,fragment)
    return fragment.fields['listRoot']


def is_list_fragment(vm, kind):
    return any(vm.is_kind(kind,base) for base in LIST_FRAGMENTS)


def fragment_call(vm, fragment, name, args):
    listing = list_view(vm,fragment)
    if name=='getListView':
        return listing
    if name=='setListAdapter':
        listing.fields['adapter'] = args[1]
        listing.fields['items'] = args[1].fields.get('items',args[1]) if args[1] else Widget('ListView')
        return None
    if name=='getListAdapter':
        return listing.fields.get('adapter',0)
    if name in ('setListShown','setListShownNoAnimation'):
        listing.visible = bool(args[1])
        return None
    if name=='setEmptyText':
        fragment.fields['emptyView'].text = args[1] if isinstance(args[1],str) else ''
        return None
    if name=='setSelection':
        listing.fields['selection'] = args[1]
        return None
    if name=='getSelectedItemPosition':
        return listing.fields.get('selection',-1)
    if name=='getSelectedItemId':
        return listing.fields.get('selection',-1)
    return NotImplemented


def run_filter(vm, rule, constraint, listener, depth):
    """Filter.filter: performFiltering, then publishResults on the main thread, then the listener."""
    results = override(vm,rule,'performFiltering','Landroid/widget/Filter$FilterResults;',
                       ('Ljava/lang/CharSequence;',),[constraint],depth,0)
    override(vm,rule,'publishResults','V',('Ljava/lang/CharSequence;','Landroid/widget/Filter$FilterResults;'),
             [constraint,results],depth)
    if isinstance(listener,Widget):
        total = results.fields.get(('Landroid/widget/Filter$FilterResults;','count','I'),0) if isinstance(
            results,Widget) else 0
        override(vm,listener,'onFilterComplete','V',('I',),[total],depth)


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if not isinstance(obj,Widget):
        return NotImplemented
    if name=='filter' and vm.is_kind(obj.kind,'Landroid/widget/Filter;'):
        listener = args[2] if len(args)>2 else 0
        if getattr(vm,'launching',0):
            vm.after_launch.append(lambda: run_filter(vm,obj,args[1],listener,depth))
        else:
            run_filter(vm,obj,args[1],listener,depth)  # Filtering runs off the main thread on a phone.
        return None
    if name in FRAGMENT_CALLS and is_list_fragment(vm,obj.kind):
        return fragment_call(vm,obj,name,args)
    if name in EXPANDABLE_CALLS and obj.kind=='ExpandableListView':
        return expandable_call(vm,obj,name,args,depth)
    if name=='setOnItemClickListener':
        obj.fields['itemClick'] = args[1]
        return None
    if name=='getOnItemClickListener':
        return obj.fields.get('itemClick',0)
    if name=='performItemClick' and len(args)==5:
        listener = obj.fields.get('itemClick')
        if isinstance(listener,Widget):
            override(vm,listener,'onItemClick','V',ITEM_CLICK,[obj,args[1],args[2],args[3],0],depth)
            return 1
        return 0
    if name=='getItemAtPosition' and isinstance(obj.fields.get('adapter'),Widget):
        adapter = obj.fields['adapter']
        from .java import array_value
        items = adapter.fields.get('items')
        fallback = array_value(items.children[args[1]]) if isinstance(items,Widget) and 0<=args[1]<len(
            items.children) else 0
        return override(vm,adapter,'getItem','Ljava/lang/Object;',('I',),[args[1]],depth,fallback)
    if name=='getItemIdAtPosition' and isinstance(obj.fields.get('adapter'),Widget):
        return item_id(vm,obj.fields['adapter'],args[1],depth)
    if name=='getCount' and obj.kind in ('ListView','GridView') and isinstance(obj.fields.get('adapter'),Widget):
        return count(vm,obj.fields['adapter'],depth)
    return NotImplemented
