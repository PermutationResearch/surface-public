"""Activity lifecycle behaviour, checked against apps in the local compatibility corpus."""
from hashlib import sha256
from pathlib import Path
import json
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.builds import open_native


class Lifecycle(unittest.TestCase):
    def launch(self,name):
        row = next(r for r in REPORT if r['file'].startswith(name+'_'))
        data = (FOLDER/'apks'/row['file']).read_bytes()
        self.assertEqual(sha256(data).hexdigest(),row['sha256'])
        self.app = open_native(data)

    def labels(self):
        return [node['label'] for node in self.app.nodes if node.get('label')]

    def tap(self,label):
        node = next(n for n in self.app.nodes if n['role']=='Button' and n.get('label')==label)
        self.app.step(dict(type='tap',query={'name':node['name']}))

    def test_launcher_that_hands_over_and_finishes(self):
        # The manifest launcher has no onCreate: its onStart opens the real screen, then it finishes itself.
        self.launch('ademar.textlauncher')
        self.assertIn('Filter apps',self.labels(),'the screen it opened must stay visible after it finishes')

    def test_action_bar_can_be_hidden(self):
        self.launch('com.quaap.phonefonefun')
        self.assertIn('Ring',self.labels())

    def test_on_start_runs_after_on_create(self):
        self.launch('com.angrydoughnuts.android.alarmclock')
        self.assertTrue(self.labels(),'onStart work must not stop the first screen')

    def test_empty_first_frame_waits_for_guest_work(self):
        self.launch('com.dosse.speedtest')
        self.assertIn('Retry',self.labels())
        self.tap('Retry')
        self.assertIn('Loading',self.labels())

    def test_cancel_picker_finishes_and_can_relaunch(self):
        self.launch('com.martinmimigames.tinymusicplayer')
        self.tap('Cancel')
        self.assertTrue(self.app.native.get('finished'))
        self.tap('Reopen app')
        self.assertFalse(self.app.native.get('finished'))
        self.assertIn('Choose a file',self.labels())

    def test_dialog_button_lookup(self):
        self.launch('org.jpi59.ethicnotes')
        self.tap('About us')
        self.assertIn('Export all notes',self.labels())


if __name__=='__main__':
    FOLDER = Path(sys.argv.pop(1)) if len(sys.argv)>1 else ROOT/'var/compat-lab'
    REPORT = json.loads((FOLDER/'report.json').read_text())['results']
    unittest.main()
