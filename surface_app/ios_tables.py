"""Ask the guest UITableView data source for a page of reusable cells."""
from .native import Widget


def labels(view):
    if view.visible:
        if view.text:
            yield view.text
        for child in view.children:
            yield from labels(child)


def populate(image, page=0):
    owner = image.instances[image.controller]
    has = lambda key: (owner,key) in image.methods
    if not has('tableView:cellForRowAtIndexPath:'):
        return
    table = image.root
    def ask(method,*args):
        return image.invoke(method,[table,*args],0)
    sections = ask('numberOfSectionsInTableView:') if has('numberOfSectionsInTableView:') else 1
    if not 0<=sections<=128:
        raise ValueError('Table section limit exceeded')
    rows = []
    for section in range(sections):
        count = ask('tableView:numberOfRowsInSection:',section)
        if not 0<=count<=2048-len(rows):
            raise ValueError('Table row limit exceeded')
        rows.extend((section,i) for i in range(count))
    size = 6
    if page<0 or page*size>len(rows):
        raise ValueError('Page out of bounds')
    result = []
    section = None
    for group,row in rows[page*size:page*size+size]:
        if group!=section and has('tableView:titleForHeaderInSection:'):
            title = image.text(ask('tableView:titleForHeaderInSection:',group))
            if title:
                result.append(Widget('UILabel',title,fields={'heading':True}))
        section = group
        index = Widget('NSIndexPath',fields=dict(section=group,row=row))
        cell = image.widget(ask('tableView:cellForRowAtIndexPath:',index))
        lines = list(labels(cell))
        if lines:
            result.append(Widget('UILabel',' · '.join(lines)))
    if page:
        result.append(Widget('UIButton','Previous rows',handler=('page',page-1)))
    if (page+1)*size<len(rows):
        result.append(Widget('UIButton','Next rows',handler=('page',page+1)))
    if 'rows' not in table.fields:
        table.fields['rows'] = Widget('View')
        table.children.append(table.fields['rows'])
    table.fields['rows'].children = result
    table.fields['page'] = page


def report_layout(image):
    """Lay out native report labels with wrapping, keeping action targets in reach."""
    import textwrap
    image.controls = {}
    rows,buttons = [],[]
    seen = set()
    width = max(18, (image.dimensions[0]-52)//8)

    def append(view):
        if not view.visible or view in seen:
            return
        if len(seen)>=512:
            raise ValueError('Oversized native view tree')
        seen.add(view)
        if view.handler and view.kind=='UIButton':
            key = 'control-'+str(len(image.controls))
            image.controls[key] = view
            buttons.append(dict(type='Button',text=view.text,name=key,testID=view.identifier or key,
                                style=dict(height=40,flex=1,fontSize=14,borderRadius=9,backgroundColor='#1468d9')))
        elif view is getattr(image,'terminal',None):
            lines = [line for text in view.text.splitlines() for line in textwrap.wrap(text,width)]
            for line in lines[-17:]:
                rows.append(dict(type='Text',text=line,style=dict(height=24,fontSize=14,
                                 color='#dbefea',backgroundColor='#142329')))
            rows.append(dict(type='Text',text='$ '+view.fields['line'][-width+3:]+'▌',
                name='terminal-line',onPress={'native':True},style=dict(
                height=38,fontSize=15,color='#96f6bf',backgroundColor='#142329')))
        elif view.text:
            heading = view.fields.get('heading',False)
            lines = [part for line in view.text.splitlines() for part in textwrap.wrap(line,width)]
            if len(lines)+len(rows)>1700:
                raise ValueError('Too many report lines')
            for i,line in enumerate(lines):
                rows.append(dict(type='Text',text=line,style=dict(
                    height=32 if heading else 23 if i==0 else 19,fontSize=15 if heading else 14,
                    color='#155eac' if heading else '#1c283c',backgroundColor='#eef5fc' if heading else '#ffffff')))
            rows.append(dict(type='View',style=dict(height=6)))
        for child in view.children:
            append(child)
    append(image.root)
    if buttons:
        rows.insert(0,dict(type='View',style=dict(flexDirection='row',gap=6,height=48),children=buttons))
    if 'player' in image.root.fields:
        rows.insert(1,dict(type='View',name='media-slot',style=dict(height=212,backgroundColor='#13161b')))
    return dict(type='ScrollView',style=dict(padding=12),children=rows)
