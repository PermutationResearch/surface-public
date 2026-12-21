"""Offline worker, isolation, failure handling and scenario tests."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app import fleet


COUNTER = fleet.ROOT/'var/native-releases/Click-Counter-1.0.0.apk'


class Fleet(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.job = {'device':'phone-a','app':'counter.apk','steps':[{'assert':'Counter: 0'}]}
        for name in ('alpha','beta'):
            directory = self.root/name
            directory.mkdir()
            (directory/'counter.apk').write_bytes(b'bad')
            self.plan(name,[self.job])

    def plan(self,tenant,jobs):
        (self.root/tenant/'jobs.json').write_text(json.dumps(jobs))

    def test_plan_cannot_cross_tenant_paths(self):
        for path in ('../beta/counter.apk','/tmp/counter.apk','https://example.invalid/test.apk'):
            with self.subTest(path=path),self.assertRaises(ValueError):
                self.plan('alpha',[dict(self.job,app=path)])
                fleet.load_plan(self.root,'alpha')
        with self.assertRaises(ValueError):
            fleet.load_plan(self.root,'../beta')

    def test_symlinked_build_not_opened(self):
        (self.root/'alpha/link.apk').symlink_to(self.root/'beta/counter.apk')
        report = fleet.run_job(self.root/'alpha',dict(self.job,app='link.apk'),1,1)
        self.assertEqual(report['status'],'input-error')
        self.assertEqual(report['attempts'],[])

    def test_job_limits_and_commands(self):
        for jobs in ([self.job]*65,[self.job]*2,[dict(self.job,steps=[{'shell':'id'}])],
                     [dict(self.job,steps=[{'assert':'A'}]*65)]):
            self.plan('alpha',jobs)
            with self.assertRaises(ValueError):
                fleet.load_plan(self.root,'alpha')

    def test_worker_timeout_and_crash_have_a_retry_budget(self):
        failures = [subprocess.TimeoutExpired('sandbox-exec',1),
                    subprocess.CompletedProcess([], -9,b'',b'')]
        with patch('subprocess.run',side_effect=failures):
            report = fleet.run_job(self.root/'alpha',self.job,1,1)
        self.assertEqual(report['attempts'],['timeout','crash'])
        self.assertEqual(report['status'],'crash')

    def test_crash_recovers_in_fresh_attempt(self):
        results = [subprocess.CompletedProcess([], -9,b'',b''),
                   subprocess.CompletedProcess([], 0,b'{"status":"passed","steps_completed":1}',b'')]
        with patch('subprocess.run',side_effect=results):
            report = fleet.run_job(self.root/'alpha',self.job,1,2)
        self.assertEqual(report['attempts'],['crash','passed'])
        self.assertEqual(report['status'],'passed')

    def test_absent_power_data_stays_unknown(self):
        with patch('subprocess.run',side_effect=FileNotFoundError):
            self.assertEqual(fleet.telemetry(),dict(power=None,charge_percent=None,thermal=None))

    @unittest.skipUnless(sys.platform=='darwin','requires sandbox-exec')
    def test_worker_cannot_read_tenant_files_write_or_bind_loopback(self):
        # Only bind an ephemeral loopback socket. No remote connection or packet.
        probe = """
import socket,sys
for operation in (lambda: open(sys.argv[1],'rb'),lambda: open(sys.argv[2],'wb'),
                  lambda: socket.socket().bind(('127.0.0.1',0))):
    try:
        operation()
    except PermissionError:
        continue
    raise SystemExit('unexpected sandbox permission')
"""
        with tempfile.TemporaryDirectory() as tmp:
            subprocess.run([*fleet.sandbox(self.root),sys.executable,'-I','-S','-B','-c',probe,
                            self.root/'beta/jobs.json',Path(tmp)/'probe'],check=True)

    @unittest.skipUnless(sys.platform=='darwin' and COUNTER.is_file(),'needs macOS and the local Counter APK')
    def test_independent_devices_and_deterministic_assertion_failure(self):
        for tenant in ('alpha','beta'):
            shutil.copyfile(COUNTER,self.root/tenant/'counter.apk')
        self.plan('alpha',[dict(self.job,steps=[{'tap':'Increase counter'},{'assert':'Counter: 1'}]),
                           dict(self.job,device='phone-b'),
                           dict(self.job,device='phone-c',steps=[{'assert':'Counter: 999'}])])
        path,report = fleet.run(self.root,'alpha',jobs=2)
        self.assertEqual(path.parent,self.root/'alpha')
        self.assertEqual(json.loads(path.read_bytes()),report)
        first,second,third = report['results']
        self.assertEqual(report['passed'],2)
        self.assertEqual(first['steps_completed'],2)
        self.assertEqual(second['status'],'passed')
        self.assertEqual(third['attempts'],['assertion-failed'])
        beta_path,beta = fleet.run(self.root,'beta')
        self.assertEqual(beta_path.parent,self.root/'beta')
        self.assertNotEqual(first['device_id'],beta['results'][0]['device_id'])
        self.plan('alpha',[self.job])
        _,again = fleet.run(self.root,'alpha')
        self.assertEqual(first['device_id'],again['results'][0]['device_id'])


if __name__=='__main__':
    unittest.main()
