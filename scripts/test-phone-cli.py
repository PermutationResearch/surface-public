"""Black box checks for the local launcher against a disposable ADB stand-in."""
from pathlib import Path
import unittest
import tempfile
import os
import json
import sys
import subprocess

ADB = '''#!/usr/bin/env python3
from pathlib import Path
import sys,os
args=sys.argv[1:]
folder=Path(os.environ['SURFACE_ANDROID_HOME'])
marker=folder/'stopped'
if args==['devices']:
    print('List of devices attached')
    if not marker.exists() or not (folder/'gone').exists():
        print('emulator-5580 device')
        if marker.exists(): (folder/'gone').touch()
elif args[-3:]==['emu','avd','name']:
    if not marker.exists():
        print(os.environ.get('FAKE_NAME','SurfaceQA_test'))
elif args[-2:]==['emu','kill']:
    marker.touch()
else:
    sys.exit(1)
'''


class Launcher(unittest.TestCase):
    def setUp(self):
        home=tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.root=Path(home.name)
        (self.root/'phone-1.json').write_text(json.dumps(dict(name='SurfaceQA_test',serial='emulator-5580',
            locale='en-CA',zone='America/Toronto',id='owned-qa',slot=1)))
        self.adb=self.root/'adb'
        self.adb.write_text(ADB)
        self.adb.chmod(0o700)
    def launch(self,*args,**env):
        command=Path(__file__).with_name('local-phone.py')
        return subprocess.run([sys.executable,'-B',command,*args],text=True,capture_output=True,timeout=8,
            env=dict(os.environ,SURFACE_ANDROID_HOME=str(self.root),SURFACE_ADB=str(self.adb),**env))
    def test_shutdown_with_lingering_adb_transport(self):
        done=self.launch('stop')
        self.assertEqual(done.returncode,0,done.stderr)
        self.assertEqual(json.loads(done.stdout)['state'],'offline')
        self.assertTrue((self.root/'stopped').exists())
        self.assertEqual(json.loads(self.launch('status').stdout)['id'],'owned-qa')
    def test_port_reuse_cannot_stop_other_device(self):
        result=self.launch('stop',FAKE_NAME='Personal')
        self.assertIn('Port belongs to another emulator',result.stderr)
        self.assertFalse((self.root/'stopped').exists())
    def test_changed_region_needs_new_slot(self):
        result=self.launch('start','--locale','de-DE')
        self.assertIn('Choose a new slot',result.stderr)

if __name__=='__main__':unittest.main()
