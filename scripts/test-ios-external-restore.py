"""Exercise the external restore path with simulated host and restore processes."""
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest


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

    def retry_install(self, log):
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
        return subprocess.run(["scripts/ios-vm.sh", "install"], env=env, timeout=10,
                              capture_output=True, text=True)

    def test_resume_only_install(self):
        result = self.retry_install("Status: Restore Finished\nDONE\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.vm / "installed").exists())
        self.assertEqual((self.vm / "Disk.img").read_bytes(), b"saved iPhone")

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
