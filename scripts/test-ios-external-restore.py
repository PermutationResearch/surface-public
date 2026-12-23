"""Exercise the external restore path with simulated host and restore processes."""
import fcntl
import os
from pathlib import Path
import plistlib
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app.machines import setting_up


HOST = """#!/usr/bin/env python3
import os, signal, socket, sys, time
from pathlib import Path
args = sys.argv[1:]
vm = Path(os.environ["VPHONE_LIBRARY_ROOT"]) / "TestPhone"
if args[:2] == ["vm", "launch"]:
    (vm / "udid-prediction.txt").write_text("ECID=0x123")
    for _ in range(100):
        if (vm / "stop").exists():
            break
        time.sleep(0.05)
elif args[:2] == ["vm", "stop"]:
    (vm / "stop").touch()
elif args[:2] == ["restore", "TestPhone"]:
    if (vm / "nvram.bin").read_bytes() != b'initial':
        sys.exit(2)
    (vm / "Disk.img").write_bytes(b'restored')
elif args == ["cfw", "install", "TestPhone"]:
    (vm / "installed").touch()
elif "--dfu" in args:
    def path(opt):
        return Path(args[args.index(opt) + 1])
    sep = path('--sep-storage')
    state = path('--nvram')
    assert path('--disk') == vm / 'Disk.img'
    assert sep.parent == state.parent and sep.parent != vm
    assert sep.read_bytes() == b'original'
    def stop(*_):
        sep.write_bytes(b"committed")
        state.write_bytes(b"stopped")
        sys.exit(0)
    signal.signal(signal.SIGINT, stop)
    sockets = [socket.socket(socket.AF_UNIX) for _ in range(2)]
    for sock, option in zip(sockets, ('--usb-sock', '--usbmuxd-sock')):
        sock.bind(str(path(option)))
    time.sleep(15)
else:
    sys.exit(1)
"""


