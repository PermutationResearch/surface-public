"""Guest drawing via the opt-in GLES-on-Metal device and virtual frame clock."""
import ctypes as ct
from contextlib import contextmanager
from math import cos, sin
from struct import pack, unpack, iter_unpack

from .arm64 import execute
from .arm_memory import bits, double, read, write
from .ios_services import vector
from .native import Widget
from .pixels import png, decode, geometry


def sizes(width, height):
    w, h = round(width), round(height)
    if not (0 < w <= 2048 and 0 < h <= 2048 and w*h <= 2**21):
        raise ValueError('Unsupported drawable dimensions')
    return w, h


def floats(v, n):
    return tuple(unpack('<f',pack('<I',x & 0xffffffff))[0] for x,_ in v[:n])


def doubles(v, n):
    return tuple(double(x) for x,_ in v[:n])


def rgba(color):
    if isinstance(color,str) and color.startswith('#') and len(color)==7:
        return tuple(x/255 for x in bytes.fromhex(color[1:]))+(1.,)
    return color


def callback(image, block, *args):
    if block:
        return execute(image,read(image,block+16),[block,*args],image.callback_depth+1)


def texture(gl,w,h,data=None):
    name = ct.c_uint()
    gl('glGenTextures',1,ct.byref(name))
    gl('glBindTexture',0x0de1,name.value)
    for param in (0x2800,0x2801):
        gl('glTexParameteri',0x0de1,param,0x2601)
    for param in (0x2802,0x2803):
        gl('glTexParameteri',0x0de1,param,0x812f)
    if data is not None:
        data = (ct.c_ubyte*(4*w*h)).from_buffer_copy(data)
    gl('glTexImage2D',0x0de1,0,0x1908,w,h,0,0x1908,0x1401,data)
    return name


@contextmanager
def target(image,view):
    f = view.fields
    gpu = image.gpu
    previous = gpu.cur
    if not f.get('context'):
        f['context'] = gpu.create(Widget('EAGLContext'),2)
    if not f['context'] or not gpu.activate(f['context']):
        raise ValueError('Could not activate Metal view context')
    gl = gpu.gl
    w,h = f['size']
    current = ct.c_int()
    gl('glGetIntegerv',0x8ca6,ct.byref(current))
    try:
        if 'fbo' not in f:
            name = texture(gl,w,h)
            framebuffer = ct.c_uint()
            gl('glGenFramebuffers',1,ct.byref(framebuffer))
            gl('glBindFramebuffer',0x8d40,framebuffer.value)
            gl('glFramebufferTexture2D',0x8d40,0x8ce0,0x0de1,name.value,0)
            if f.get('depth'):
                depth = ct.c_uint()
                gl('glGenRenderbuffers',1,ct.byref(depth))
                gl('glBindRenderbuffer',0x8d41,depth.value)
                gl('glRenderbufferStorage',0x8d41,0x81a5 if f['depth']==1 else 0x81a6,w,h)
                gl('glFramebufferRenderbuffer',0x8d40,0x8d00,0x8d41,depth.value)
            if gl('glCheckFramebufferStatus',0x8d40)!=0x8cd5:
                raise ValueError('Incomplete Metal view framebuffer')
            f['fbo'] = framebuffer.value
        gl('glBindFramebuffer',0x8d40,f['fbo'])
        gl('glViewport',0,0,w,h)
        yield gl
    finally:
        gl('glBindFramebuffer',0x8d40,current.value)
        gpu.activate(previous)


def solid(gl, fields, color, invert=False):
    if 'shader' not in fields:
        program = gl('glCreateProgram')
        vertex = b'attribute vec4 p; void main(){gl_Position=p;}'
        expression = b'vec4(1.0-c.rgb,c.a)' if invert else b'c'
        fragment = b'precision mediump float; uniform vec4 c; void main(){gl_FragColor='+expression+b';}'
        for stage,src in ((0x8b31,vertex),(0x8b30,fragment)):
            shader = gl('glCreateShader',stage)
            gl('glShaderSource',shader,1,ct.byref(ct.c_char_p(src)),None)
            gl('glCompileShader',shader)
            gl('glAttachShader',program,shader)
            gl('glDeleteShader',shader)
        gl('glBindAttribLocation',program,0,b'p')
        gl('glLinkProgram',program)
        location = gl('glGetUniformLocation',program,b'c')
        if location < 0:
            raise ValueError('View shader could not link')
        fields['shader'] = program, location
    program,location = fields['shader']
    gl('glUseProgram',program)
    gl('glUniform4f',location,*color)


