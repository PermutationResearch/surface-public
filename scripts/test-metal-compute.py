"""Run with SURFACE_METAL=1 on macOS to include native readback checks."""
import os
from pathlib import Path
import struct
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app import metal_compute
from surface_app.arm_memory import HEAP, read, write


def message(image, obj, selector, *args):
    result = metal_compute.send(image, selector, [obj, selector, *args, 0, 0, 0], [], ())
    if result is NotImplemented:
        raise AssertionError('Unhandled Metal selector ' + selector)
    return result


def external(image, name, *args):
    return metal_compute.extern(image, name, list(args), [], ())


class LookupTests(unittest.TestCase):
    def test_opt_out(self):
        with patch.dict(os.environ, SURFACE_METAL='0'):
            self.assertIs(external(None, '_dlsym', -2, 'MTLCreateSystemDefaultDevice'), NotImplemented)

    def test_preserves_other_services(self):
        with patch.dict(os.environ, SURFACE_METAL='1'):
            self.assertIs(external(None, '_dlsym', -2, 'otherFunction'), NotImplemented)
            self.assertIs(external(None, '_MTLCreateSystemDefaultDevice'), NotImplemented)


@unittest.skipUnless(sys.platform == 'darwin' and os.getenv('SURFACE_METAL') == '1',
                     'requires opted-in Metal hardware')
class ComputeTests(unittest.TestCase):
    def setUp(self):
        self.image = SimpleNamespace(memory={}, next_addr=HEAP+1024, text=str)
        lookup = external(self.image, '_dlsym', -2, 'MTLCreateSystemDefaultDevice')
        self.assertIsNot(lookup, NotImplemented)
        self.device = external(self.image, lookup)
        self.assertTrue(self.device, 'No Metal device')

    def test_unsupported_source(self):
        with self.assertRaisesRegex(ValueError, 'Unsupported Metal kernel'):
            message(self.image, self.device, 'newLibraryWithSource:options:error:', 'unreviewed', 0, 0)

    def test_dispatch_and_readback(self):
        image = self.image
        library = message(image, self.device, 'newLibraryWithSource:options:error:',
                          metal_compute._SOURCE, 0, 0)
        function = message(image, library, 'newFunctionWithName:', 'add_one')
        pipeline = message(image, self.device, 'newComputePipelineStateWithFunction:error:', function, 0)
        values = [-17.5, 4.25, 1.5, 7.0, 8.5]
        data = struct.pack('<5f', *values)
        for i, byte in enumerate(data):
            write(image, HEAP+i, byte, 1)
        buf = message(image, self.device, 'newBufferWithBytes:length:options:', HEAP, len(data), 0)
        queue = message(image, self.device, 'newCommandQueue')
        command = message(image, queue, 'commandBuffer')
        encoder = message(image, command, 'computeCommandEncoder')
        message(image, encoder, 'setComputePipelineState:', pipeline)
        message(image, encoder, 'setBuffer:offset:atIndex:', buf, 0, 0)
        groups, threads = HEAP+32, HEAP+56
        for i, value in enumerate((3, 1, 1, 2, 1, 1)):
            write(image, groups+8*i, value)
        dispatch = 'dispatchThreadgroups:threadsPerThreadgroup:'
        with self.assertRaisesRegex(ValueError, 'exceeds buffer'):
            message(image, encoder, dispatch, groups, threads)
        write(image, groups, 2)
        message(image, encoder, dispatch, groups, threads)
        message(image, encoder, 'endEncoding')
        message(image, command, 'commit')
        message(image, command, 'waitUntilCompleted')
        self.assertEqual(message(image, command, 'status'), 4)
        addr = message(image, buf, 'contents')
        result = bytes(read(image, addr+i, 1) for i in range(len(data)))
        self.assertEqual(struct.unpack('<5f', result), (-16.5, 5.25, 2.5, 8.0, 8.5))
        self.assertEqual(data, bytes(read(image, HEAP+i, 1) for i in range(len(data))))


if __name__ == '__main__':
    unittest.main()