class ExternalRestore(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir="/tmp")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.vm = self.root / "TestPhone"
        tree = self.vm / "iPhone17,3_Restore"
        tree.mkdir(parents=True)
        (tree / "BuildManifest.plist").touch()
        (self.vm / "config.plist").write_bytes(plistlib.dumps({
            "diskImage": "Disk.img", "nvramStorage": "nvram.bin",
            "sepStorage": "SEPStorage", "cpuCount": 2, "memorySize": 2048 << 20
        }))
        for name in ("OpenAVB.bin", "OpenSEP.bin", "Disk.img"):
            (self.vm / name).touch()
        (self.vm / "SEPStorage").write_bytes(b'original')
        (self.vm / "nvram.bin").write_bytes(b'initial')
        self.host = self.root / "host"
        self.host.write_text(HOST)
        self.host.chmod(0o700)

    def restore(self):
        env = dict(os.environ, VPHONE_LIBRARY_ROOT=str(self.root),
                   VPHONE_CLI=str(self.host), SURFACE_RESTORE_HOST=str(self.host))
        return subprocess.run(["python3", "scripts/ios-external-restore.py", "TestPhone"],
                              env=env, timeout=25, capture_output=True, text=True)

    @unittest.skipUnless(sys.platform == 'darwin', 'the restore keeps its state in /private/tmp')
    def test_copy_state_after_shutdown(self):
        result = self.restore()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.vm / "Disk.img").read_bytes(), b"restored")
        self.assertEqual((self.vm / "SEPStorage").read_bytes(), b"committed")
        self.assertEqual((self.vm / "nvram.bin").read_bytes(), b"stopped")

    def prepare_install(self, log):
        home = self.root / "home"
        host = home / "runtime/VPhone.bundle/Contents/MacOS/vphone-cli"
        host.parent.mkdir(parents=True)
        host.symlink_to(self.host)
        (home / "library").symlink_to(self.root)
        (self.vm / "Disk.img").write_bytes(b"saved iPhone")
        (self.vm / "PatchReceipt.plist").write_bytes(plistlib.dumps({}))
        (home / "TestPhone.restore.log").write_text(log)
        env = dict(os.environ, SURFACE_IOS_HOME=str(home), SURFACE_IOS_MACHINE="TestPhone",
                   SURFACE_IOS_HOST="release")
        return dict(args=["scripts/ios-vm.sh", "install"], env=env)

    def retry_install(self, log):
        return subprocess.run(**self.prepare_install(log), timeout=10, capture_output=True, text=True)

    def test_resume_only_install(self):
        result = self.retry_install("Status: Restore Finished\nDONE\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.vm / "installed").exists())
        self.assertEqual((self.vm / "Disk.img").read_bytes(), b"saved iPhone")

    def test_refuses_a_second_install(self):
        install = self.prepare_install("DONE\n")
        with (self.root / "home/TestPhone.setup.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            result = subprocess.run(**install, timeout=10, capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("already in progress", result.stderr)
        self.assertFalse((self.vm / "installed").exists())

    def test_setup_is_over_once_every_program_of_it_has_ended(self):
        self.host.write_text("#!/bin/sh\necho $$ > \"$VPHONE_LIBRARY_ROOT/TestPhone/worker\"\nexec sleep 30\n")
        install = self.prepare_install("DONE\n")
        # Seen from its own folder, as Surface does.
        vm = self.root / "home/library/TestPhone"
        script = subprocess.Popen(**install, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.addCleanup(script.wait)
        self.addCleanup(script.kill)
        worker = self.vm / "worker"
        for _ in range(100):
            if worker.exists() and worker.read_text().strip():
                break
            time.sleep(.05)
        pid = int(worker.read_text())
        self.assertTrue(setting_up(vm))
        script.kill()
        script.wait()
        self.assertTrue(setting_up(vm), "what it started still works on the disk")
        os.kill(pid, signal.SIGKILL)
        for _ in range(100):
            if not setting_up(vm):
                break
            time.sleep(.05)
        self.assertFalse(setting_up(vm))

    @unittest.skipUnless(sys.platform == 'darwin', 'asks lsof of macOS who uses the disk')
    def test_a_crashed_host_does_not_block_the_install(self):
        with socket.socket(socket.AF_UNIX) as crashed:
            crashed.bind(str(self.vm / "vphone.sock"))
        result = self.retry_install("DONE\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.vm / "installed").exists())
        self.assertFalse((self.vm / "vphone.sock").exists())

    def resume(self, log):
        """Its program answers nothing here, so the last step fails at once."""
        words = self.prepare_install("DONE\n")
        words["args"] = ["scripts/ios-vm.sh", "resume"]
        words["env"]["PYTHONDONTWRITEBYTECODE"] = "1"
        home = self.root / "home"
        (home / "TestPhone.log").write_text(log)
        host = home / "runtime/VPhone.bundle/Contents/MacOS/vphone-cli"
        script = host.read_text()
        host.unlink()
        # Stays on for a while, as an iPhone does.
        host.write_text(script.replace("import os, signal", "import os, subprocess, signal", 1).replace(
            'if args[:2] == ["vm", "launch"]:', 'if args[:2] == ["vm", "launch"]:\n    (vm / "started").touch()\n'
            '    subprocess.Popen(["sleep", "3"], stdin=-3, stdout=-3, stderr=-3, close_fds=False)\n    sys.exit(0)', 1))
        host.chmod(0o700)
        result = subprocess.run(**words, timeout=20, capture_output=True, text=True)
        return result, (home / "TestPhone.log").read_text()

    def test_resume_installs_starts_and_tells_a_failed_check(self):
        result, log = self.resume("=== CFW install (host-mount) ===\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertTrue((self.vm / "installed").exists() and (self.vm / "started").exists(), result.stderr)
        self.assertTrue(log.endswith("=== First boot check ===\nError: first boot was not verified. Check VM status.\n"), log)
        self.assertFalse(setting_up(self.root / "home/library/TestPhone"), "the iPhone keeps the lock")

    def test_resume_does_not_install_twice(self):
        self.resume("CFW VM created.\n=== First boot check ===\n")
        self.assertTrue((self.vm / "started").exists())
        self.assertFalse((self.vm / "installed").exists())

    def test_refuses_incomplete_restore(self):
        result = self.retry_install("Status: Restore Failed\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("completed restore", result.stderr)
        self.assertFalse((self.vm / "installed").exists())

    def test_refuses_used_disk(self):
        disk = self.vm / "Disk.img"
        disk.write_bytes(b"existing data")
        result = self.restore()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("new empty disk", result.stderr)
        self.assertEqual(disk.read_bytes(), b"existing data")


if __name__ == "__main__":
    unittest.main()
