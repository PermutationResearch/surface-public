"""Exercise compiled native apps through the same session API as Builds."""
from pathlib import Path
from io import BytesIO
from zipfile import ZipFile
import json
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from surface_app.application import Application
from surface_app.httpd import Failure

INPUTS = Path(sys.argv.pop(1))
SCRIPT = json.loads((ROOT/'scripts/native-apps/split.json').read_text())


class NativeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.app = Application(tmp.name, 'off', None)
        self.addCleanup(self.app.close)

    def launch(self, suffix):
        data = (INPUTS/('Split.'+suffix)).read_bytes()
        row = self.app.route('POST', ['builds'], data)
        self.assertNotIn('package', row)
        self.assertEqual(row['native']['platform'], 'Android' if suffix=='apk' else 'iOS')
        return ['sessions',row['id']]

    def act(self, path, *actions):
        out = self.app.route('POST', path+['actions'], dict(actions=list(actions)))
        self.assertTrue(out['ok'], out)
        self.assertEqual(out['done'], len(actions))

    def test_calculations(self):
        for suffix in ('apk','ipa'):
            path = self.launch(suffix)
            for bill, count, tip in [(125,4,18),(97,2,18),(5,1,20),(1,3,18),(3512,56,15),(999999,1,20)]:
                with self.subTest(suffix=suffix,bill=bill):
                    cents = (bill*(100+tip)+count//2)//count
                    first, second = SCRIPT['actions'][:2]
                    self.act(path, dict(type='tap',query={'label':'Clear'}),
                             dict(first,text=str(bill)),dict(second,text=str(count)),
                             dict(type='tap',query={'label':f'Split with {tip}% tip'}),
                             dict(type='assert',contains=f'${cents//100}.{cents%100:02} per person'))

    def test_empty_fields_and_invalid_input(self):
        for suffix in ('apk','ipa'):
            path = self.launch(suffix)
            self.act(path, SCRIPT['actions'][2],dict(type='assert',contains='Enter a bill'))
            response = self.app.route('POST', path+['actions'],dict(SCRIPT['actions'][0],text='a'))
            self.assertFalse(response['ok'])

    def test_frames_and_isolation(self):
        for suffix in ('apk','ipa'):
            path, other = self.launch(suffix), self.launch(suffix)
            self.act(path,*SCRIPT['actions'])
            ids = self.app.route('GET', path, {})['frame_ids']
            self.assertEqual(len(ids),4)
            self.act(path,dict(type='tap',query={'label':'Clear'}))
            frame = self.app.route('GET', path+['frames',ids[-1]],{})
            self.assertIn('$36.88 per person',[n['label'] for n in frame['nodes']])
            self.assertEqual(self.app.route('GET', other+['recording'],{})['actions'],[])
            self.assertEqual(self.app.route('GET', other+['screenshot.png'],{}),
                             self.app.route('GET', path+['screenshot.png'],{}))

    def test_native_only_ignores_bundled_html(self):
        for suffix, prefix in [('apk','assets/'),('ipa','Payload/Split.app/')]:
            build = BytesIO((INPUTS/('Split.'+suffix)).read_bytes())
            with ZipFile(build, 'a') as archive:
                archive.writestr(prefix+'www/index.html', '<p>Web fallback</p>')
            row = self.app.route('POST', ['builds','native'], build.getvalue())
            self.act(['sessions',row['id']], *SCRIPT['actions'])

    def test_compiled_layout(self):
        row = self.app.route('POST', ['builds','native'], (INPUTS/'Tally.apk').read_bytes())
        script = json.loads((ROOT/'scripts/native-apps/tally.json').read_text())
        self.act(['sessions',row['id']], *script['actions'])

    def test_invalid_builds(self):
        for data in (b'broken',b'dex\n035\0',b'PK',b'x'*(8*1024*1024+1)):
            with self.assertRaises(Failure):
                self.app.route('POST',['builds'],data)
        self.assertFalse(self.app.snapshot()['sessions'])


if __name__=='__main__':
    unittest.main()
