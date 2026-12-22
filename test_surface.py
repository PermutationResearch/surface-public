"""End-to-end checks for the standalone launcher, using disposable state."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
import urllib.request

ROOT = Path(__file__).resolve().parent
SURFACE = ROOT / 'surface'


class Standalone(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = dict(os.environ, SURFACE_OPTCHAT_DIR=tmp.name, SURFACE_TOKEN='fixture',
                        SURFACE_IOS_HOME=tmp.name, HOME=tmp.name, PYTHONNOUSERSITE='1')
        self.env.pop('SURFACE_IOS_PROGRESS_STDIN', None)
        self.env.pop('SURFACE_IOS_VM_SOCKET', None)

    def run_cli(self, *args):
        return subprocess.run([SURFACE, *args], env=self.env, text=True, timeout=10,
                              capture_output=True, cwd=self.root)

    def test_resume_requires_saved_state(self):
        out = self.run_cli('ios', 'resume')
        self.assertNotEqual(out.returncode, 0)
        self.assertIn('completed restore', out.stderr)

    def test_resume_keeps_restore_on_mount_failure(self):
        guest = self.root/'library'/'Surface16'
        guest.mkdir(parents=True)
        for name in ['Disk.img', 'PatchReceipt.plist', 'SEPStorage', 'nvram.bin']:
            (guest/name).write_bytes(b'saved')
        (self.root/'Surface16.restore.log').write_text('DONE\n')
        host = self.root/'runtime/VPhone.bundle/Contents/MacOS/vphone-cli'
        host.parent.mkdir(parents=True)
        host.write_text('#!/bin/sh\necho "Volume on test device failed to mount"\nexit 1\n')
        host.chmod(0o700)
        out = self.run_cli('ios', 'resume')
        self.assertNotEqual(out.returncode, 0)
        self.assertIn('failed to mount', (self.root/'Surface16.install.log').read_text())
        self.assertEqual((guest/'Disk.img').read_bytes(), b'saved')
        self.assertEqual((self.root/'Surface16.restore.log').read_text(), 'DONE\n')
        self.assertIn('Error: installation failed', (self.root/'Surface16.log').read_text())


    def test_open_jsx(self):
        out = self.run_cli('run', '--spec', ROOT/'examples/condo/Row.jsx')
        self.assertEqual(out.returncode, 0, out.stderr)
        result = json.loads(out.stdout)
        self.assertIn('MapView', result['screen']['missing_apis'])
        self.assertIn('One', [n['label'] for n in result['tree']])

    def test_open_swiftui(self):
        out = self.run_cli('run', '--spec', ROOT/'examples/condo/Form.swift')
        self.assertEqual(out.returncode, 0, out.stderr)
        fields = [x['name'] for x in json.loads(out.stdout)['tree'] if x['role'] == 'TextInput']
        self.assertEqual(fields, ['unit'])

    def labels(self, name, source):
        (self.root/name).write_text(source)
        out = self.run_cli('run', '--spec', self.root/name)
        self.assertEqual(out.returncode, 0, out.stderr)
        found = [n['label'] for n in json.loads(out.stdout)['tree'] if n.get('label')]
        self.assertEqual(found[0], 'App', 'the screen itself')
        return found[1:]

    def test_commented_out_jsx_stays_out(self):
        for comment in ('{/* <Button>Delete</Button> */}', '{\n// <Button>Delete</Button>\n}',
                        "{ /* it's */ /* <Button>Delete</Button> */ }"):
            for text in ('Do not', "Don't", '5" tall'):
                with self.subTest(comment=comment, text=text):
                    self.assertEqual(self.labels('App.jsx', 'export default () => (<View><Text>' + text +
                                     '</Text>' + comment + '<Text>Keep</Text></View>);'), [text, 'Keep'])

    def test_jsx_text_and_types_are_not_comments(self):
        self.assertEqual(self.labels('App.tsx', """
            const [open] = useState<string>('it'); // <Old>
            export default () => (<View /* <Old> */ style={styles.row}>
              <Text>https://site/*ok*/ it's</Text><Text>B</Text></View>);
            const styles = StyleSheet.create({ row: { gap: 8 } });
            """), ['https://site/*ok*/ it\'s', 'B'])

    def test_commented_out_swiftui_stays_out(self):
        self.assertEqual(self.labels('App.swift', """VStack {
              // Don't: Button("Delete")
              Text("https://site/*ok*/")
              /* Button("Delete") */
              Text("Keep")
            }"""), ['https://site/*ok*/', 'Keep'])

    def frames(self, body):
        """Where each named box of a screen lies, from the top left of the screen's body."""
        app = dict(name='App', entry='main', screens=dict(main=dict(body=dict(body, testID='body'))))
        (self.root/'App.json').write_text(json.dumps(app))
        out = self.run_cli('run', '--spec', self.root/'App.json')
        self.assertEqual(out.returncode, 0, out.stderr)
        found = {n['testID']: n['frame'] for n in json.loads(out.stdout)['tree']}
        zero = found['body']
        return {k: (f['x']-zero['x'], f['y']-zero['y'], f['w'], f['h']) for k, f in found.items()}

    def test_margins_and_padding_of_each_side(self):
        def box(name, **style):
            return dict(type='View', testID=name, style=style)
        found = self.frames(dict(type='View', style=dict(padding=1, paddingHorizontal=10, paddingTop=5, paddingLeft=20),
            children=[box('a', height=20), box('b', height=20, margin=3, marginTop=30, marginHorizontal=7, marginRight=9),
                      box('c', height=20, marginTop=-4, marginLeft='auto'), box('rest', flex=1)]))
        width, height = found['body'][2:]
        self.assertEqual(found['a'], (20, 5, width-30, 20))
        self.assertEqual(found['b'], (27, 55, width-30-16, 20))
        self.assertEqual(found['c'], (20, 74, width-30, 20))
        self.assertEqual(found['rest'], (20, 94, width-30, height-95))
        found = self.frames(dict(type='View', style=dict(flexDirection='row', paddingLeft=4, gap=2),
            children=[box('a', width=20, marginVertical=6), box('b', width=20, marginLeft=5, marginTop=8)]))
        self.assertEqual(found['a'], (4, 6, 20, height-12))
        self.assertEqual(found['b'], (31, 8, 20, height-8))

    def test_saved_samsung_fails_closed(self):
        out = self.run_cli('samsung')
        self.assertNotEqual(out.returncode, 0)
        self.assertIn('Missing saved Samsung state', out.stderr)

    def test_does_not_auto_launch_ios_during_install(self):
        machine = self.root/'library'/'Surface16'
        machine.mkdir(parents=True)
        (machine / 'Disk.img').write_bytes(b'untouched')
        (self.root/'Surface16.log').write_text('=== CFW install (host-mount) ===\n')
        self.env['VPHONE_CLI'] = '/usr/bin/true'
        out = self.run_cli('ios', 'start')
        self.assertNotEqual(out.returncode, 0)
        self.assertEqual((machine/'Disk.img').read_bytes(), b'untouched')

    def test_device_list_and_notes(self):
        self.env['ANDROID_AVD_HOME'] = str(self.root)
        (self.root/'My_Phone.ini').touch()
        process = subprocess.Popen([SURFACE, 'serve', '--bind', '127.0.0.1:0','--adb','off','--no-ios'],
                                   env=self.env, stderr=subprocess.PIPE, text=True)
        try:
            url = process.stderr.readline().strip().split()[-1].split('/canvas')[0] + '/v1/'
            def get(path, data=None):
                req = urllib.request.Request(url+path, data=json.dumps(data).encode() if data is not None else None,
                      headers={'Authorization':'Bearer fixture','Content-Type':'application/json'})
                with urllib.request.urlopen(req, timeout=5) as res:
                    return json.load(res)
            self.assertIn('My_Phone', get('phones')['phones'])
            path = 'sessions/' + get('sessions', {})['id'] + '/notes'
            get(path, {'text': 'actual note'})
            self.assertTrue(get(path+'/0', {'done': True})['notes'][0]['done'])
        finally:
            process.terminate()
            process.wait(5)
            process.stderr.close()


if __name__ == '__main__':
    unittest.main()
