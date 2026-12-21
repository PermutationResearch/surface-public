"""Run unmodified local release builds in Surface, offline. Requires Chrome."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Failure
from surface_app.transports import geometry

INPUTS = Path(sys.argv.pop(1))


class Packages(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.app = Application(folder.name,'off',None)
        self.addCleanup(self.app.close)

    def run_build(self, filename, steps):
        upload = (INPUTS / filename).read_bytes()
        entry = self.app.route('POST',['builds'],upload)
        os_name = 'ios' if filename.endswith('.ipa') else 'android'
        self.assertEqual(entry['package']['platform'], os_name)
        prefix = ['sessions',entry['id']]

        def get(path):
            return self.app.route('GET',prefix+path.split('/'),{})

        before = get('frames/0.png')[1]
        self.assertEqual(geometry(before),(390,844))
        result = self.app.route('POST',prefix+['actions'],dict(actions=steps))
        self.assertTrue(result['ok'],result)
        self.assertEqual(result['done'],len(steps))
        after = get('screenshot.png')[1]
        self.assertNotEqual(before,after)
        self.assertEqual(get('frames/0.png')[1],before)
        self.assertGreater(len(self.app.snapshot()['sessions'][0]['frame_ids']),1)
        print(filename, 'visible layers',len(get('tree')['nodes']), 'unsupported',get('tree')['unsupported'], flush=True)
        self.app.route('DELETE',prefix,{})
        self.assertEqual(self.app.snapshot()['sessions'],[])

    def test_settings(self):
        for ext in ['apk','ipa']:
            with self.subTest(platform=ext):
                self.run_build('Mori.'+ext,[
                    dict(type='wait',contains='Open settings'),
                    dict(type='tap', query=dict(label='Open settings')),
                    dict(type='wait',contains='Look & feel'),
                    dict(type='tap', query=dict(label='General')),
                    dict(type='wait',contains='Language')])

    def test_search_and_input(self):
        for ext in ['apk','ipa']:
            with self.subTest(platform=ext):
                self.run_build('musike.'+ext,[
                    dict(type='wait',contains='Search music'),
                    dict(type='tap',query=dict(label='Search music')),
                    dict(type='wait',contains='Songs, artists'),
                    dict(type='type',query=dict(role='TextInput'),text='test track'),
                    dict(type='wait',contains='test track'),
                    dict(type='backspace'),dict(type='assert',query=dict(label='test trac')),
                    dict(type='tap',query=dict(label='Library')),
                    dict(type='wait',query=dict(role='h1',label='Library')),
                    dict(type='tap',query=dict(label='New')),
                    dict(type='type',query=dict(role='TextInput'),text='Surface Roadtrip'),
                    dict(type='tap',query=dict(label='Create')),
                    dict(type='wait',contains='Surface Roadtrip'),
                    dict(type='reload'),
                    dict(type='wait',contains='Surface Roadtrip')])

    def test_configuration(self):
        for ext in ['apk','ipa']:
            with self.subTest(platform=ext):
                self.run_build('shazarr.'+ext,[
                    dict(type='wait',contains='Configuration'),
                    dict(type='tap',query=dict(label='Configuration')),
                    dict(type='wait',contains='Lidarr'),
                    dict(type='tap',query=dict(label='Tidarr')),
                    dict(type='wait',contains='URL')])


if __name__=='__main__':
    unittest.main()
