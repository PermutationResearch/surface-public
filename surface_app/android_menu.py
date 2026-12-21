"""Activity options menus: built through the app's onCreateOptionsMenu, shown as action-bar buttons.

Items the app marks showAsAction appear in the bar. The rest sit behind an overflow
button that opens them as a list, as on a phone.
"""
from .native import Widget

MENU = 'Landroid/view/Menu;'
ITEM = 'Landroid/view/MenuItem;'
POPUP = 'Landroid/widget/PopupMenu;'
OWNERS = {MENU,ITEM,POPUP,'Landroid/view/SubMenu;','Landroid/view/ContextMenu;','Landroid/view/MenuInflater;',
          'Landroid/support/v4/internal/view/SupportMenu;','Landroidx/core/internal/view/SupportMenu;'}
BASE = {'onCreateOptionsMenu':1,'onPrepareOptionsMenu':1,'onOptionsItemSelected':0,'onContextItemSelected':0,
        'onMenuItemSelected':0,'onMenuOpened':1,'onOptionsMenuClosed':None,'onCreateContextMenu':None,
        'onContextMenuClosed':None,'onPanelClosed':None,'closeOptionsMenu':None,'openOptionsMenu':None}
ENTRY = {'getMenuInflater','invalidateOptionsMenu','supportInvalidateOptionsMenu',*BASE}
ITEM_LIMIT = 64
SHOW_ALWAYS, SHOW_IF_ROOM = 2, 1
OVERFLOW = '⋮'


def new_menu(kind=MENU):
    return Widget(kind,fields={'menu':True})


def text(vm, value):
    return vm.text(value) if value not in (None,) else ''


def add_item(menu, item_id=0, title='', order=0, group=0):
    if len(menu.children)>=ITEM_LIMIT:
        raise ValueError('Android menu exceeds item limit')
    item = Widget(ITEM,title,fields={'id':item_id,'visible':1,'enabled':1,'order':order,'group':group,
                                     'show':0,'checkable':0,'checked':0})
    menu.children.append(item)
    menu.children.sort(key=lambda entry:entry.fields['order'])
    return item


def build(vm, activity, depth):
    """Create the activity's options menu, as the platform does once the window first shows."""
    from .android_dispatch import override
    if activity.fields.get('finishing'):
        return
    menu = new_menu()
    activity.fields['menu'] = menu
    shown = override(vm,activity,'onCreateOptionsMenu','Z',(MENU,),[menu],depth,default=None)
    if shown is None:
        activity.fields.pop('menu',None)
        return
    if not shown:
        menu.children.clear()
        return
    override(vm,activity,'onPrepareOptionsMenu','Z',(MENU,),[menu],depth)


def flags(value):
    try:
        return int(value)
    except (TypeError,ValueError):
        return 0


