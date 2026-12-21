"""Run registered React Native components unchanged in the standalone CLI."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))


@unittest.skipUnless((ROOT/'rn-host/node_modules/react').is_dir(),'run npm ci inside rn-host')
class Source(unittest.TestCase):
    def render(self,screen,*events,program=None):
        path = ROOT/'rn-host/examples'/screen
        with tempfile.TemporaryDirectory() as folder:
            png = Path(folder)/'last.png'
            command = [ROOT/'surface','source',path,'--platform','ios','--png',png]
            for event in events:
                command.extend(['--event',event])
            env = dict(os.environ,SURFACE_BIN=str(program)) if program else None
            result = subprocess.run(command,cwd=folder,capture_output=True,text=True,timeout=25,env=env)
            self.assertEqual(result.returncode,0,result.stderr)
            raw = png.read_bytes()
            self.assertEqual(raw[:8],b'\x89PNG\r\n\x1a\n')
            self.picture = raw
            return json.loads(result.stdout)

    def colours(self):
        from surface_app.pixels import decode
        data = decode(self.picture)
        return len({bytes(data[i:i+4]) for i in range(0,len(data),4)})

    def test_handlers_observe_prior_updates(self):
        result = self.render('Tickets.jsx','press:New request','press:New request')
        self.assertEqual([x['event'] for x in result['frames']],['mount','press:New request','press:New request'])
        for n,frame in enumerate(result['frames'],3):
            self.assertIn(f'Tickets ({n})',frame['labels'])
        self.assertIn('Tickets (5)',[n['label'] for n in result['tree']])

    def test_picture_comes_from_the_surface_renderer(self):
        program = Path(os.getenv('SURFACE_BIN') or Path.home()/'.local/bin/surface')
        probe = subprocess.run([program,'render'],capture_output=True,text=True) if program.is_file() else None
        if probe is None or 'usage:' in probe.stderr:
            self.skipTest('build the Surface CLI with render and set SURFACE_BIN')
        result = self.render('Tickets.jsx','press:New request',program=program)
        self.assertEqual(result['renderer'],'surface')
        self.assertGreater(self.colours(),100,'typeset, anti-aliased text, not block letters')

    def test_without_the_renderer_the_preview_says_so(self):
        result = self.render('Tickets.jsx',program=ROOT/'no-such-surface')
        self.assertEqual(result['renderer'],'preview')
        self.assertLess(self.colours(),32)

    def test_type(self):
        result = self.render('Search.jsx','type:f0=leak')
        self.assertIn('Filter: leak',result['frames'][-1]['added'])
        self.assertIn('No filter',result['frames'][-1]['removed'])


if __name__=='__main__':
    unittest.main()
