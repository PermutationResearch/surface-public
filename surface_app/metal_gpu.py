"""Bridge the interpreted guest's EAGL and GLES calls to ANGLE on Metal."""
import ctypes as c
import struct

from .angle import SIGNATURES, backend
from .arm_memory import read, write, double
from .ios_services import cstring
from .native import Widget
from .pixels import png
from . import metal_compute, metal_views, gles_extensions


def bounded(n, limit=8*1024*1024):
    if not 0 <= n <= limit:
        raise ValueError('GPU transfer exceeds guest limit')
    return n


def copy_in(image, addr, size):
    size = bounded(size)
    if not addr:
        return None
    data = bytearray(size)
    for i in range(size):
        data[i] = read(image,addr+i,1)
    return c.create_string_buffer(bytes(data))


def copy_out(image, addr, data):
    if addr:
        for i,byte in enumerate(data):
            write(image,addr+i,byte,1)


def pixel_size(w,h,fmt,typ,alignment):
    components = {0x1902:1,0x1907:3,0x1908:4,0x80e1:4,0x1903:1,0x8227:2,0x1906:1,0x1909:1,0x190a:2}
    if typ in (0x8363,0x8033,0x8034):
        stride = 2
    else:
        stride = components[fmt]*{0x1403:2,0x1405:4,0x1401:1,0x1406:4,0x140b:2,0x8d61:2}[typ]
    row = bounded(w)*stride
    pitch = (row+alignment-1)&-alignment
    return bounded(pitch*max(bounded(h)-1,0)+(row if h else 0),64<<20)


