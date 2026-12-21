"""The platform SearchView: its internal views, iconified state and query listener.

Apps reach the internal views through getIdentifier("android:id/search_button") and the like,
so each part carries a stand-in ID in the platform's internal range, as ACTION_BAR_ID does.
"""
from .native import Widget

KIND = 'SearchView'
PARTS = {'search_bar':0x0102ffe0,'search_button':0x0102ffe1,'search_edit_frame':0x0102ffe2,
         'search_mag_icon':0x0102ffe3,'search_plate':0x0102ffe4,'search_src_text':0x0102ffe5,
         'search_close_btn':0x0102ffe6,'submit_area':0x0102ffe7,'search_go_btn':0x0102ffe8,
         'search_voice_btn':0x0102ffe9}
LISTENER = 'Landroid/widget/SearchView$OnQueryTextListener;'


def build(view):
    """Give a platform SearchView the platform's child layout, iconified."""
    if view.fields.get('search'):
        return view
    def part(name, kind, *children):
        return Widget(kind,tag=PARTS[name],children=list(children))
    field = part('search_src_text','AutoCompleteTextView')
    edit = part('search_edit_frame','LinearLayout',
                part('search_mag_icon','ImageView'),
                part('search_plate','LinearLayout',field,part('search_close_btn','ImageView')),
                part('submit_area','LinearLayout',part('search_go_btn','ImageView'),part('search_voice_btn','ImageView')))
    button = part('search_button','ImageView')
    view.children[:] = [part('search_bar','LinearLayout',button,edit)]
    view.fields.update(search=True,field=field,edit=edit,button=button)
    iconify(view,True)
    return view


def iconify(view, iconified):
    view.fields['iconified'] = iconified
    view.fields['button'].visible = iconified
    view.fields['edit'].visible = not iconified


def identifier(label):
    return PARTS.get(label,0)


def invoke(vm, name, args):
    view = args[0]
    build(view)
    field = view.fields['field']
    if name=='setOnQueryTextListener':
        view.fields['listener'] = args[1]
        return None
    if name in ('setIconified','setIconifiedByDefault'):
        if name=='setIconified' or not view.fields.get('expanded'):
            iconify(view,bool(args[1]))
        if name=='setIconified' and not args[1]:
            view.fields['expanded'] = True
        return None
    if name=='isIconified':
        return int(view.fields['iconified'])
    if name=='onActionViewExpanded':
        iconify(view,False)
        return None
    if name=='onActionViewCollapsed':
        field.text = ''
        iconify(view,True)
        return None
    if name=='setQueryHint':
        field.hint = vm.text(args[1]) if args[1] else ''
        return None
    if name=='getQueryHint':
        return field.hint or 0
    if name=='getQuery':
        return field.text
    if name=='setQuery':
        text = vm.text(args[1]) if args[1] else ''
        changed = text!=field.text
        field.text = text
        listener = view.fields.get('listener')
        if listener is not None and changed:
            vm.invoke((listener.kind,'onQueryTextChange','Z',('Ljava/lang/String;',)),[listener,text],0,virtual=True)
        if listener is not None and args[2]:
            vm.invoke((listener.kind,'onQueryTextSubmit','Z',('Ljava/lang/String;',)),[listener,text],0,virtual=True)
        return None
    if name in ('setSubmitButtonEnabled','setMaxWidth','setImeOptions','setInputType','setSearchableInfo',
                'setOnCloseListener','setOnSearchClickListener','setOnSuggestionListener','setSuggestionsAdapter',
                'setQueryRefinementEnabled','setOnQueryTextFocusChangeListener'):
        view.fields[name] = args[1]
        return None
    if name in ('isSubmitButtonEnabled','isQueryRefinementEnabled'):
        return int(bool(view.fields.get('set'+name[2:])))
    if name=='clearFocus':
        return None
    return NotImplemented