def inflate(vm, resource, menu, depth=0):
    from .android_xml import START_TAG, END_TAG, events
    from .resources import resource as lookup
    path = lookup(vm.read('resources.arsc'),resource)
    if not isinstance(path,str):
        raise ValueError('Expected an Android menu resource')
    stack = [menu]
    group = {}
    last = None
    for event, tag, attributes, _ in events(vm.read(path)):
        values = {name:(dtype,value,raw) for name,dtype,value,raw in attributes}
        def get(name, default=0):
            if name not in values:
                return default
            dtype,value,raw = values[name]
            return value if raw is None or dtype in (1,0x10,0x11,0x12) else raw
        if event==START_TAG and tag=='group':
            group = {'id':get('id'),'visible':get('visible',1),'enabled':get('enabled',1)}
        elif event==END_TAG and tag=='group':
            group = {}
        elif event==START_TAG and tag=='item':
            title = get('title','')
            item = add_item(stack[-1],get('id'),text(vm,title) if title else '',get('orderInCategory',0),group.get('id',0))
            item.fields.update(visible=int(bool(get('visible',group.get('visible',1)))),
                               enabled=int(bool(get('enabled',group.get('enabled',1)))),
                               checkable=int(bool(get('checkable',0))),checked=int(bool(get('checked',0))),
                               show=flags(get('showAsAction',0)))
            icon = get('icon',0)
            if icon and isinstance(icon,int):
                item.fields['icon'] = Widget('Drawable',fields={'resource':icon})
            layout = get('actionLayout',0)
            widget = get('actionViewClass','')
            if layout and isinstance(layout,int):
                item.fields['actionView'] = vm.inflate(layout,depth)
            elif isinstance(widget,str) and widget:
                from .android_compat import LAYOUT_TAGS
                kind = 'L'+widget.replace('.','/')+';'
                short = widget.removeprefix('android.widget.')
                if kind in vm.guest_owners:
                    # The app's own view class builds its children, as the platform's MenuInflater does.
                    view = Widget(kind)
                    vm.execute((kind,'<init>','V',('Landroid/content/Context;',)),[view,vm.activity],depth+1)
                    item.fields['actionView'] = view
                elif short in LAYOUT_TAGS:
                    item.fields['actionView'] = Widget(short)
                    if short=='SearchView':
                        from .android_search import build
                        build(item.fields['actionView'])
                else:
                    raise ValueError('Unsupported Android menu action view '+widget)
            last = item
        elif event==START_TAG and tag=='menu' and last is not None and len(stack)<4:
            sub = new_menu('Landroid/view/SubMenu;')
            sub.text = last.text
            last.fields['submenu'] = sub
            sub.fields['item'] = last
            stack.append(sub)
        elif event==END_TAG and tag=='menu' and len(stack)>1:
            stack.pop()
            last = None


