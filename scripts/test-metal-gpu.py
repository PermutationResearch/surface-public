"""End-to-end tests of real release code. Run on a Mac with SURFACE_METAL=1."""
import os
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app.builds import open_native
from surface_app.releases import read


def tap(sim, label):
    sim.step(dict(type='tap', query=dict(label=label, role='Button')))


def labels(sim):
    return ' '.join(node['label'] for node in sim.nodes if node['label'])


@unittest.skipUnless(os.getenv('SURFACE_METAL') == '1', 'requires Metal')
class MetalReleases(unittest.TestCase):
    def verify_run(self, sim):
        text = labels(sim)
        self.assertIn('83 of 83 · 83 pass · 0 fail · 0 crashed · 0 hung · 0 skip', text)
        stats = sim.native['gpu']
        self.assertIn('Metal Renderer', stats['renderer'])
        self.assertGreater(stats['draws'], 0)
        self.assertGreater(stats['readbacks'], 0)
        self.assertGreater(stats['presents'], 0)
        self.assertGreater(stats['compute'], 0)
        print(sim.name, stats, flush=True)

    def test_system_gpu_and_sibling_tabs(self):
        sim = open_native(read('system')[0])
        tap(sim, 'Run')
        self.verify_run(sim)
        for title, result in [('Effects','scenario: fps'), ('Pixels','Run again')]:
            sim.step(dict(type='tab', index=sim.native['tabs'].index(title)))
            tap(sim, 'Run')
            self.assertIn(result, labels(sim))

    def test_standalone_repeat(self):
        sim = open_native(read('gpu')[0])
        self.verify_run(sim)
        first = sim.native['gpu']['readbacks']
        tap(sim, 'Run again')
        self.verify_run(sim)
        self.assertGreater(sim.native['gpu']['readbacks'], first)


if __name__ == '__main__':
    unittest.main()
