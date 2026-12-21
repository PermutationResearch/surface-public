"""Opt-in Apple GPU integration test, using the pinned GPU Check IPA."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import os
from pathlib import Path
import sys
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app import builds, releases
from surface_app.pixels import geometry, decode


@unittest.skipUnless(sys.platform == 'darwin' and os.getenv('SURFACE_METAL') == '1',
                     'set SURFACE_METAL=1 on a Mac with ANGLE Metal')
class LiveRendering(unittest.TestCase):
    def test_guest_animation_across_workers(self):
        data,controller = releases.read('gpu')
        sim = builds.open_native(data,controller=controller,live=True)
        program = sim.program
        gpu = program.graphics
        self.addCleanup(gpu.close)
        self.assertTrue(gpu.active)
        frames = []
        shapes = set()
        def observe(frame):
            seq,w,h,png = frame
            self.assertEqual(geometry(png),(w,h))
            if (w,h) not in shapes:
                self.assertEqual(len(decode(png)),4*w*h)
                shapes.add((w,h))
            frames.append((seq,sha256(png).digest()))
        gpu.on_frame = observe
        draws = gpu.stats['draws']
        with ThreadPoolExecutor(max_workers=1) as worker:
            for i in range(1200):
                if not gpu.active:
                    break
                before = getattr(program,'virtual_time',0)
                if i%2:
                    frame = gpu.tick(program,1/30)
                else:
                    frame = worker.submit(gpu.tick,program,1/30).result()
                self.assertGreaterEqual(program.virtual_time,before)
                self.assertIs(gpu.latest,frame)
        self.assertFalse(gpu.active,'guest callbacks never finished')
        sim.refresh()
        report = ' '.join(node.get('label','') for node in sim.nodes)
        self.assertIn('83 of 83 · 83 pass · 0 fail', report)
        self.assertIn('Metal',gpu.stats['renderer'])
        self.assertGreater(gpu.stats['draws'],draws)
        self.assertGreater(len(shapes),1)
        self.assertGreater(len(set(digest for _,digest in frames)),10)
        self.assertEqual([i for i,_ in frames],list(range(frames[0][0],gpu.latest[0]+1)))
        self.assertEqual(gpu.tick(program),gpu.latest)
        print(gpu.stats, 'distinct PNGs',len(set(digest for _,digest in frames)), 'dimensions',sorted(shapes))


if __name__=='__main__':
    unittest.main()