def find(menu, item_id):
    for item in menu.children:
        if item.fields['id']==item_id:
            return item
        sub = item.fields.get('submenu')
        if sub is not None:
            found = find(sub,item_id)
            if found:
                return found
    return None


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if name in BASE and not owner.startswith(('Landroid/view/','Landroid/widget/')) and isinstance(obj,Widget):
        # The platform's own implementations: create the menu, do not consume a selection.
        if name=='openOptionsMenu' and vm.activity is obj:
            items = [item for item in obj.fields.get('menu',Widget(MENU)).children if item.fields['visible']]
            if items:
                list_dialog(vm,items)
        return BASE[name]
    if owner==POPUP and isinstance(obj,Widget):
        return popup_call(vm,obj,name,args,depth)
    if name=='getMenuInflater':
        return Widget('Landroid/view/MenuInflater;')
    if name=='inflate' and isinstance(obj,Widget) and obj.kind.endswith('MenuInflater;'):
        inflate(vm,args[1],args[2],depth)
        return
    if name in ('invalidateOptionsMenu','supportInvalidateOptionsMenu') and isinstance(obj,Widget) and 'menu' in obj.fields:
        if vm.activity is obj and not vm.__dict__.get('_menu_building'):
            vm._menu_building = True
            try:
                build(vm,obj,depth)
            finally:
                vm._menu_building = False
        return
    if not isinstance(obj,Widget) or not obj.fields.get('menu') and obj.kind!=ITEM:
        return NotImplemented
    if obj.fields.get('menu'):
        if name=='add':
            if len(args)==2:
                return add_item(obj,0,text(vm,args[1]))
            return add_item(obj,args[2],text(vm,args[4]),args[3],args[1])
        if name=='addSubMenu':
            title = args[1] if len(args)==2 else args[4]
            item = add_item(obj,0 if len(args)==2 else args[2],text(vm,title),0 if len(args)==2 else args[3])
            sub = new_menu('Landroid/view/SubMenu;')
            sub.text = item.text
            sub.fields['item'] = item
            item.fields['submenu'] = sub
            return sub
        if name=='findItem':
            return find(obj,args[1]) or 0
        if name=='getItem':
            if obj.kind=='Landroid/view/SubMenu;' and len(args)==1:
                return obj.fields['item']
            if not 0<=args[1]<len(obj.children):
                from .dalvik import GuestException
                raise GuestException('Ljava/lang/IndexOutOfBoundsException;','Index: '+str(args[1]))
            return obj.children[args[1]]
        if name=='size':
            return len(obj.children)
        if name=='hasVisibleItems':
            return int(any(item.fields['visible'] for item in obj.children))
        if name=='clear':
            obj.children.clear()
            return
        if name=='removeItem':
            obj.children[:] = [item for item in obj.children if item.fields['id']!=args[1]]
            return
        if name=='removeGroup':
            obj.children[:] = [item for item in obj.children if item.fields['group']!=args[1]]
            return
        if name in ('setGroupVisible','setGroupEnabled','setGroupCheckable'):
            field = {'setGroupVisible':'visible','setGroupEnabled':'enabled','setGroupCheckable':'checkable'}[name]
            for item in obj.children:
                if item.fields['group']==args[1]:
                    item.fields[field] = int(bool(args[2]))
            return
        if name in ('setHeaderTitle','setHeaderIcon','setQwertyMode','close','setGroupDividerEnabled',
                    'setIcon','setHeaderView','clearHeader'):
            if name=='setHeaderTitle':
                obj.text = text(vm,args[1])
            return obj if name.startswith('set') else None
        return NotImplemented
    fields = obj.fields
    simple = {'getItemId':'id','isVisible':'visible','isEnabled':'enabled','isChecked':'checked',
              'isCheckable':'checkable','getGroupId':'group','getOrder':'order'}
    if name in simple:
        return fields[simple[name]]
    setters = {'setVisible':'visible','setEnabled':'enabled','setChecked':'checked','setCheckable':'checkable',
               'setShowAsAction':'show','setShowAsActionFlags':'show'}
    if name in setters:
        fields[setters[name]] = int(args[1]) if setters[name]=='show' else int(bool(args[1]))
        return None if name=='setShowAsAction' else obj
    if name in ('getTitle','getTitleCondensed'):
        return obj.text
    if name in ('setTitle','setTitleCondensed'):
        obj.text = text(vm,args[1])
        return obj
    if name=='setOnMenuItemClickListener':
        fields['listener'] = args[1]
        return obj
    if name=='hasSubMenu':
        return int('submenu' in fields)
    if name=='getSubMenu':
        return fields.get('submenu',0)
    if name=='setIntent':
        fields['intent'] = args[1]
        return obj
    if name=='getIntent':
        return fields.get('intent',0)
    if name=='setActionView':
        fields['actionView'] = args[1] if isinstance(args[1],Widget) else 0
        return obj
    if name=='getActionView':
        return fields.get('actionView',0)
    if name in ('expandActionView','collapseActionView','isActionViewExpanded'):
        return 0
    if name=='setIcon':
        icon = args[1]
        fields['icon'] = Widget('Drawable',fields={'resource':icon}) if isinstance(icon,int) and icon else icon or 0
        return obj
    if name=='getIcon':
        return fields.get('icon',0)
    if name in ('setIconTintList','setIconTintMode','setAlphabeticShortcut','setNumericShortcut',
                'setShortcut','setTooltipText','setContentDescription','setOnActionExpandListener','setActionProvider'):
        return obj
    if name in ('getActionProvider','getMenuInfo','getTooltipText','getContentDescription'):
        return 0
    return NotImplemented


def bar(vm):
    """The action-bar buttons for the visible activity: shown items, then the overflow button."""
    activity = vm.activity
    menu = activity.fields.get('menu') if activity is not None else None
    if menu is None or vm.dialog is not None:
        return []
    visible = [item for item in menu.children if item.fields['visible'] and (item.text or item.fields.get('actionView'))]
    shown = [item for item in visible if item.fields['show'] & (SHOW_ALWAYS|SHOW_IF_ROOM)][:4]
    hidden = [item for item in visible if item not in shown and item.text]
    buttons = []
    for item in shown:
        view = item.fields.get('actionView')
        button = Widget('Button',item.text,handler=True,fields={'menuItem':item,'enabled':bool(item.fields['enabled'])})
        if view and view.fields.get('search'):
            # A SearchView shows its field once expanded; until then its item opens it.
            buttons.append(button if view.fields['iconified'] else view.fields['field'])
            button.fields['expandSearch'] = view
        elif view and not view.children:
            buttons.append(view)  # A single-view action view shows itself, as in the bar on a phone.
        else:
            buttons.append(button)
    if hidden:
        buttons.append(Widget('Button',OVERFLOW,handler=True,fields={'menuOverflow':hidden}))
    return buttons


