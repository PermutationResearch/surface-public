"""Project the guest's UIKit frames and retained Core Animation layer tree."""
import math

from .apple_frameworks import IDENTITY
from .simulator import Layout


def transform(point, matrix):
    x,y,z = point
    return tuple(x*matrix[i]+y*matrix[4+i]+z*matrix[8+i]+matrix[12+i] for i in range(3))


def contours(w,h,radius):
    r = min(w/2,h/2,radius)
    if not r:
        return [(-w/2,-h/2),(w/2,-h/2),(w/2,h/2),(-w/2,h/2)]
    points = []
    for i,(sx,sy) in enumerate(((1,-1),(1,1),(-1,1),(-1,-1))):
        for j in range(6):
            a = (i-1+j/5)*math.pi/2
            points.append((sx*(w/2-r)+r*math.cos(a),sy*(h/2-r)+r*math.sin(a)))
    return points


def scene(sim):
    layout = Layout(sim.state,'main')
    controls = sim.program.controls = {}

    def emit(kind, rect, text='', bg=None, color='#17171c', size=12, view=None):
        key = 'native-'+str(len(layout.nodes))
        if view:
            controls[key] = view
        spec = dict(type=kind,name=key,testID=key,text=text,style=dict(
            backgroundColor=bg,color=color,fontSize=size),onPress={'native':True} if view else {})
        layout.layout(spec,{},tuple(map(round,rect)),(0,sim.height))
        return layout.nodes[-1]

    def layer(item, project, origin=(0,0), depth=0):
        if depth>32:
            raise ValueError('Too many nested layers')
        props = item.fields
        x,y,w,h = props.get('frame',(0,0,0,0))
        px,py = props.get('position',(x+w/2,y+h/2))
        matrix = props.get('setTransform:',IDENTITY)

        def local(point):
            a,b,c = transform(point,matrix)
            return project((a+px-origin[0],b+py-origin[1],c))
        if w and h:
            corners = [local((a,b,0)) for a,b in contours(w,h,0)]
            (a,b),(c,d),(e,f) = corners[:3]
            if not props.get('setDoubleSided:',True) and (c-a)*(f-b)<=(d-b)*(e-a):
                return
            points = [local((a,b,0)) for a,b in contours(w,h,props.get('setCornerRadius:',0))]
            xs,ys = zip(*points)
            box = min(xs),min(ys),max(xs)-min(xs),max(ys)-min(ys)
            node = emit('Text' if item.text else 'View',box,item.text,props.get('setBackgroundColor:'),
                        props.get('setForegroundColor:','#000000'),round(props.get('setFontSize:',12)))
            node.update(polygon=points,center=True,stroke=round(props.get('setBorderWidth:',0)),
                        border=props.get('setBorderColor:','#000000'))
        for child in item.children:
            layer(child,local,(w/2,h/2),depth+1)

    def visit(item, left, top):
        x,y,w,h = item.fields.get('frame',(0,0,sim.width,sim.height))
        x,y = x+left,y+top
        if item.kind=='UILabel':
            lines = item.text.splitlines()
            for i,line in enumerate(lines):
                rect = (x,y+19*i,w,18) if len(lines)>1 else (x,y,w,h)
                node = emit('Text',rect,line,size=11 if len(lines)>1 else 12)
                node.update(mono=len(lines)>1,center=len(lines)==1)
            return
        emit('View',(x,y,w,h),bg=item.fields.get('setBackgroundColor:'),view=item if item.handler else None)
        if 'layer' in item.fields:
            root = item.fields['layer']
            perspective = root.fields.get('setSublayerTransform:',IDENTITY)[11]
            def project(point):
                a,b,z = point
                factor = max(0.01,1+z*perspective)
                return (x+w/2+(a-w/2)/factor,y+h/2+(b-h/2)/factor)
            for child in root.children:
                layer(child,project)
        for child in item.children:
            visit(child,x,y)
    visit(sim.program.root,0,0)
    return layout.nodes
