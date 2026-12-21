"""Exercise the app's onActivityResult code with pinned local releases."""
from hashlib import sha256
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.builds import open_native


class FolderSelection(unittest.TestCase):
    def test_tree_result(self):
        for filename,digest in (
            ('com.ashkanrafiee.librecontactsbackup_35.apk','82b6b5c25676518ae8a5a8bc9affdf1ada353b334fb9271a7b90820f951b4a52'),
            ('com.ashkanrafiee.libresmsbackup_11000.apk','c7f507dcd40d83fb653c538f46d36963da536f477d4a9da0ed4d0855ba87592d'),
        ):
            with self.subTest(app=filename):
                path = FOLDER/filename
                if not path.is_file():
                    self.skipTest('Missing cached release '+filename)
                data = path.read_bytes()
                self.assertEqual(sha256(data).hexdigest(),digest)
                sim = open_native(data)
                def labels():
                    return [node.get('label') for node in sim.nodes]
                def tap(label):
                    self.assertIn(label,labels())
                    node = next(n for n in sim.nodes if n.get('label')==label and n['role']=='Button')
                    sim.step(dict(type='tap',query={'name':node['name']}))
                self.assertIn('5 sets',labels())
                tap('Back up now')
                tap('Cancel')
                self.assertIn('Not selected',labels())
                tap('Back up now')
                tap('Use this folder')
                self.assertIn('Surface (session only)',labels())
                self.assertNotIn('Not selected',labels())
                fresh = open_native(data)
                self.assertIn('Not selected',[n.get('label') for n in fresh.nodes])


if __name__=='__main__':
    FOLDER = Path(sys.argv.pop(1)) if len(sys.argv)>1 else ROOT/'var/compat-lab/apks'
    unittest.main()
