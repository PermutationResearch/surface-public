"""Public device API checks. These tests never connect to a real device."""
import sys,tempfile,time,unittest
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
        self.model,self.lost=b'QA',None
        def command(exe,*args,**kwargs):
            if args[0]=='devices':
                if self.lost=='adb':raise Failure(502,'Android device did not respond')
                if self.lost=='phone':return b'emulator-5582 device model:QA\n'
                if self.model!=b'QA':return b'emulator-5580 device model:'+self.model+b'\n'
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
    def poll(self,lost=None):
        self.lost=lost
        return [d['id'] for d in self.app.route('GET',['devices'],{})['devices']]
    def test_a_claim_outlasts_a_lost_connection(self):
        for lost in ['adb','phone']:
            self.claim('emulator-5580','a')
            self.assertNotIn('emulator-5580',self.poll(lost))
            self.poll(lost)
            with self.assertRaises(Failure):self.claim('emulator-5580','b')
            self.poll()
            with self.assertRaises(Failure) as refused:self.claim('emulator-5580','b')
            self.assertEqual(refused.exception.code,409)
            out=self.app.route('POST',['devices','emulator-5580','actions'],dict(type='home',agent='a'))
            self.assertTrue(out['ok'],out)
    def test_any_free_phone_is_never_the_one_that_came_back(self):
        self.claim('emulator-5580','a')
        self.poll('adb')
        self.lost=None
        got=self.app.route('POST',['devices','claim'],dict(agent='b'))
        self.assertEqual(got['id'],'emulator-5582')
    def test_a_claim_still_ends_while_the_phone_is_away(self):
        self.claim('emulator-5580','a')
        self.poll('adb')
        with patch('surface_app.devices.time.monotonic',lambda now=time.monotonic()+61:now):
            self.poll()
            self.assertEqual(self.claim('emulator-5580','b')['agent'],'b')
    def test_a_phone_that_is_away_can_be_released(self):
        self.claim('emulator-5580','a')
        self.poll('phone')
        release=lambda agent:self.app.route('POST',['devices','emulator-5580','release'],dict(agent=agent))
        with self.assertRaises(Failure):release('b')
        self.assertTrue(release('a')['ok'])
        self.poll()
        self.assertEqual(self.claim('emulator-5580','b')['agent'],'b')
    def test_another_phone_in_its_place_is_free(self):
        self.claim('emulator-5580','a')
        self.poll('phone')
        self.model=b'Other'
        self.poll()
        self.assertEqual(self.claim('emulator-5580','b')['agent'],'b')
    def test_anonymous_action(self):
        self.claim('emulator-5580','a')
        with self.assertRaises(Failure):
            self.app.route('POST',['devices','emulator-5580','actions'],dict(type='home'))

if __name__=='__main__':unittest.main()
