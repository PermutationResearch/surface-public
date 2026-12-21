"""Public device API checks. These tests never connect to a real device."""
import sys,tempfile,unittest
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Failure

class Claims(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.app=Application(tmp.name,'adb',None)
        self.addCleanup(self.app.close)
        def command(exe,*args,**kwargs):
            if args[0]=='devices':
                return b'emulator-5580 device model:QA\nemulator-5582 device model:QA\n'
            if 'size' in args[-1]:return b'720x1280'
            if 'density' in args[-1]:return b'320'
            return b''
        for module in ['devices','transports']:
            mock=patch('surface_app.'+module+'.adb',command)
            mock.start()
            self.addCleanup(mock.stop)
    def claim(self,serial,agent):
        return self.app.route('POST',['devices','claim'],dict(id=serial,agent=agent))
    def test_target(self):
        self.assertEqual(self.claim('emulator-5582','a')['id'],'emulator-5582')
    def test_busy(self):
        self.claim('emulator-5580','a')
        with self.assertRaises(Failure):
            self.claim('emulator-5580','b')
    def test_missing(self):
        with self.assertRaises(Failure):
            self.claim('bad','a')
    def test_renew(self):
        self.claim('emulator-5580','a')
        self.assertEqual(self.claim('emulator-5580','a')['id'],'emulator-5580')
    def test_anonymous_action(self):
        self.claim('emulator-5580','a')
        with self.assertRaises(Failure):
            self.app.route('POST',['devices','emulator-5580','actions'],dict(type='home'))

if __name__=='__main__':unittest.main()
