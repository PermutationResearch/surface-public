"""Opt-in, one-dimensional Metal compute for weak-linked iOS clients.

Only this reviewed kernel has a known memory access pattern. Compile the
app's source after an exact check and bound its grid to the supplied buffer.
"""
import ctypes as c
from functools import lru_cache
import os
import sys
from weakref import finalize

from .arm_memory import read, write
from .ios_services import cstring

_SOURCE = """#include <metal_stdlib>
using namespace metal;
kernel void add_one(device float *values [[buffer(0)]], uint i [[thread_position_in_grid]]) {
\tvalues[i] = values[i] + 1.0;
}
"""
_P = c.c_void_p
_U = c.c_size_t


class _Size(c.Structure):
    _fields_ = [('width', _U), ('height', _U), ('depth', _U)]


def _bind(lib, name, result, *args):
    return c.CFUNCTYPE(result, *args)((name, lib))


class _Metal:
    def __init__(self):
        self.objc = c.CDLL('/usr/lib/libobjc.A.dylib')
        metal = c.CDLL('/System/Library/Frameworks/Metal.framework/Metal')
        self.device = _bind(metal, 'MTLCreateSystemDefaultDevice', _P)
        self.devices = _bind(metal, 'MTLCopyAllDevices', _P)
        self.selector = _bind(self.objc, 'sel_registerName', _P, c.c_char_p)
        self.nsstring = _bind(self.objc, 'objc_getClass', _P, c.c_char_p)(b'NSString')
        self.retain = _bind(self.objc, 'objc_retain', _P, _P)
        self.release = _bind(self.objc, 'objc_release', None, _P)
        self.push = _bind(self.objc, 'objc_autoreleasePoolPush', _P)
        self.pop = _bind(self.objc, 'objc_autoreleasePoolPop', None, _P)

    def msg(self, obj, name, result=_P, *args):
        send = _bind(self.objc, 'objc_msgSend', result, _P, _P, *map(type, args))
        return send(obj, self.selector(name), *args)

    def string(self, value):
        return _P(self.msg(self.nsstring, b'stringWithUTF8String:', _P,
                           c.c_char_p(value.encode('utf8'))))


@lru_cache(maxsize=1)
def _metal():
    return _Metal()


class _Handle:
    """An opaque guest value owning one native reference."""
    def __init__(self, kind, ptr):
        self.kind = kind
        self.ptr = _P(ptr)
        finalize(self, _metal().release, ptr)


def _owned(kind, ptr):
    return _Handle(kind, ptr) if ptr else 0


def _require(obj, kind):
    if not isinstance(obj, _Handle) or obj.kind != kind:
        raise ValueError('Expected a Metal ' + kind)
    return obj


def extern(image, call, r, v, params):
    if sys.platform != 'darwin' or os.getenv('SURFACE_METAL') != '1':
        return NotImplemented
    # Only resolve weak functions. The direct import belongs to a separate
    # renderer whose textures and render-pass APIs aren't supported yet.
    if call == '_dlsym':
        symbol = cstring(image, r[1])
        if symbol in ('MTLCopyAllDevices', 'MTLCreateSystemDefaultDevice'):
            return 'metal.' + symbol
    if call not in ('metal.MTLCopyAllDevices', 'metal.MTLCreateSystemDefaultDevice'):
        return NotImplemented
    m = _metal()
    pool = m.push()
    try:
        if call == 'metal.MTLCreateSystemDefaultDevice':
            return _owned('device', m.device())
        devices = m.devices()
        try:
            return [_owned('device', m.retain(m.msg(devices, b'objectAtIndex:', _P, _U(i))))
                    for i in range(m.msg(devices, b'count', _U))]
        finally:
            m.release(devices)
    finally:
        m.pop(pool)


def _size(image, address):
    values = [read(image, address + 8*i) for i in range(3)]
    if values[1:] != [1, 1] or not 0 < values[0] <= 16384:
        raise ValueError('Expected a bounded one-dimensional Metal grid')
    return _Size(*values)


def send(image, selector, r, v, params):
    if not isinstance(r[0], _Handle) or os.getenv('SURFACE_METAL') != '1':
        return NotImplemented
    m = _metal()
    pool = m.push()
    try:
        return _message(m, image, selector, r[0], r[2], r[3], r[4])
    finally:
        m.pop(pool)