def draw(gl, fields, coords, color, invert=False):
    solid(gl,fields,rgba(color),invert)
    array = (ct.c_float*len(coords))(*coords)
    gl('glBindBuffer',0x8892,0)
    gl('glEnableVertexAttribArray',0)
    gl('glVertexAttribPointer',0,2,0x1406,0,0,array)
    gl('glDrawArrays',4,0,len(coords)//2)
    gl('glDisableVertexAttribArray',0)
    if (error:=gl('glGetError')):
        raise ValueError(f'View draw failed with GL error {error:#x}')


def snapshot(gl,w,h,kind='UIImage'):
    buf = (ct.c_ubyte*(w*h*4))()
    # Guest alignment 8 pads odd-width rows. Always read tightly packed RGBA.
    alignment = ct.c_int()
    gl('glGetIntegerv',0x0d05,ct.byref(alignment))
    gl('glPixelStorei',0x0d05,1)
    try:
        gl('glReadPixels',0,0,w,h,0x1908,0x1401,buf)
    finally:
        gl('glPixelStorei',0x0d05,alignment.value)
    if gl('glGetError'):
        raise ValueError('GPU readback failed')
    rows = bytes(buf)
    stride = 4*w
    upright = b''.join(rows[x:x+stride] for x in range((h-1)*stride,-1,-stride))
    return Widget(kind,fields=dict(size=(w,h),pixels=upright))


def extern(image, call, r, v, params):
    obj = r[0]
    if call == '_NSClassFromString' and image.text(obj) in ('SCNView','SKView'):
        return image.text(obj)
    if call=='_CACurrentMediaTime':
        return vector(v,1+getattr(image,'virtual_time',0)/1e9)
    if call=='_CGColorSpaceCreateDeviceRGB':
        return Widget('CGColorSpace')
    if call in ('_CGContextRelease','_CGImageRelease','_CGColorSpaceRelease'):
        return 0
    if call in ('_CGImageGetWidth','_CGImageGetHeight') and isinstance(obj,Widget):
        return obj.fields['size'][call.endswith('Height')]
    if call=='_CGBitmapContextCreate':
        if r[3]!=8 or r[4]!=4*r[1] or r[6]!=1:
            return 0
        return Widget('CGBitmapContext', fields=dict(size=sizes(r[1],r[2]),addr=obj))
    if call=='_CGContextDrawImage':
        w,h = obj.fields['size']
        src = r[1].fields
        if src['size']!=(w,h) or doubles(v,4)!=(0,0,w,h):
            raise ValueError('Only whole RGBA bitmap draws supported')
        addr = obj.fields['addr']
        data = src['pixels']
        # A bitmap pointer need not be word-aligned. Preserve both edge
        # words when an allocation starts or ends inside a guest slot.
        first = min(len(data),-addr & 7)
        end = len(data) - ((len(data)-first) & 7)
        for i in range(first):
            write(image,addr+i,data[i],1)
        for i,(word,) in enumerate(iter_unpack('<Q',memoryview(data)[first:end])):
            image.memory[addr+first+i*8] = word
        for i in range(end,len(data)):
            write(image,addr+i,data[i],1)
        return 0
    if call=='_UIRectFill' and getattr(image,'drawing',None):
        canvas = image.drawing
        w,h = canvas['size']
        x,y,dx,dy = map(round,doubles(v,4))
        start,end = max(0,x),min(x+dx,w)
        if start<end:
            line = canvas['color']*(end-start)
            for j in range(max(y,0),min(y+dy,h)):
                canvas['pixels'][4*(j*w+start):4*(j*w+end)] = line
        return 0
    return NotImplemented


def filter_image(image,ctx,source,rect):
    if source['rect']!=rect:
        raise ValueError('Unsupported Core Image crop')
    w,h = sizes(*rect[2:])
    color = source['color']
    invert = source.get('invert',False)
    if ctx.get('software'):
        if invert:
            color = tuple(1-x for x in color[:3])+color[3:]
        pixels = bytes(round(x*255) for x in color)*(w*h)
        return Widget('CGImage',fields=dict(size=(w,h),pixels=pixels))
    view = Widget('CIOutput',fields=dict(context=ctx.get('context'),size=(w,h)))
    with target(image,view) as gl:
        draw(gl,view.fields,(-1,-1,3,-1,-1,3),color,invert)
        return snapshot(gl,w,h,'CGImage')


def imaging(image,sel,obj,a,b,r,v):
    if sel=='contextWithOptions:' and obj=='CIContext':
        software = bool(a and a.get('_kCIContextUseSoftwareRenderer') in (1,'___kCFBooleanTrue'))
        return Widget('CIContext',fields=dict(software=software))
    if sel=='contextWithEAGLContext:' and obj=='CIContext':
        return Widget('CIContext',fields=dict(context=a)) if a else 0
    if sel=='description' and isinstance(obj,Widget) and obj.kind=='CIContext':
        return 'Surface CIContext (software)' if obj.fields.get('software') else 'Surface CIContext (GLES via Metal)'
    if sel=='colorWithRed:green:blue:' and obj=='CIColor':
        return Widget('CIColor',fields=dict(color=doubles(v,3)+(1.,)))
    if sel=='imageWithColor:' and obj=='CIImage':
        return Widget('CIImage',fields=dict(color=a.fields['color']))
    if sel=='imageByCroppingToRect:':
        return Widget('CIImage',fields=dict(obj.fields,rect=doubles(v,4)))
    if sel=='filterWithName:' and obj=='CIFilter' and image.text(a)=='CIColorInvert':
        return Widget('CIFilter',fields=dict(invert=True))
    if sel=='setValue:forKey:' and isinstance(obj,Widget) and obj.kind=='CIFilter' and obj.fields.get('invert'):
        if image.text(b) not in ('_kCIInputImageKey','inputImage'):
            raise ValueError('Unsupported filter input')
        obj.fields['input'] = a
        return 0
    if sel=='outputImage' and isinstance(obj,Widget) and obj.fields.get('invert'):
        src = obj.fields.get('input')
        return Widget('CIImage',fields=dict(src.fields,invert=not src.fields.get('invert'))) if src else 0
    if sel=='createCGImage:fromRect:':
        return filter_image(image,obj.fields,a.fields,doubles(v,4))
    if sel=='initWithSize:format:' and isinstance(obj,Widget) and obj.kind=='UIGraphicsImageRenderer':
        obj.fields['size'] = sizes(*doubles(v,2))
        return obj
    if sel in ('setScale:','setPreferredRange:') and isinstance(obj,Widget) and obj.kind=='UIGraphicsImageRendererFormat':
        obj.fields[sel] = a if sel=='setPreferredRange:' else double(v[0][0])
        return 0
    if sel=='PNGDataWithActions:':
        w,h = obj.fields['size']
        old = getattr(image,'drawing',None)
        image.drawing = dict(size=(w,h),pixels=bytearray(w*h*4),color=bytes(4))
        try:
            callback(image,a,Widget('UIGraphicsImageRendererContext'))
            return png(w,h,image.drawing['pixels'])
        finally:
            image.drawing = old
    if sel=='setFill' and getattr(image,'drawing',None):
        image.drawing['color'] = bytes(round(x*255) for x in rgba(obj))
        return 0
    if isinstance(obj,Widget) and obj.kind in ('UIImage','SKTexture') and 'pixels' in obj.fields:
        if sel=='size':
            return vector(v,*obj.fields['size'])
        if sel=='scale':
            return vector(v,1.)
        if sel=='imageOrientation':
            return 0
        if sel=='CGImage':
            return obj
    return NotImplemented


def schedule(image, obj, active):
    sources = vars(image).setdefault('frame_sources',{})
    if active:
        period = 1_000_000_000/min(max(1,obj.fields.get('fps') or 60),60)
        start = getattr(image,'virtual_time',0)
        sources[obj] = (start,period,1)
    else:
        sources.pop(obj,None)
    return 0


def advance(image,deadline):
    """Pump virtual vsync events until the next posted block is ready."""
    sources = image.frame_sources
    for _ in range(1024):
        if not sources:
            return
        when,obj = min(((round(start+period*n),o) for o,(start,period,n) in sources.items()),
                       key=lambda entry:entry[0])
        if when>deadline:
            return
        image.virtual_time = when
        start,period,n = sources[obj]
        sources[obj] = start,period,n+1
        f = obj.fields
        if obj.kind=='CADisplayLink':
            f.update(timestamp=1+when/1e9,duration=period/1e9)
            image.call(f['target'],obj.handler,[obj],1)
        elif obj.kind=='GLKViewController':
            display(image,f['view'])
            f['frames'] = n
        elif obj.kind=='GLKCompletion':
            schedule(image,obj,False)
            callback(image,f['block'],f['texture'],0)
        else:
            render_scene(image,obj,(when-start)/1e9)
        if getattr(image,'pending',None):
            if image.pending[0][0]<=when:
                return
            deadline = min(deadline,image.pending[0][0])
    raise ValueError('Guest display callback limit exceeded')


def display(image,view,capture=False):
    f = view.fields
    with target(image,view) as gl:
        rect = [(bits(x),0) for x in (0,0,*f['size'])]+[(0,0)]*4
        image.call(f['delegate'],'glkView:drawInRect:',[view],image.callback_depth+1,rect)
        if capture or image.gpu.live or image.gpu.on_frame:
            frame = snapshot(gl,*f['size'])
            image.gpu.publish(frame)
            if capture:
                return frame
        gl('glFlush')


def load_texture(image, obj, data):
    w,h = sizes(*geometry(data))
    gpu = image.gpu
    old = gpu.cur
    if isinstance(obj,Widget) and obj.fields.get('group'):
        ctx = gpu.create(Widget('EAGLContext'),2,obj.fields['group'])
        if not ctx or not gpu.activate(ctx):
            raise ValueError('Could not activate texture sharegroup')
    try:
        name = texture(gpu.gl,w,h,decode(data))
        gpu.gl('glFlush')
        if gpu.gl('glGetError'):
            raise ValueError('Texture upload failed')
        return Widget('GLKTextureInfo',fields=dict(width=w,height=h,name=name.value))
    finally:
        if old is not gpu.cur:
            gpu.activate(old)


def send(image,sel,r,v,params):
    obj,a,b = r[0],r[2],r[3]
    kind = getattr(obj,'kind',None)
    if obj=='UIColor' and sel in ('redColor','blueColor','orangeColor','magentaColor'):
        return dict(redColor='#ff0000',blueColor='#0000ff',orangeColor='#ff8000',magentaColor='#ff00ff')[sel]
    if sel=='displayLinkWithTarget:selector:':
        return Widget('CADisplayLink',handler=image.selector(b),fields=dict(target=a))
    if kind=='CADisplayLink':
        if sel=='addToRunLoop:forMode:':
            return schedule(image,obj,True)
        if sel=='invalidate':
            return schedule(image,obj,False)
        if sel=='targetTimestamp':
            return vector(v,obj.fields['timestamp']+obj.fields['duration'])
        if sel in ('timestamp','duration'):
            return vector(v,obj.fields.get(sel,0))
        if sel=='setPreferredFrameRateRange:':
            obj.fields['fps'] = floats(v,3)[2]
            return 0
    if sel=='setPreferredFramesPerSecond:' and kind in ('CADisplayLink','GLKViewController'):
        obj.fields['fps'] = a
        return 0
    if kind=='GLKBaseEffect':
        if sel=='setUseConstantColor:':
            obj.fields['constant'] = a
            return 0
        if sel=='setConstantColor:':
            obj.fields['color'] = floats(v,4)
            return 0
        if sel=='prepareToDraw' and obj.fields.get('constant'):
            solid(image.gpu.gl,obj.fields,obj.fields['color'])
            return 0
    if kind=='GLKView':
        if sel=='initWithFrame:context:':
            frame = doubles(v,4)
            obj.fields.update(frame=frame,context=a,size=sizes(*frame[2:]))
            return obj
        if sel=='setDrawableDepthFormat:':
            obj.fields['depth'] = a
            return 0
        if sel in ('drawableWidth','drawableHeight'):
            return obj.fields['size'][sel=='drawableHeight']
        if sel=='contentScaleFactor':
            return vector(v,1)
        if sel=='snapshot':
            return display(image,obj,True)
    if kind=='GLKViewController':
        if sel in ('setView:','setModalPresentationStyle:'):
            obj.fields['view' if sel=='setView:' else 'style'] = a
            return 0
        if sel=='setPaused:':
            return schedule(image,obj,not a)
        if sel=='framesDisplayed':
            return obj.fields.get('frames',0)
    if sel=='presentViewController:animated:completion:' and getattr(a,'kind',None)=='GLKViewController':
        image.glk_presented = a
        schedule(image,a,True)
        callback(image,r[4])
        return 0
    if sel=='dismissViewControllerAnimated:completion:' and getattr(image,'glk_presented',None):
        schedule(image,image.glk_presented,False)
        image.glk_presented = None
        callback(image,b)
        return 0
    if sel=='initWithSharegroup:' and kind=='GLKTextureLoader':
        obj.fields['group'] = a
        return obj
    if sel=='textureWithContentsOfData:options:error:' and not b:
        return load_texture(image,obj,a)
    if sel=='textureWithContentsOfData:options:queue:completionHandler:' and not b:
        from .ios_services import copy_block
        task = Widget('GLKCompletion',fields=dict(texture=load_texture(image,obj,a),block=copy_block(image,r[5])))
        return schedule(image,task,True)
    if kind=='GLKTextureInfo' and sel in ('width','height','name'):
        return obj.fields[sel]
    result = imaging(image,sel,obj,a,b,r,v)
    if result is not NotImplemented:
        return result
    return scenes(image,sel,obj,a,v,kind)


def angles(node,elapsed):
    action = node.fields.get('action')
    if not action:
        return (0,0,0)
    f = action.fields
    t = elapsed / f['duration'] if f['duration']>0 else 1
    if not f.get('repeat'):
        t = min(t,1)
    return tuple(x*t for x in f['angles'])


def sprite(gl,f,node,elapsed,center=False):
    w,h = f['size']
    a,b = node.fields['size']
    x,y = (w/2,h/2) if center else node.fields.get('position',(0,0))
    angle = angles(node,elapsed)[2]
    c,s = cos(angle),sin(angle)
    vertices = []
    for i,j in ((-1,-1),(1,-1),(1,1),(-1,-1),(1,1),(-1,1)):
        vertices.extend(((2*x+i*a*c-j*b*s)/w-1,(2*y+j*b*c+i*a*s)/h-1))
    draw(gl,f,vertices,node.fields['color'])


def box(gl,f,node,elapsed):
    """Project a constant-material box with a 60 degree vertical field of view."""
    w,h = f['size']
    geometry = node.fields['geometry'].fields
    color = geometry['firstMaterial'].fields['diffuse'].fields['contents']
    ax,ay,az = angles(node,elapsed)
    camera = f['camera'].fields['position']
    offset = tuple(a-b for a,b in zip(node.fields.get('position',(0,0,0)),camera))
    corners = []
    for i in range(8):
        x,y,z = (dim*(.5 if i & (1<<j) else -.5) for j,dim in enumerate(geometry['dimensions']))
        y,z = cos(ax)*y-sin(ax)*z,sin(ax)*y+cos(ax)*z
        x,z = cos(ay)*x+sin(ay)*z,cos(ay)*z-sin(ay)*x
        x,y = cos(az)*x-sin(az)*y,sin(az)*x+cos(az)*y
        if z+offset[2]>=0:
            raise ValueError('Camera intersects scene geometry')
        scale = -(3**.5)/(z+offset[2])
        corners.append(((x+offset[0])*scale*h/w,(y+offset[1])*scale))
    vertices = []
    for a,b,c,d in ((0,1,3,2),(4,5,7,6),(0,1,5,4),(2,3,7,6),(0,2,6,4),(1,3,7,5)):
        for i in (a,b,c,a,c,d):
            vertices.extend(corners[i])
    draw(gl,f,vertices,color)


def render_scene(image,view,elapsed,capture=False):
    f = view.fields
    scene = f['scene']
    nodes = image.widget(scene)
    vec = [(bits(elapsed),0)]+[(0,0)]*7
    if view.kind=='SCNView':
        if not capture and f.get('delegate'):
            image.call(f['delegate'],'renderer:updateAtTime:',[view],1,vec)
        root = nodes.fields['rootNode']
        background = f.get('background','#000000')
    else:
        if isinstance(scene,int) and (image.instances[scene],'update:') in image.methods:
            image.call(scene,'update:',[],1,vec)
        root = nodes
        background = nodes.fields.get('background','#000000')
    with target(image,view) as gl:
        gl('glClearColor',*rgba(background))
        gl('glClear',0x4000)
        for node in root.children:
            image.step()
            if node.kind=='SKSpriteNode':
                sprite(gl,f,node,elapsed)
            elif 'geometry' in node.fields:
                box(gl,f,node,elapsed)
        if capture or image.gpu.live or image.gpu.on_frame:
            frame = snapshot(gl,*f['size'])
            image.gpu.publish(frame)
            if capture:
                return frame
        gl('glFlush')
        f['elapsed'] = elapsed


def scenes(image,sel,obj,a,v,kind):
    if sel=='scene' and obj=='SCNScene':
        return Widget('SCNScene',fields=dict(rootNode=Widget('SCNNode')))
    if sel=='boxWithWidth:height:length:chamferRadius:' and obj=='SCNBox':
        material = Widget('SCNMaterial',fields=dict(diffuse=Widget('SCNMaterialProperty')))
        return Widget('SCNBox',fields=dict(dimensions=doubles(v,3),firstMaterial=material))
    if sel=='nodeWithGeometry:' and obj=='SCNNode':
        return Widget('SCNNode',fields=dict(geometry=a))
    if (obj,sel) in (('SCNNode','node'),('SCNCamera','camera')):
        return Widget(obj)
    if sel=='sceneWithSize:':
        scene = image.allocate(obj)
        widget = image.widget(scene)
        widget.kind = 'SKScene'
        widget.fields['size'] = sizes(*doubles(v,2))
        return scene
    if sel=='spriteNodeWithColor:size:' and obj=='SKSpriteNode':
        return Widget('SKSpriteNode',fields=dict(size=sizes(*doubles(v,2)),color=a))
    if sel=='rotateByX:y:z:duration:' and obj=='SCNAction':
        x,y,z,duration = doubles(v,4)
        return Widget(obj,fields=dict(angles=(x,y,z),duration=duration))
    if sel=='rotateByAngle:duration:' and obj=='SKAction':
        angle,duration = doubles(v,2)
        return Widget(obj,fields=dict(angles=(0,0,angle),duration=duration))
    if sel=='repeatActionForever:' and obj in ('SCNAction','SKAction'):
        return Widget(obj,fields=dict(a.fields,repeat=True))
    view = image.widget(obj)
    if getattr(view,'kind',None) not in ('SKScene','SKView','SKSpriteNode','SCNView','SCNNode','SCNBox',
                                         'SCNScene','SCNMaterial','SCNMaterialProperty'):
        return NotImplemented
    f = view.fields
    if sel in ('initWithFrame:options:','initWithFrame:'):
        frame = doubles(v,4)
        f.update(frame=frame,size=sizes(*frame[2:]),context=image.gpu.create(Widget('EAGLContext'),2))
        return obj if f['context'] else 0
    if sel in ('scene','rootNode','firstMaterial','diffuse','camera'):
        return f.get(sel,0)
    if sel in ('setBackgroundColor:','setContents:','setCamera:','setPointOfView:','setLightingModelName:',
               'setShowsStatistics:','setShowsFPS:','setShowsNodeCount:','runAction:','setScene:'):
        key = {'setBackgroundColor:':'background','setContents:':'contents','setCamera:':'camera',
               'setPointOfView:':'camera','runAction:':'action','setScene:':'scene'}.get(sel,sel)
        f[key] = a
        return 0
    if sel=='setPosition:':
        f['position'] = floats(v,3) if kind=='SCNNode' else doubles(v,2)
        return 0
    if sel in ('addChild:','addChildNode:'):
        view.children.append(image.widget(a))
        return 0
    if sel=='childNodesPassingTest:':
        return [node for node in view.children if callback(image,a,node,0)]
    if sel=='renderingAPI':
        return 1  # SCNRenderingAPIOpenGLES2
    if sel=='eaglContext':
        return f['context']
    if sel=='presentScene:':
        f['scene'] = a
        return schedule(image,view,bool(a))
    if sel in ('setPaused:','setRendersContinuously:'):
        return schedule(image,view,not a if sel=='setPaused:' else a)
    if sel=='snapshot':
        return render_scene(image,view,f.get('elapsed',0),True)
    if sel=='textureFromNode:' and a.kind=='SKSpriteNode':
        output = Widget('SpriteTarget',fields=dict(context=f['context'],size=a.fields['size']))
        with target(image,output) as gl:
            gl('glClearColor',0,0,0,0)
            gl('glClear',0x4000)
            sprite(gl,output.fields,a,0,True)
            return snapshot(gl,*output.fields['size'],'SKTexture')
    return NotImplemented
