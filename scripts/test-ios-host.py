"""On-demand contract tests. No real guest or firmware is used."""
import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Failure
from surface_app.ios_host import IOSHost
from surface_app.machines import vm_socket
from surface_app.releases import FOLDER


class LaunchTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.machine = self.root/'library'/'Phone'
        self.machine.mkdir(parents=True)
        (self.machine/'config.plist').write_bytes(plistlib.dumps({'memorySize':2<<30}))
        (self.machine/'Disk.img').write_bytes(b'unchanged')
        (self.machine/'restore-info.json').write_text(json.dumps({'ios':{'version':'26.6.2'}}))
        self.bundle = self.root/'Test.bundle'
        exe = self.bundle/'Contents/MacOS/vphone-hv'
        exe.parent.mkdir(parents=True)
        exe.write_text('#!/bin/sh\nexit 1\n')
        exe.chmod(0o700)
        env = patch.dict(os.environ,dict(SURFACE_IOS_MACHINE='Phone',
                         SURFACE_IOS_HOME=str(self.root),SURFACE_IOS_BUNDLE=str(self.bundle)))
        env.start()
        os.environ.pop('SURFACE_IOS_VM_SOCKET',None)
        self.addCleanup(env.stop)
        self.app = Application(self.root/'dashboard','off',vm_socket())

    def prepared(self):
        (self.machine/'hv-fw').mkdir()
        (self.machine/'hv-fw/boot-manifest-hash.txt').write_text('test')
        self.app.ios_host = IOSHost()

    def test_opt_in_only(self):
        with self.assertRaises(Failure) as error:
            self.app.route('POST',['ios','start'],{})
        self.assertEqual(error.exception.code,404)

    def test_unfinished_install(self):
        self.app.ios_host = IOSHost()
        (self.root/'Phone.install.log').write_text('Volume on disk20s1 failed to mount')
        status = self.app.route('GET',['devices'],{})['ios_host']
        self.assertEqual(status['state'],'incomplete')
        self.assertIn('mount failed',status['problem'])
        with self.assertRaises(Failure):
            self.app.route('POST',['ios','start'],{})
        self.assertEqual((self.machine/'Disk.img').read_bytes(),b'unchanged')

    @unittest.skipUnless(FOLDER.is_dir(),'Missing cached releases')
    def test_native_apk_and_ipas_do_not_boot_guest(self):
        self.prepared()
        with patch('subprocess.Popen') as spawn:
            for key in ('counter','motion','sensor'):
                session = self.app.route('POST',['releases',key],{})
                self.assertIn('native',session)
            self.assertEqual(self.app.route('GET',['devices'],{})['ios_host']['state'],'offline')
            spawn.assert_not_called()

    def test_launch_and_reuse(self):
        self.prepared()
        with patch('subprocess.run',return_value=subprocess.CompletedProcess([],1,'','')), \
             patch('subprocess.Popen') as spawn:
            spawn.return_value.pid = os.getpid()
            spawn.return_value.poll.return_value = None
            first = self.app.route('POST',['ios','start'],{})
            second = self.app.route('POST',['ios','start'],{})
            self.assertEqual(first['state'],'starting')
            self.assertTrue(second['reused'])
            spawn.assert_called_once()
            self.assertEqual(spawn.call_args.args[0],
                             [self.bundle/'Contents/MacOS/vphone-hv','--config',
                              self.machine/'config.plist','--headless'])

    def test_existing_disk_user(self):
        self.prepared()
        with patch('subprocess.run',return_value=subprocess.CompletedProcess([],0,'p1\ncbackup\n','')):
            with self.assertRaisesRegex(Failure,'disk already in use'):
                self.app.route('POST',['ios','start'],{})

    def test_unrelated_process_is_never_stopped(self):
        self.prepared()
        (self.machine/'.surface-host.pid').write_text(str(os.getpid()))
        other = 'p'+str(os.getpid())+'\ncother\n'
        with patch('subprocess.run',return_value=subprocess.CompletedProcess([],0,other,'')):
            with self.assertRaisesRegex(Failure,'No Surface host'):
                self.app.ios_host.stop()


if __name__=='__main__':
    unittest.main()
