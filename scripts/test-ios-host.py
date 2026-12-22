"""On-demand contract tests. No real guest or firmware is used."""
import fcntl
import json
import os
from pathlib import Path
import plistlib
import socket
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Failure
from surface_app.ios_host import IOSHost
from surface_app.machines import resume_ios, vm_socket
from surface_app.releases import FOLDER


class LaunchTests(unittest.TestCase):
    def setUp(self):
        # A socket's path has to be short.
        tmp = tempfile.TemporaryDirectory(dir='/tmp')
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

    def socket(self, crashed):
        server = socket.socket(socket.AF_UNIX)
        self.addCleanup(server.close)
        server.bind(str(self.machine/'vphone.sock'))
        server.listen(1)
        if crashed:
            # The file stays, as when the host is killed or the Mac loses power.
            server.close()
        return server

    def disk(self, *lines):
        """What lsof tells about the disk, and ps about a process."""
        def run(args, **kwargs):
            if 'lsof' in str(args[0]):
                return subprocess.CompletedProcess(args,0 if lines else 1,'\n'.join(lines),'')
            return subprocess.CompletedProcess(args,0,'/usr/bin/other\n','')
        mock = patch('subprocess.run',side_effect=run)
        mock.start()
        self.addCleanup(mock.stop)

    def test_a_crashed_host_can_be_started_again(self):
        self.prepared()
        self.disk()
        self.socket(crashed=True)
        self.assertEqual(self.app.ios_host.status()['state'],'offline')
        with patch('subprocess.Popen') as spawn:
            spawn.return_value.pid = os.getpid()
            spawn.return_value.poll.return_value = None
            self.assertFalse(self.app.route('POST',['ios','start'],{})['reused'])
            spawn.assert_called_once()
        self.assertFalse((self.machine/'vphone.sock').exists())

    def test_a_busy_host_is_not_taken_for_a_crashed_one(self):
        self.prepared()
        self.disk('p77','cvphone-hv')
        self.socket(crashed=True)
        self.assertEqual(self.app.ios_host.status()['state'],'connecting')
        with patch('subprocess.Popen') as spawn:
            self.assertTrue(self.app.route('POST',['ios','start'],{})['reused'])
            spawn.assert_not_called()
        self.assertTrue((self.machine/'vphone.sock').exists())

    def test_a_running_host_is_reused(self):
        self.prepared()
        self.disk()
        self.socket(crashed=False)
        self.assertEqual(self.app.ios_host.status()['state'],'connecting')

    def test_another_program_with_the_old_number_is_not_the_host(self):
        self.prepared()
        self.disk()
        (self.machine/'.surface-host.pid').write_text(str(os.getpid()))
        self.assertEqual(self.app.ios_host.status()['state'],'offline')

    def test_a_phone_whose_host_crashed_leaves_the_list(self):
        server = self.socket(crashed=False)
        with patch('surface_app.transports.IPhone.identify'), \
             patch('surface_app.transports.IPhone.foreground',return_value=''), \
             patch('surface_app.devices.Phone.summary',return_value={'platform':'ios'}):
            self.assertEqual(len(self.app.route('GET',['devices'],{})['devices']),1)
            server.close()
            self.assertEqual(self.app.route('GET',['devices'],{})['devices'],[])

    def install(self, running):
        (self.root/'Phone.log').write_text('=== CFW install (host-mount) ===\n')
        (self.root/'Phone.restore.log').write_text('DONE\n')
        lock = (self.root/'Phone.setup.lock').open('a')
        self.addCleanup(lock.close)
        if running:
            fcntl.flock(lock,fcntl.LOCK_EX)

    def test_an_interrupted_install_can_be_resumed(self):
        self.prepared()
        self.install(running=False)
        status = self.app.ios_host.status()
        self.assertEqual(status['state'],'incomplete')
        self.assertIn('ios resume',status['problem'])
        with patch('subprocess.run',return_value=subprocess.CompletedProcess([],0,'','')) as run:
            self.assertEqual(resume_ios(),0)
        self.assertEqual([call.args[0][1] for call in run.call_args_list],['install','start','check'])

    def test_a_running_install_is_left_alone(self):
        self.prepared()
        self.install(running=True)
        self.assertEqual(self.app.ios_host.status()['state'],'install')
        with patch('subprocess.run') as run:
            with self.assertRaisesRegex(ValueError,'already in progress'):
                resume_ios()
            run.assert_not_called()

    def test_an_interrupted_first_boot_check_can_be_resumed(self):
        self.prepared()
        self.install(running=False)
        (self.root/'Phone.log').write_text('CFW VM created.\n=== First boot check ===\n')
        with patch('subprocess.run',return_value=subprocess.CompletedProcess([],0,'','')) as run:
            self.assertEqual(resume_ios(),0)
        self.assertEqual([call.args[0][1] for call in run.call_args_list],['start','check'])


if __name__=='__main__':
    unittest.main()
