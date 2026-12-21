"""Typed EGL/GLES bindings for the Metal renderer in ANGLE."""
import ctypes as c
import os
from functools import lru_cache
from pathlib import Path

P, U, I, F, S = c.c_void_p, c.c_uint, c.c_int, c.c_float, c.c_char_p
TYPES = dict(p=P, u=U, i=I, f=F, s=S, z=c.c_ssize_t, q=c.c_uint64, b=c.c_ubyte)
# Return type (v for void), then arguments. Only these procedures are callable.
SIGNATURES = {}
for signature, names in {
    'v': 'Finish Flush LoadIdentity ResolveMultisampleFramebufferAPPLE',
    'vu': 'ActiveTexture BindVertexArray BindVertexArrayOES Clear ClearStencil CompileShader DeleteProgram DeleteShader DepthFunc Disable DisableClientState DisableVertexAttribArray Enable EnableClientState EnableVertexAttribArray EndQuery EndQueryEXT GenerateMipmap LinkProgram MatrixMode ReadBuffer UseProgram',
    'vuu': 'AttachShader BeginQuery BeginQueryEXT BindBuffer BindFramebuffer BindFramebufferOES BindRenderbuffer BindRenderbufferOES BindTexture BlendFunc PixelStorei Uniform1i VertexAttribDivisor',
    'vuuu': 'DrawArrays StencilFunc StencilOp TexParameteri',
    'vuuuu': 'DrawArraysInstanced FramebufferRenderbuffer FramebufferRenderbufferOES RenderbufferStorage RenderbufferStorageOES Scissor Viewport',
    'vuuuuu': 'FramebufferTexture2D RenderbufferStorageMultisample RenderbufferStorageMultisampleAPPLE',
    'vuuuuuuuuuu': 'BlitFramebuffer',
    'viff':'Uniform2f', 'vuuuuuuuu':'CopyTexImage2D',
    'vf':'ClearDepthf', 'vffff':'ClearColor', 'viffff':'Uniform4f', 'vffffff':'Orthof',
    'vbbbb':'ColorMask', 'vuus':'BindAttribLocation', 'ius':'GetUniformLocation',
    'vuzpu':'BufferData', 'vuuup':'ColorPointer VertexPointer',
    'vuuubup':'VertexAttribPointer', 'vuuuuuuuup':'TexImage2D', 'vuuuuuuup':'CompressedTexImage2D',
    'u':'CreateProgram GetError', 'uu':'CheckFramebufferStatus CheckFramebufferStatusOES CreateShader',
    'bu':'IsTexture IsVertexArray IsVertexArrayOES UnmapBuffer UnmapBufferOES',
    'vup':'GetIntegerv DrawBuffers', 'vuup':'DiscardFramebufferEXT GetProgramiv GetQueryObjectuiv GetQueryObjectuivEXT GetRenderbufferParameteriv GetRenderbufferParameterivOES GetShaderiv InvalidateFramebuffer Uniform4fv',
    'vuupp':'GetProgramInfoLog GetShaderInfoLog ShaderSource', 'su':'GetString',
    'vuuuuuup':'ReadPixels', 'puzzu':'MapBufferRange', 'puu':'MapBufferOES FenceSync FenceSyncAPPLE',
    'vp':'DeleteSync DeleteSyncAPPLE', 'upuq':'ClientWaitSync ClientWaitSyncAPPLE',
}.items():
    SIGNATURES.update({'gl'+name:signature for name in names.split()})
for family in 'Buffers Framebuffers FramebuffersOES Queries QueriesEXT Renderbuffers RenderbuffersOES Textures VertexArrays VertexArraysOES'.split():
    for op in ('Gen','Delete'):
        SIGNATURES['gl'+op+family] = 'vip'


def attrs(*values):
    return (I*(len(values)+1))(*values,0x3038)


def bind(lib,name,ret,*args):
    f = getattr(lib,name)
    f.restype, f.argtypes = ret, args
    return f


class Angle:
    def __init__(self):
        root = Path(os.environ.get('SURFACE_ANGLE_DIR',
            '/Applications/Cursor.app/Contents/Frameworks/Electron Framework.framework/Libraries'))
        self.gles = c.CDLL(str(root/'libGLESv2.dylib'))
        e = self.egl = c.CDLL(str(root/'libEGL.dylib'))
        self.proc = bind(e,'eglGetProcAddress',P,S)
        platform = self.proc(b'eglGetPlatformDisplayEXT')
        if not platform:
            raise RuntimeError('ANGLE platform display unavailable')
        # EGL_PLATFORM_ANGLE_ANGLE, EGL_PLATFORM_ANGLE_TYPE_ANGLE, ...TYPE_METAL_ANGLE
        self.display = c.CFUNCTYPE(P,U,P,P)(platform)(0x3202,None,attrs(0x3203,0x3489))
        if not self.display or not bind(e,'eglInitialize',U,P,P,P)(self.display,None,None):
            raise RuntimeError('Unable to initialize ANGLE Metal display')
        self.choose = bind(e,'eglChooseConfig',U,P,P,P,I,P)
        self.pbuffer = bind(e,'eglCreatePbufferSurface',P,P,P,P)
        self.context = bind(e,'eglCreateContext',P,P,P,P,P)
        self.current = bind(e,'eglMakeCurrent',U,P,P,P,P)
        self.swap = bind(e,'eglSwapBuffers',U,P,P)
        self.destroy = bind(e,'eglDestroyContext',U,P,P)
        self.free = bind(e,'eglDestroySurface',U,P,P)
        self.functions = {}

    def create(self,version,share):
        cfg,count = P(),I()
        config = attrs(0x3033,1,0x3040,{1:1,2:4,3:64}[version],0x3021,8,0x3024,8,0x3023,8,0x3022,8)
        if not self.choose(self.display,config,c.byref(cfg),1,c.byref(count)) or not count.value:
            return None
        surf = self.pbuffer(self.display,cfg,attrs(0x3057,64,0x3056,64))
        if not surf:
            return None
        ctx = self.context(self.display,cfg,share,attrs(0x3098,version))
        if not ctx:
            self.free(self.display,surf)
            return None
        return surf,ctx

    def gl(self,name,*args):
        if name not in self.functions:
            sig = SIGNATURES[name]
            addr = self.proc(name.encode())
            if not addr:
                raise ValueError('ANGLE does not export '+name)
            self.functions[name] = c.CFUNCTYPE(TYPES.get(sig[0]),*(TYPES[t] for t in sig[1:]))(addr)
        return self.functions[name](*args)


@lru_cache(maxsize=1)
def backend():
    return Angle()

