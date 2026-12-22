"""Discovery and claims with stand-in phones. No adb and no real phone is used."""
from pathlib import Path
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app import devices, machines
from surface_app.httpd import Failure


class Stand(devices.Android):
    """A phone whose app in front is what was opened last."""
    front = 'home'

    def __init__(self, executable, serial, model):
        super().__init__(executable, serial, model)
        self.width, self.height, self.scale, self.version, self.avd = 100, 200, 1, '14', ''

    def identify(self):
        pass

    def replaced(self):
        return False

    def foreground(self):
        return Stand.front

    def act(self, kind, a):
        Stand.front = a['app']


class DeviceTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.listing = threading.Event()
        self.go_on = threading.Event()
        self.go_on.set()

        def adb(*args, **options):
            self.listing.set()
            self.go_on.wait(10)
            return b'List of devices attached\nP1 device model:Stand transport_id:1\n'
        Stand.front = 'home'
        for change in (patch.object(devices, 'adb', adb), patch.object(devices, 'Android', Stand)):
            change.start()
            self.addCleanup(change.stop)
        with patch.dict('os.environ'):
            devices.os.environ.pop('SURFACE_ANDROID_HOME', None)
            self.devices = devices.Devices(Path(tmp.name), 'adb', None)

    def app(self):
        return self.devices.route('GET', [], {})['devices'][0]['app']

    def test_the_app_in_front_is_followed(self):
        self.assertEqual(self.app(), 'home')
        out = self.devices.route('POST', ['P1', 'actions'], dict(type='open', app='org.chat'))
        self.assertEqual((out['ok'], out['app']), (True, 'org.chat'))
        Stand.front = 'org.mail'  # by hand, on the phone itself
        self.assertEqual(self.app(), 'org.mail')

    def test_a_claim_waits_for_a_look_that_is_under_way(self):
        self.go_on.clear()
        look = threading.Thread(target=self.devices.discover)
        look.start()
        self.assertTrue(self.listing.wait(10))
        got = []

        def claim():
            try:
                got.append(self.devices.route('POST', ['claim'], dict(agent='A'))['id'])
            except Failure as why:
                got.append(why.code)
        asking = threading.Thread(target=claim)
        asking.start()
        asking.join(0.3)
        self.go_on.set()
        look.join(10)
        asking.join(10)
        self.assertEqual(got, ['P1'])

    def test_the_iphone_folder_is_the_one_its_script_uses(self):
        there = set()
        with patch.dict('os.environ'), patch.object(Path, 'is_dir', lambda path: str(path) in there):
            machines.os.environ.pop('SURFACE_IOS_HOME', None)
            own, shared = ('/Volumes/'+name+'/surface-vphone' for name in ('SurfaceIOS', 'SurfaceAndroid'))
            self.assertEqual(str(machines.ios_home()), own)
            there.add(shared)
            self.assertEqual(str(machines.ios_home()), shared)
            there.add('/Volumes/LaCie/SurfaceIOS.sparsebundle')
            self.assertEqual(str(machines.ios_home()), own)
            there.add(own)
            self.assertEqual(str(machines.ios_home()), own)


if __name__ == '__main__':
    unittest.main()
