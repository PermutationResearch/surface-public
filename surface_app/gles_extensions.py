"""iOS GLES compatibility for the pinned apps' ES2 extension calls."""
import ctypes as c
import re

# ES 3 provides core fences and separate read/draw framebuffers. The guest
# calls the APPLE entry points, translated in GPU.command. Single-target
# framebuffer fetch is lowered to a GPU snapshot immediately before drawing.
EXTENSIONS = (b'GL_APPLE_sync', b'GL_APPLE_framebuffer_multisample',
              b'GL_EXT_shader_framebuffer_fetch')
DIRECTIVE = re.compile(rb'(?m)^\s*#extension\s+GL_EXT_shader_framebuffer_fetch\s*:\s*(require|enable)\s*$')
FETCH = re.compile(rb'\bgl_LastFragData\s*\[\s*0\s*\]')


def translate(source):
    """ES 1.00 shaders reading color attachment zero, no overlapping primitives."""
    if not DIRECTIVE.search(source):
        return source
    declarations = (b'\nuniform lowp sampler2D surfacePreviousColor;\n'
                    b'uniform highp vec2 surfaceFramebufferSize;\n')
    sample = b'texture2D(surfacePreviousColor, gl_FragCoord.xy / surfaceFramebufferSize)'
    return FETCH.sub(sample,DIRECTIVE.sub(declarations,source))


def draw_with_fetch(gl,program,location,draw,args):
    # The ES2 client renders to a single-sample full-viewport color target.
    viewport = (c.c_int*4)()
    gl('glGetIntegerv',0x0ba2,viewport)
    x,y,w,h = viewport
    if x or y or not 0<w<=4096 or not 0<h<=4096:
        raise ValueError('Framebuffer fetch requires a full viewport')
    active,previous,texture = c.c_int(),c.c_int(),c.c_uint()
    gl('glGetIntegerv',0x84e0,c.byref(active))
    gl('glActiveTexture',0x84c0+7)
    gl('glGetIntegerv',0x8069,c.byref(previous))
    gl('glGenTextures',1,c.byref(texture))
    try:
        gl('glBindTexture',0x0de1,texture.value)
        for param in (0x2800,0x2801):
            gl('glTexParameteri',0x0de1,param,0x2600)
        gl('glCopyTexImage2D',0x0de1,0,0x1908,0,0,w,h,0)
        gl('glUniform1i',location,7)
        size = gl('glGetUniformLocation',program,b'surfaceFramebufferSize')
        gl('glUniform2f',size,w,h)
        return gl(draw,*args)
    finally:
        gl('glBindTexture',0x0de1,previous.value)
        gl('glDeleteTextures',1,c.byref(texture))
        gl('glActiveTexture',active.value)
