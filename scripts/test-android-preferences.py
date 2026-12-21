"""Exercise guest settings screens in cached, pinned Android releases."""
from hashlib import sha256
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.builds import open_native


class Preferences(unittest.TestCase):
    def launch(self,filename,digest):
        path = FOLDER/filename
        if not path.is_file():
            self.skipTest('Missing local release '+filename)
        data = path.read_bytes()
        self.assertEqual(sha256(data).hexdigest(),digest)
        return open_native(data)

    def press(self,sim,label):
        keys = [n['name'] for n in sim.nodes if n.get('label')==label and n.get('role')=='Button']
        self.assertEqual(len(keys),1,label)
        sim.step(dict(type='tap',query={'name':keys[0]}))

    def test_plugin_title_and_intent_summary(self):
        sim = self.launch('com.fr3ts0n.androbd.plugin.gpsprovider_10101.apk',
            '6bc52db6b33a9f052926c252c9c4f6764504dca4c6b8e3250c65f2f6e91ba5ec')
        self.press(sim,'AndrOBD GpsProvider')
        self.assertIn('Copyright © 2019 by fr3ts0n',[n.get('label') for n in sim.nodes])

    def test_list_preference_round_trip(self):
        sim = self.launch('com.jordanadema.nebula_32.apk',
            '923d783c5d3b476ad92b4dfb16bb7a45081bb1d4fad1fb9131afcd7276a169c2')
        self.press(sim,'HDR output')
        self.press(sim,'Off (SDR only)')
        labels = [n.get('label') for n in sim.nodes]
        self.assertIn('HDR output',labels)
        self.assertIn('Off (SDR only)',labels)

    def open_clipboard_settings(self):
        return self.launch('com.craftxbox.yubiclip.xor_10003.apk',
            'e3a2bc22c5c1bf5767b46037f4482e2a4c0ec22703d4dd60f9b1bfda240c2955')

    def test_signed_list_default_and_listener(self):
        sim = self.open_clipboard_settings()
        self.assertIn("Don't clear.",[n.get('label') for n in sim.nodes])
        self.press(sim,'Clear Clipboard')
        self.press(sim,'After 10 seconds')
        self.assertIn('After 10 seconds.',[n.get('label') for n in sim.nodes])

    def test_toggle_is_session_local(self):
        sim = self.open_clipboard_settings()
        self.press(sim,'✓ Clipboard')
        self.assertIn('○ Clipboard',[n.get('label') for n in sim.nodes])
        self.assertIn('✓ Clipboard',[n.get('label') for n in self.open_clipboard_settings().nodes])


if __name__=='__main__':
    FOLDER = Path(sys.argv.pop(1)) if len(sys.argv)>1 else ROOT/'var/compat-lab/apks'
    unittest.main()
