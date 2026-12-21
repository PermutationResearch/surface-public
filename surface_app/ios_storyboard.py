"""Decode the view tree and controller connections from Interface Builder NIBArchive."""
import plistlib
from struct import unpack_from, calcsize

from .native import Widget


class Archive:
    def __init__(self,data):
        self.data = data
        if len(data)<50 or not data.startswith(b'NIBArchive'):
            raise ValueError('Unsupported Interface Builder archive')
        version,_,objects,op,keys,kp,values,vp,classes,cp = unpack_from('<10I',data,10)
        if version!=1 or not 50<=op<=kp<=vp<=cp<=len(data) or max(objects,keys,values,classes)>32768:
            raise ValueError('Invalid NIBArchive tables')
        self.pos = kp
        names = [self.blob().decode() for _ in range(keys)]
        self.pos = cp
        kinds = []
        for _ in range(classes):
            length,extra = self.number(),self.number()
            self.pos += 4*extra
            kinds.append(self.take(length).rstrip(b'\0').decode())
        self.pos = vp
        entries = [(names[self.number()],self.value()) for _ in range(values)]
        self.pos = op
        self.objects = []
        remaining = 65536
        for _ in range(objects):
            kind,first,count = self.number(),self.number(),self.number()
            remaining -= count
            if first+count>len(entries) or remaining<0:
                raise ValueError('Invalid NIBArchive object')
            self.objects.append((kinds[kind],entries[first:first+count]))

    def take(self,n):
        start = self.pos
        self.pos += n
        if self.pos>len(self.data):
            raise ValueError('Truncated NIBArchive')
        return self.data[start:self.pos]

    def number(self):
        n = 0
        for shift in range(0,35,7):
            b = self.take(1)[0]
            n |= (b&127)<<shift
            if b&128:
                return n
        raise ValueError('Invalid NIBArchive integer')

    def blob(self):
        return self.take(self.number())

    def value(self):
        tag = self.take(1)[0]
        if tag in (4,5,9):
            return {4:False,5:True,9:None}[tag]
        if tag==8:
            return self.blob()
        fmt = {0:'B',1:'H',2:'I',3:'Q',6:'f',7:'d',10:'I'}[tag]
        value, = unpack_from('<'+fmt,self.take(calcsize('<'+fmt)))
        return value

    def string(self,index):
        if index is None:
            return ''
        kind,fields = self.objects[index]
        if kind not in ('NSString','NSMutableString'):
            raise ValueError('Expected an Interface Builder string')
        return dict(fields)['NS.bytes'].decode()

    def items(self,index):
        return [value for key,value in self.objects[index][1] if key=='UINibEncoderEmptyKey']

    def title(self,fields):
        if 'UIButtonStatefulContent' in fields:
            items = self.items(fields['UIButtonStatefulContent'])
            for key,value in zip(items[::2],items[1::2]):
                if dict(self.objects[key][1]).get('NS.intval')==0:
                    return self.string(dict(self.objects[value][1]).get('UITitle'))
        return self.string(fields.get('UIText'))

    def install(self,image):
        widgets = {}
        outlets = []
        def build(index,depth=0):
            if depth>32 or index in widgets or len(widgets)>=512:
                raise ValueError('Invalid storyboard view tree')
            kind,entries = self.objects[index]
            f = dict(entries)
            if kind in ('UIView','UIScrollView'):
                kind = 'View'
            if kind not in ('View','UILabel','UIButton','UITextField','UIStackView','UITextView'):
                raise ValueError('Unsupported storyboard view '+kind)
            view = Widget(kind,self.title(f),hint=self.string(f.get('UIPlaceholder')),
                          tag=f.get('UITag',0),visible=not f.get('UIHidden'))
            widgets[index] = view
            if 'UIBounds' in f and 'UICenter' in f and f['UIBounds'][:1]==b'\x07':
                _,_,width,height = unpack_from('<4d',f['UIBounds'],1)
                cx,cy = unpack_from('<2d',f['UICenter'],1)
                view.fields['frame'] = (cx-width/2,cy-height/2,width,height)
            if 'UISubviews' in f:
                for child in self.items(f['UISubviews']):
                    view.children.append(build(child,depth+1))
            return view
        for kind,entries in self.objects:
            if kind in ('UIRuntimeOutletConnection','UIRuntimeEventConnection'):
                f = dict(entries)
                name = self.string(f['UILabel'])
                if name=='view' and kind=='UIRuntimeOutletConnection':
                    image.root = image.views[image.controller] = build(f['UIDestination'])
                else:
                    outlets.append((kind,name,f))
        if not widgets:
            raise ValueError('Storyboard entry has no view')
        for kind,name,f in outlets:
            if kind=='UIRuntimeOutletConnection':
                setter = 'set'+name[:1].upper()+name[1:]+':'
                if (image.entry_name,setter) in image.methods:
                    image.invoke(setter,[widgets[f['UIDestination']]],0)
            elif f['UIEventMask']&64 and (image.entry_name,name) in image.methods:
                widgets[f['UISource']].handler = name


def initial_view(image):
    """Resolve the designated initial controller of a compiled iOS storyboard."""
    from .builds import resource
    meta = image.info_dictionary
    name = meta.get('UIMainStoryboardFile')
    if not name:
        configs = meta.get('UIApplicationSceneManifest',{}).get('UISceneConfigurations',{})
        for config in configs.get('UIWindowSceneSessionRoleApplication',[]):
            name = config.get('UISceneStoryboardFile')
            if name:
                break
    if not name:
        return None
    directory = next((prefix+name+'.storyboardc/' for prefix in ('Base.lproj/','','en.lproj/')
                      if prefix+name+'.storyboardc/Info.plist' in image.resources),None)
    if not directory:
        raise ValueError('Missing compiled main storyboard')
    try:
        info = plistlib.loads(resource(image,directory+'Info.plist'))
    except plistlib.InvalidFileException as exc:
        raise ValueError('Invalid storyboard index') from exc
    entry = info['UIStoryboardDesignatedEntryPointIdentifier']
    filename = info['UIViewControllerIdentifiersToNibNames'][entry]
    archive = Archive(resource(image,directory+filename+'.nib'))
    for kind,entries in archive.objects:
        fields = dict(entries)
        if kind=='UIClassSwapper' and 'UINibName' in fields:
            owner = archive.string(fields['UIClassName'])
            if owner not in image.classes.values():
                raise ValueError('Unknown storyboard controller '+owner)
            image.entry_name = owner
            image.name = owner.removesuffix('Controller') or owner
            image.launch = 'viewDidLoad'
            return Archive(resource(image,directory+archive.string(fields['UINibName'])+'.nib'))
    raise ValueError('Unsupported storyboard entry controller')