class GPU:
    def __init__(self, live=False):
        self.live = live
        self.active = False
        self.latest = None
        self.on_frame = None
        self._suspended = None
        self.api = backend()
        self.cur = None
        self.contexts = {}
        self.stats = dict(calls=0,draws=0,readbacks=0,compute=0,presents=0,frames=0,renderer='')
        self.sync = {}
        self.maps = {}
        self.bulk = {}

    def create(self, obj, version, share=None):
        shared = share.fields['context'] if share else None
        pair = self.api.create(version,shared)
        if not pair:
            return 0
        self.contexts[obj] = pair
        obj.fields.update(version=version,group=share or Widget('EAGLSharegroup',fields={'context':pair[1]}),
                          arrays={},bindings={},sizes={},pack=4,unpack=4)
        return obj

    def activate(self, obj):
        surf,ctx = self.contexts[obj] if obj else (None,None)
        if not self.api.current(self.api.display,surf,surf,ctx):
            return False
        self.cur = obj
        if obj and not self.stats['renderer']:
            renderer = self.gl('glGetString',0x1F01).decode()
            if 'Metal' not in renderer or 'SwiftShader' in renderer:
                raise ValueError('Metal renderer unavailable')
            self.stats['renderer'] = renderer
        return True

    def suspend(self):
        """Detach EGL between requests. No context stays current on an HTTP worker."""
        self.active = True
        if self.cur:
            self._suspended = self.cur
            if not self.activate(None):
                raise ValueError('Failed to detach live Metal context')

    def resume(self):
        if self._suspended:
            if not self.activate(self._suspended):
                raise ValueError('Failed to reattach live Metal context')
            self._suspended = None

    def tick(self, image, seconds=1/60):
        """Advance actual guest callbacks, leaving a finished app on its last frame."""
        if not 0 < seconds <= 1:
            raise ValueError('Expected a live step of at most one second')
        if self.live and self.active and image.gpu is self:
            from .ios_services import drain
            deadline = getattr(image, 'virtual_time', 0) + round(seconds * 1e9)
            drain(image, deadline)
        return self.latest

    def publish(self, snapshot):
        w,h = snapshot.fields['size']
        encoded = png(w,h,snapshot.fields['pixels'])
        self.stats['frames'] += 1
        self.latest = self.stats['frames'], w, h, encoded
        if self.on_frame:
            self.on_frame(self.latest)

    def close(self):
        self.active = False
        self._suspended = None
        if not self.contexts:
            return
        self.activate(None)
        for surf,ctx in self.contexts.values():
            self.api.destroy(self.api.display,ctx)
            self.api.free(self.api.display,surf)
        self.contexts.clear()
        self.sync.clear()
        self.maps.clear()
        self.bulk.clear()

    def gl(self,name,*args):
        if not self.cur:
            raise ValueError(name+' without current context')
        result = self.api.gl(name,*args)
        self.stats['calls'] += 1
        if name.startswith('glDrawArrays'):
            self.stats['draws'] += 1
        elif name=='glReadPixels':
            self.stats['readbacks'] += 1
        return result

    def send(self,image,sel,r,v,params):
        obj = r[0]
        if sel=='setDrawableProperties:':
            obj.fields['drawable'] = r[2]
            return 0
        if sel=='setContentsScale:' and getattr(obj,'kind',None)=='CALayer':
            obj.fields['scale'] = double(v[0][0])
            return 0
        if obj=='EAGLContext':
            if sel=='setCurrentContext:':
                return int(self.activate(r[2]))
            if sel=='currentContext':
                return self.cur or 0
        if getattr(obj,'kind',None)=='EAGLContext':
            if sel in ('initWithAPI:','initWithAPI:sharegroup:'):
                return self.create(obj,r[2],r[3] if sel.endswith('sharegroup:') else None)
            if sel=='sharegroup':
                return obj.fields['group']
            if sel=='API':
                return obj.fields['version']
            if sel=='renderbufferStorage:fromDrawable:':
                layer = image.widget(r[3]).fields
                w,h = layer.get('frame',(0,0,*image.dimensions))[2:]
                scale = layer.get('scale',1)
                self.gl('glRenderbufferStorageOES' if obj.fields['version']==1 else 'glRenderbufferStorage',r[2],0x8058,bounded(round(w*scale),4096),bounded(round(h*scale),4096))
                return 1
            if sel.startswith('presentRenderbuffer:'):
                if self.cur is not obj:
                    return 0
                if self.live or self.on_frame:
                    viewport = (c.c_int*4)()
                    self.gl('glGetIntegerv',0x0ba2,viewport)
                    w,h = metal_views.sizes(*viewport[2:])
                    self.publish(metal_views.snapshot(self.gl,w,h))
                self.gl('glFlush')
                ok = self.api.swap(self.api.display,self.contexts[obj][0])
                self.stats['presents'] += int(bool(ok))
                return ok
        result = metal_compute.send(image,sel,r,v,params)
        if result is not NotImplemented and sel=='waitUntilCompleted':
            if metal_compute.send(image,'status',r,v,params)==4:
                self.stats['compute'] += 1
        if result is NotImplemented:
            return metal_views.send(image,sel,r,v,params)
        return result

    def extern(self,image,call,r,v,params):
        if call=='_objc_opt_respondsToSelector' and getattr(r[0],'kind',None)=='EAGLContext':
            return int(image.selector(r[1]) in ('presentRenderbuffer:', 'presentRenderbuffer:atTime:',
                                                'presentRenderbuffer:afterMinimumDuration:'))
        if call=='_malloc' and r[0]>8<<20:
            size = bounded(r[0],64<<20)
            address = image.next_addr
            image.next_addr += size+8
            self.bulk[address] = (size,None)
            return address
        if call=='_memset_pattern4' and r[0] in self.bulk:
            size,_ = self.bulk[r[0]]
            if size!=r[2] or size%4:
                raise ValueError('Expected a complete texture fill')
            self.bulk[r[0]] = size,copy_in(image,r[1],4).raw[:4]*(size//4)
            return 0
        if call=='_free' and isinstance(r[0],int) and r[0] in self.bulk:
            del self.bulk[r[0]]
            return 0
        if isinstance(call,str) and call.startswith('_gl') and call[1:] in SIGNATURES:
            return self.command(image,call[1:],r,v,params) or 0
        result = metal_compute.extern(image,call,r,v,params)
        if result is NotImplemented:
            return metal_views.extern(image,call,r,v,params)
        return result

    def command(self,image,name,r,v,params):
        if name=='glRenderbufferStorageMultisampleAPPLE':
            name = 'glRenderbufferStorageMultisample'
        if name=='glResolveMultisampleFramebufferAPPLE':
            w,h = self.cur.fields['samples']
            return self.gl('glBlitFramebuffer',0,0,w,h,0,0,w,h,0x4000,0x2600)
        if name=='glRenderbufferStorageMultisample':
            self.cur.fields['samples'] = r[3],r[4]
        if name.endswith('SyncAPPLE'):
            name = name[:-5]
        sig = SIGNATURES[name][1:]
        a = (list(r[:8])+list(params))[:len(sig)]
        if name=='glBlitFramebuffer':
            # Darwin packs the two trailing GLenum arguments into one stack slot.
            a[8:] = [params[0]&0xffffffff,params[0]>>32]
        if 'f' in sig:
            a = [struct.unpack('<f',struct.pack('<I',bits & 0xffffffff))[0] for bits,_ in v[:len(sig)]]
        if name=='glGetString':
            raw = self.gl(name,*a)
            if not raw:
                return 0
            if a[0]==0x1f03 and self.cur.fields['version']==2 and self.gl(name,0x1f02).startswith(b'OpenGL ES 3.'):
                raw = b' '.join(dict.fromkeys([*raw.split(),*gles_extensions.EXTENSIONS]))
            address = image.next_addr
            image.next_addr += (len(raw)+8)&~7
            copy_out(image,address,raw+b'\0')
            return address
        if name in ('glGetUniformLocation','glBindAttribLocation'):
            a[-1] = cstring(image,a[-1]).encode()
        elif name=='glShaderSource':
            sources = []
            for i in range(bounded(a[1],64)):
                src = read(image,a[2]+8*i)
                n = read(image,a[3]+4*i,4) if a[3] else 0xffffffff
                sources.append(cstring(image,src).encode() if n>=0x80000000 else copy_in(image,src,n).raw[:n])
            source = gles_extensions.translate(b''.join(sources))
            a[1:] = [1,(c.c_char_p*1)(source),None]
        elif name=='glUseProgram':
            self.gl(name,*a)
            location = self.gl('glGetUniformLocation',a[0],b'surfacePreviousColor') if a[0] else -1
            self.cur.fields['fetch'] = (a[0],location) if location>=0 else None
            return
        elif name.endswith('InfoLog'):
            buf = c.create_string_buffer(bounded(a[1]))
            size = c.c_int()
            self.gl(name,*a[:2],c.byref(size),buf)
            if a[2]:
                write(image,a[2],size.value,4)
            copy_out(image,a[3],buf.raw)
            return
        elif name.startswith('glGen') and name!='glGenerateMipmap' or (name.startswith('glGet') and name!='glGetError'):
            count = bounded(a[0],256) if name.startswith('glGen') else 1
            buf = (c.c_uint*max(count,1024))()
            self.gl(name,*a[:-1],buf)
            for i in range(count):
                write(image,a[-1]+4*i,buf[i],4)
            return
        elif name.startswith('glDelete') and sig=='ip' or name in ('glDiscardFramebufferEXT','glInvalidateFramebuffer','glDrawBuffers'):
            a[-1] = copy_in(image,a[-1],bounded(a[-2],256)*4)
        elif name=='glUniform4fv':
            a[2] = copy_in(image,a[2],bounded(a[1],256)*16)
        elif name=='glPixelStorei':
            if a[0] in (0x0d05,0x0cf5) and a[1] in (1,2,4,8):
                self.cur.fields['pack' if a[0]==0x0d05 else 'unpack'] = a[1]
        elif name=='glReadPixels':
            size = pixel_size(*a[2:6],self.cur.fields['pack'])
            buf = c.create_string_buffer(size)
            self.gl(name,*a[:6],buf)
            self.stats['pixel'] = list(buf.raw[:4])
            copy_out(image,a[6],buf.raw)
            return
        elif name in ('glTexImage2D','glCompressedTexImage2D'):
            size = a[6] if name=='glCompressedTexImage2D' else pixel_size(*a[3:5],*a[6:8],self.cur.fields['unpack'])
            if a[-1] in self.bulk:
                length,data = self.bulk[a[-1]]
                if size!=length or not data:
                    raise ValueError('Incomplete texture upload')
                a[-1] = data
            else:
                a[-1] = copy_in(image,a[-1],size)
        elif name=='glBindBuffer':
            self.cur.fields['bindings'][a[0]] = a[1]
        elif name=='glBufferData':
            self.cur.fields['sizes'][self.cur.fields['bindings'][a[0]]] = bounded(a[1])
            a[2] = copy_in(image,a[2],a[1])
        elif name in ('glVertexAttribPointer','glColorPointer','glVertexPointer'):
            key = (name,a[0] if name=='glVertexAttribPointer' else 0)
            if not self.cur.fields['bindings'].get(0x8892):
                width = a[1] if name=='glVertexAttribPointer' else a[0]
                typ = a[2] if name=='glVertexAttribPointer' else a[1]
                stride = a[-2] or width*{0x1406:4,0x1401:1,0x1402:2,0x140c:4}[typ]
                self.cur.fields['arrays'][key] = (a,stride,None)
                return
            else:
                self.cur.fields['arrays'].pop(key,None)
                a[-1] = c.c_void_p(bounded(a[-1]))
        elif name.startswith('glDrawArrays'):
            arrays = self.cur.fields['arrays']
            for key,(spec,stride,_) in arrays.items():
                buf = copy_in(image,spec[-1],(a[1]+a[2])*stride)
                arrays[key] = spec,stride,buf
                self.gl(key[0],*spec[:-1],buf)
            fetch = self.cur.fields.get('fetch')
            if fetch:
                return gles_extensions.draw_with_fetch(self.gl,*fetch,name,a)
        elif name.startswith('glMapBuffer'):
            size = a[2] if len(a)==4 else self.cur.fields['sizes'][self.cur.fields['bindings'][a[0]]]
            ptr = self.gl(name,*a)
            if not ptr:
                return 0
            addr = image.next_addr
            image.next_addr += bounded(size)+8
            self.maps[a[0]] = ptr,addr,size
            if len(a)==4 and a[3]&1:
                copy_out(image,addr,c.string_at(ptr,size))
            return addr
        elif name.startswith('glUnmapBuffer'):
            if a[0] in self.maps:
                ptr,addr,size = self.maps.pop(a[0])
                c.memmove(ptr,copy_in(image,addr,size),size)
        elif name.startswith('glFenceSync'):
            ptr = self.gl(name,*a)
            if not ptr:
                return 0
            addr = image.next_addr
            image.next_addr += 8
            self.sync[addr] = ptr
            return addr
        elif name.startswith(('glDeleteSync','glClientWaitSync')):
            a[0] = self.sync.pop(a[0]) if name.startswith('glDelete') else self.sync[a[0]]
        elif 'p' in sig:
            raise ValueError('Unsupported GLES transfer '+name)
        return self.gl(name,*a)

