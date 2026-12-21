"""Check intent routing against the exact local compatibility corpus."""
from hashlib import sha256
from pathlib import Path
import json
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.builds import open_native


class GuestIntents(unittest.TestCase):
    def launch(self,name):
        row = next(r for r in REPORT if r['file'].startswith(name+'_'))
        data = (FOLDER/'apks'/row['file']).read_bytes()
        self.assertEqual(sha256(data).hexdigest(),row['sha256'])
        self.app = open_native(data)

    def labels(self):
        return [node['label'] for node in self.app.nodes if node.get('label')]

    def tap(self,label=None):
        node = next(n for n in self.app.nodes if n['role']=='Button' and n.get('label')
                    and (not label or label==n['label']))
        self.app.step(dict(type='tap',query={'name':node['name']}))

    def test_media_filters(self):
        for package,mime in [('com.kingalexgilbert.kingpost','video/*'),('com.martinmimigames.littlemusicplayer','audio/*')]:
            with self.subTest(package=package):
                self.launch(package)
                before = self.labels()
                self.tap()
                self.assertIn(mime,self.labels())
                self.tap('Cancel')
                self.assertNotIn(mime,self.labels())
                self.assertTrue(set(before)&set(self.labels()))

    def test_accessibility(self):
        for package in ['name.seguri.android.getforegroundactivity','name.seguri.android.lock']:
            with self.subTest(package=package):
                self.launch(package)
                self.tap()
                self.assertIn('Accessibility',self.labels())
                self.tap('Larger text')
                self.assertIn('Text size 110%',self.labels())

    def test_dialer(self):
        self.launch('org.jpi59.ethichandoff')
        self.tap()
        self.tap('7')
        self.tap('4')
        self.assertIn('74',self.labels())
        self.tap('Delete')
        self.assertNotIn('74',self.labels())

    def test_overlay(self):
        self.launch('space.subread.overlay')
        self.tap()
        self.assertIn('space.subread.overlay',self.labels())
        self.tap('Back')
        self.assertNotIn('Display over other apps',self.labels())

    def test_managed_profile(self):
        self.launch('ephemeralwp.safespace')
        self.tap()
        self.assertIn('Work profile',self.labels())
        self.tap('Cancel')
        self.assertNotIn('Work profile',self.labels())

    def test_volume(self):
        self.launch('br.com.wasystems.audiooutputswitcher')
        self.tap('Volume up')
        self.assertIn('Media volume 8 of 15',self.labels())
        self.launch('fr.smarquis.soundquicksettings')
        self.assertIn('Media volume 7 of 15',self.labels())


if __name__=='__main__':
    FOLDER = Path(sys.argv.pop(1)) if len(sys.argv)>1 else ROOT/'var/compat-lab'
    REPORT = json.loads((FOLDER/'report.json').read_text())['results']
    unittest.main()
