"""Project Android layouts into Surface rows using guest labels and accessibility text."""
from textwrap import wrap

from .native import Widget
from .android_compat import TEXT_ENTRY


def layout(guest):
    guest.controls = {}
    guest.offline_document = False
    seen = set()
    output = []
    root = guest.dialog or guest.root
    background = root.background or '#f6f8fa'
    dark = int(background[1:],16)<0x808080

    def lines(text,font=15):
        for line in text.splitlines():
            for part in wrap(line,width=585//font) or ['']:
                output.append(dict(type='Text', text=part, style=dict(fontSize=font,height=font+5)))

    def leaf(view):
        text = view.text
        getter = guest.names.get((view.kind,'getText'))
        if getter is not None:
            text = guest.execute(getter,[view])
        field = view.kind in TEXT_ENTRY
        clickable = bool(view.handler) and view.fields.get('enabled',True)
        long_click = 'long' in view.fields
        if not text and not field:
            text = view.identifier or ''
        if not text and view.kind=='ProgressBar':
            # What the screen shows: a spinner, or a bar at its current value.
            maximum = view.fields.get('setMax',100) or 100
            text = (f"{round(100*view.fields['setProgress']/maximum)}%" if 'setProgress' in view.fields
                    and not view.fields.get('setIndeterminate') else 'Loading…')
        if 'checked' in view.fields:
            state = view.fields['checked']
            caption = view.fields.get('textOn' if state else 'textOff','')
            text = ('✓ ' if state else '○ ')+' '.join(t for t in (text,caption) if t)
        if not text and not field and not clickable and not long_click:
            return None
        key = 'control-'+str(len(guest.controls))
        guest.controls[key] = view
        style = dict(height=48,fontSize=17,flex=1)
        kind = 'Text'
        if clickable and not field:
            kind = 'Button'
            style.update(backgroundColor='#114d47' if view.fields.get('selected') else '#166458')
        elif field:
            kind = 'TextInput'
        else:
            fg = '#ffffff' if dark else '#142b30'
            if view.fields.get('selected'):
                style.update(backgroundColor='#d0efe4',color='#0c5348',borderRadius=6)
            else:
                style.update(color=fg)
            if long_click and getter is not None:
                style.update(height=560,fontSize=min(64,max(19,560//max(1,len(text)))))
            elif not view.text and view.identifier:
                style.update(height=90,fontSize=28)
        item = dict(type=kind,text=text,style=style,name=key,testID=key,placeholder=view.hint)
        if long_click:
            item['onPress'] = {'native':True}
        return item

    def render(view):
        if not view.visible:
            return
        if view in seen or len(seen)>=2048:
            raise ValueError('Invalid Android view tree')
        seen.add(view)
        if view.fields.get('static_html'):
            guest.offline_document |= bool(view.fields.get('offline'))
            settings = view.fields.get('settings')
            zoom = settings.fields.get('setTextZoom',100) if settings else 100
            if view.text:
                lines(view.text,max(8,min(40,round(15*zoom/100))))
            else:
                output.append(dict(type='View',style=dict(height=120)))  # An empty document shows blank.
            return
        if view.kind=='SeekBar' and 'setOnSeekBarChangeListener' in view.fields:
            listener = view.fields['setOnSeekBarChangeListener']
            adjust = [Widget('Button',text=label,handler=listener,fields={'seek':view,'step':step})
                      for label,step in (('−',-1),('+',1))]
            render(Widget('TableRow',children=[adjust[0],Widget('TextView',text=str(view.fields.get('setProgress',0))),adjust[1]]))
            return
        if view.kind in ('ListView','GridView','ExpandableListView') and isinstance(view.fields.get('adapter'),Widget):
            from .android_lists import rows
            for item in rows(guest,view):
                render(item)
            return
        if view.children:
            row = view.kind=='TableRow' or (view.kind=='LinearLayout' and view.fields.get('orientation',0)==0)
            if row and len(view.children)<=6 and not any(v.children or v.kind=='SeekBar' or v.fields.get('static_html') for v in view.children):
                items = [leaf(v) for v in view.children if v.visible]
                output.append(dict(type='View',style=dict(height=48,flexDirection='row',gap=5),
                                   children=[item for item in items if item]))
            else:
                for child in view.children:
                    render(child)
        else:
            item = leaf(view)
            if item:
                item['style'].pop('flex')
                if item['type']=='Text' and not item.get('onPress') and len(item['text'])>44 and not dark:
                    lines(item['text'])
                else:
                    output.append(item)

    if guest.toast:
        lines(guest.toast.text)
    if guest.dialog:
        if 'setTitle' in root.fields:
            output.append(dict(type='Text',text=guest.text(root.fields['setTitle']),style=dict(fontSize=21,height=30)))
        if 'setMessage' in root.fields:
            lines(guest.text(root.fields['setMessage']))
        if 'setView' in root.fields:
            render(root.fields['setView'])
    title = getattr(getattr(guest,'activity',None),'fields',{}).get('customTitle')
    if not guest.dialog and isinstance(title,Widget):
        render(title)  # A custom window title sits above the content.
    render(root)
    if not guest.dialog and hasattr(guest,'activity'):
        # Options-menu buttons follow the app's own controls in the projected list.
        from .android_menu import bar
        buttons = [item for item in (leaf(v) for v in bar(guest)) if item]
        if buttons:
            output.append(dict(type='View',style=dict(height=48,flexDirection='row',gap=5),children=buttons))
    if not output:
        raise ValueError('No supported controls attached')
    return dict(type='ScrollView',style=dict(padding=16,gap=6,backgroundColor=background),children=output)