def _message(m, image, sel, obj, a, b, d):
    ptr = obj.ptr
    if obj.kind == 'device':
        if sel == 'name':
            return m.msg(m.msg(ptr, b'name'), b'UTF8String', c.c_char_p).decode()
        if sel == 'supportsFamily:':
            return int(m.msg(ptr, b'supportsFamily:', c.c_bool, _U(a)))
        if sel == 'newLibraryWithSource:options:error:':
            source = image.text(a)
            if source != _SOURCE or b:
                raise ValueError('Unsupported Metal kernel or compile options')
            error = _P()
            lib = m.msg(ptr, b'newLibraryWithSource:options:error:', _P,
                        m.string(source), _P(), c.pointer(error))
            if d and error.value:
                write(image, d, _owned('error', m.retain(error.value)))
            return _owned('library', lib)
        if sel == 'newComputePipelineStateWithFunction:error:':
            error = _P()
            state = m.msg(ptr, b'newComputePipelineStateWithFunction:error:', _P,
                          _require(a, 'function').ptr, c.pointer(error))
            if b and error.value:
                write(image, b, _owned('error', m.retain(error.value)))
            return _owned('pipeline', state)
        if sel == 'newBufferWithBytes:length:options:':
            if d or not 0 < b <= 65536 or b % 4 or a % 4:
                raise ValueError('Expected a bounded shared float buffer')
            data = (c.c_uint32 * (b//4))(*(read(image, a+i, 4) for i in range(0, b, 4)))
            buf = _owned('buffer', m.msg(ptr, b'newBufferWithBytes:length:options:', _P,
                                         c.cast(data, _P), _U(b), _U(0)))
            if buf:
                buf.length = b
                buf.address = image.next_addr
                image.next_addr += (b+15) & ~15
            return buf
        if sel == 'newCommandQueue':
            return _owned('queue', m.msg(ptr, b'newCommandQueue'))
    elif obj.kind == 'library' and sel == 'newFunctionWithName:':
        name = image.text(a)
        if name != 'add_one':
            return 0
        return _owned('function', m.msg(ptr, b'newFunctionWithName:', _P, m.string(name)))
    elif obj.kind == 'queue' and sel == 'commandBuffer':
        command = _owned('command', m.retain(m.msg(ptr, b'commandBuffer')))
        if command:
            command.phase = 'new'
        return command
    elif obj.kind == 'command':
        if sel == 'computeCommandEncoder' and obj.phase == 'new':
            encoder = _owned('encoder', m.retain(m.msg(ptr, b'computeCommandEncoder')))
            if encoder:
                encoder.command = obj
                obj.phase = 'encoding'
            return encoder
        if sel == 'commit' and obj.phase == 'encoded':
            m.msg(ptr, b'commit', None)
            obj.phase = 'submitted'
            return 0
        if sel == 'waitUntilCompleted' and obj.phase == 'submitted':
            m.msg(ptr, b'waitUntilCompleted', None)
            return 0
        if sel == 'status':
            return m.msg(ptr, b'status', _U)
        if sel == 'error':
            return _owned('error', m.retain(m.msg(ptr, b'error')))
    elif obj.kind == 'encoder' and obj.command.phase == 'encoding':
        if sel == 'setComputePipelineState:':
            obj.pipeline = _require(a, 'pipeline')
            m.msg(ptr, b'setComputePipelineState:', None, a.ptr)
            return 0
        if sel == 'setBuffer:offset:atIndex:' and not b and not d:
            obj.buffer = _require(a, 'buffer')
            m.msg(ptr, b'setBuffer:offset:atIndex:', None, a.ptr, _U(0), _U(0))
            return 0
        if sel == 'dispatchThreadgroups:threadsPerThreadgroup:':
            groups, threads = _size(image, a), _size(image, b)
            if not hasattr(obj, 'buffer') or not hasattr(obj, 'pipeline'):
                raise ValueError('Missing Metal buffer or pipeline')
            if (groups.width * threads.width * 4 > obj.buffer.length or
                    threads.width > m.msg(obj.pipeline.ptr, b'maxTotalThreadsPerThreadgroup', _U)):
                raise ValueError('Metal dispatch exceeds buffer or pipeline limits')
            m.msg(ptr, b'dispatchThreadgroups:threadsPerThreadgroup:', None, groups, threads)
            obj.command.phase = 'dispatched'
            return 0
    elif obj.kind == 'encoder' and obj.command.phase == 'dispatched' and sel == 'endEncoding':
        m.msg(ptr, b'endEncoding', None)
        obj.command.phase = 'encoded'
        return 0
    elif obj.kind == 'buffer' and sel == 'contents':
        words = (c.c_uint32 * (obj.length//4)).from_address(m.msg(ptr, b'contents'))
        for index, word in enumerate(words):
            write(image, obj.address + 4*index, word, 4)
        return obj.address
    elif obj.kind == 'error' and sel == 'localizedDescription':
        return m.msg(m.msg(ptr, b'localizedDescription'), b'UTF8String', c.c_char_p).decode()
    return NotImplemented