def popup_call(vm, popup, name, args, depth):
    """android.widget.PopupMenu: a menu anchored to a view, shown as a list; its own listener gets the click."""
    fields = popup.fields
    if name=='<init>':
        fields.update(popupMenu=new_menu(),anchor=args[2] if len(args)>2 else 0)
        return None
    menu = fields.setdefault('popupMenu',new_menu())
    if name=='getMenu':
        return menu
    if name=='getMenuInflater':
        return Widget('Landroid/view/MenuInflater;')
    if name=='inflate':
        inflate(vm,args[1],menu,depth)
        return None
    if name in ('setOnMenuItemClickListener','setOnDismissListener'):
        fields[name] = args[1]
        return None
    if name=='show':
        list_dialog(vm,[item for item in menu.children if item.fields['visible']],popup=popup)
        return None
    if name=='dismiss':
        if vm.dialog is not None and vm.dialog.fields.get('popup') is popup:
            vm.dialog = None
            dismissed(vm,popup)
        return None
    if name in ('setGravity','setForceShowIcon'):
        fields[name] = args[1]
        return None
    if name=='getGravity':
        return fields.get('setGravity',0)
    return NotImplemented


def dismissed(vm, popup):
    listener = popup.fields.get('setOnDismissListener')
    if listener:
        vm.invoke((listener.kind,'onDismiss','V',(POPUP,)),[listener,popup],0,virtual=True)


def list_dialog(vm, items, title='', popup=None):
    rows = []
    for item in items:
        label = item.text
        if item.fields['checkable']:
            label = ('✓ ' if item.fields['checked'] else '○ ')+label
        rows.append(Widget('Button',label,handler=True,fields={'menuItem':item,'enabled':bool(item.fields['enabled'])}))
    dialog = Widget('MenuPopup',children=rows,fields={'setTitle':title} if title else {})
    if popup is not None:
        dialog.fields['popup'] = popup
    vm.dialog = dialog
    vm.back = vm.back_stack


def tap(vm, view):
    from .android_dispatch import override
    if 'menuOverflow' in view.fields:
        items = [item for item in view.fields['menuOverflow'] if item.fields['visible']]
        return list_dialog(vm,items)
    item = view.fields['menuItem']
    popup = None
    if vm.dialog is not None and vm.dialog.kind=='MenuPopup':
        popup = vm.dialog.fields.get('popup')
        vm.dialog = None
    if not item.fields['enabled']:
        return
    sub = item.fields.get('submenu')
    listener = item.fields.get('listener')
    if listener:
        handled = vm.invoke((listener.kind,'onMenuItemClick','Z',(ITEM,)),[listener,item],0,virtual=True)
        if handled:
            if popup is not None:
                dismissed(vm,popup)
            return
    if popup is not None:
        # A PopupMenu's clicks go to its own listener, not to the activity's options menu.
        chosen = popup.fields.get('setOnMenuItemClickListener')
        if chosen:
            vm.invoke((chosen.kind,'onMenuItemClick','Z',(ITEM,)),[chosen,item],0,virtual=True)
        dismissed(vm,popup)
        return
    handled = override(vm,vm.activity,'onOptionsItemSelected','Z',(ITEM,),[item],0,default=0)
    if not handled and 'expandSearch' in view.fields:
        from .android_search import iconify
        iconify(view.fields['expandSearch'],False)
        return
    if not handled and sub is not None:
        return list_dialog(vm,[entry for entry in sub.children if entry.fields['visible']],item.text)
    if not handled and item.fields.get('intent'):
        vm.bridge('Landroid/app/Activity;','startActivity',[vm.activity,item.fields['intent']],0)
