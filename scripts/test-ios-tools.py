"""Run pinned native IPAs in Surface and check guest callbacks and device limits."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app.builds import open_native
from surface_app.releases import read


class NativeTools(unittest.TestCase):
    def launch(self, key):
        data, controller = read(key)
        self.assertIsNone(controller)
        self.sim = open_native(data)
        self.assertEqual(self.sim.native['engine'], 'ARM64 · UIKit')
        return self.labels()

    def labels(self):
        return ' '.join(node['label'] for node in self.sim.nodes if node['label'])

    def tap(self, label):
        self.sim.step(dict(type='tap', query=dict(label=label)))
        return self.labels()

    def test_gpu_reports_missing_contexts_and_repeats(self):
        for labels in (self.launch('gpu'), self.tap('Run again')):
            self.assertIn('83 of 83', labels)
            self.assertIn('0 pass', labels)
            self.assertIn('no OpenGL ES1 context', labels)
        self.assertIn('es2.depth', self.tap('Next rows'))

    def test_sensor_pagination_and_permissions(self):
        self.assertIn('Accelerometer', self.launch('sensor'))
        for expected in ('Location · no permission', 'Microphone · not available',
                         'Device orientation', 'Haptics · not available'):
            self.assertIn(expected, self.tap('Next rows'))
        self.assertIn('Device orientation', self.tap('Previous rows'))

    def test_terminal_guest_commands_and_session_isolation(self):
        self.assertIn('Session 1',self.launch('terminal'))
        def command(line):
            self.sim.step(dict(type='type',text=line))
            self.sim.step(dict(type='enter'))
            return self.labels()
        self.assertIn('Hello Surface',command('echo Hello Surface'))
        command('cd /')
        self.assertIn('guest  tmp',command('ls'))
        self.assertIn('command unavailable',command('unknown'))
        self.assertIn('Session 2',self.tap('New session'))
        self.assertIn('/guest',command('pwd'))
        self.assertNotIn('Hello Surface',self.labels())


if __name__ == '__main__':
    unittest.main()
