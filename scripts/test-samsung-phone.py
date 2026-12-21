"""Exercise the launcher with a disposable phone tree and stub host tools."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

LAUNCHER = Path(__file__).with_name("samsung-phone.py").resolve()


class SamsungStart(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.root = self.home / "Samsung-Phone-Emulator"
        self.disk = self.root / "run-macos/S23-disk.img"
        self.stock = self.root / "boot-inputs/S23/disk.img"
        self.sidecars = [Path(str(self.disk) + suffix) for suffix in (".hwvault", ".efs-overlay")]
        for path in [self.stock, self.disk, *self.sidecars]:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"data")
        self.tool("adb", 'echo "$@" >> "$HOME/adb.log"')
        self.tool("lsof", 'if [ -n "$OWNER" ]; then echo p123; echo "c$OWNER"; else exit 1; fi')
        self.tool("hdiutil", 'echo "$@" >> "$HOME/mount.log"; exit 1')
        self.tool("Samsung-Phone-Emulator/tools/macos/run-stock.sh",
                  'echo "$DM2Q_SLOW_DISK $*" > "$HOME/launched"')

    def tool(self, path, script):
        file = self.home / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text("#!/bin/sh\n" + script + "\n")
        file.chmod(0o755)

    def launch(self, owner="", mounted=True):
        # Use a disposable HOME and override both volume paths before launch.
        env = dict(HOME=str(self.home), PATH=str(self.home), OWNER=owner)
        code = ("from pathlib import Path; import importlib.util,sys; "
                "spec=importlib.util.spec_from_file_location('launcher',sys.argv[1]); "
                "app=importlib.util.module_from_spec(spec); spec.loader.exec_module(app); "
                "app.VOLUME=Path(sys.argv[2]); app.IMAGE=Path(sys.argv[3]); app.launch()")
        return subprocess.run([sys.executable, "-B", "-c", code, LAUNCHER,
                               "/" if mounted else self.home / "offline", self.stock],
                              env=env, text=True, capture_output=True, timeout=10)

    def test_saved_phone_without_a_running_guest(self):
        result = self.launch()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.home / "launched").read_text().strip(),
                         "1 --firmware boot-inputs/S23 --ram 4G --run-seconds 0")
        self.assertEqual((self.home / "adb.log").read_text(), "start-server\n")

    def test_reuses_running_guest_without_tcp_connection(self):
        result = self.launch("dm2q-emu")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((self.home / "launched").exists())
        self.assertEqual((self.home / "adb.log").read_text(), "start-server\n")

    def test_unknown_owner_blocks_launch(self):
        self.assertNotEqual(self.launch("other").returncode, 0)
        self.assertFalse((self.home / "launched").exists())

    def test_missing_disk_or_sidecar_never_starts_setup(self):
        for file in [self.disk, *self.sidecars]:
            with self.subTest(file=file.name):
                file.unlink()
                self.assertNotEqual(self.launch().returncode, 0)
                self.assertFalse((self.home / "launched").exists())
                file.write_bytes(b"data")

    def test_stock_image_cannot_be_the_writable_disk(self):
        self.disk.unlink()
        self.disk.symlink_to(self.stock)
        self.assertNotEqual(self.launch().returncode, 0)
        self.assertFalse((self.home / "launched").exists())

    def test_failed_remount_does_not_start_a_new_phone(self):
        self.assertNotEqual(self.launch(mounted=False).returncode, 0)
        self.assertTrue((self.home / "mount.log").read_text().startswith("attach -nobrowse "))
        self.assertFalse((self.home / "launched").exists())


if __name__ == "__main__":
    unittest.main()
