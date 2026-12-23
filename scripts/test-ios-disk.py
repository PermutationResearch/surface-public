"""The iPhone's disk helper on a small disk image of its own. Needs a Mac, no iPhone."""
import hashlib
import os
from pathlib import Path
import random
import subprocess
import sys
import tempfile
import unittest

HELPER = Path(__file__).resolve().parent/"ios-disk.py"
PAGE = 16384


@unittest.skipUnless(sys.platform == "darwin", "disk images need a Mac")
class Disk(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.image, self.changes = self.root/"Test.sparsebundle", self.root/"changes"
        self.mac("hdiutil", "create", "-size", "64m", "-fs", "APFS", "-type", "SPARSEBUNDLE",
                 "-volname", f"SurfaceTest{os.getpid()}", self.image)
        self.addCleanup(self.ask, "close")
        mount = self.mount()
        phone = mount/"surface-vphone-parked/library/Phone"
        phone.mkdir(parents=True)
        # Ten written megabytes, and a hole after them.
        self.first = random.Random(1).randbytes(10 << 20)
        with open(phone/"Disk.img", "wb") as file:
            file.write(self.first)
            file.truncate(20 << 20)
        self.mac("hdiutil", "detach", mount)
        self.before = self.sum()

    def mac(self, *words):
        return subprocess.run(words, check=True, capture_output=True, text=True, timeout=60).stdout

    def mount(self):
        out = self.mac("hdiutil", "attach", "-nobrowse", self.image)
        return Path(next(line for line in out.splitlines() if "/Volumes/" in line).split("\t")[-1])

    def ask(self, *words, fails=False):
        env = dict(os.environ, SURFACE_IOS_IMAGE=str(self.image), SURFACE_IOS_CHANGES=str(self.changes),
                   SURFACE_IOS_MACHINE="Phone")
        env.pop("SURFACE_IOS_HOME", None)
        done = subprocess.run([sys.executable, "-B", HELPER, *words], env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(done.returncode != 0, fails, done.stdout + done.stderr)
        return done.stdout + done.stderr

    def sum(self):
        parts = sorted(self.image.glob("bands/*"))
        return [hashlib.sha256(part.read_bytes()).hexdigest() for part in parts]

    def open(self):
        return Path(self.ask("open").strip().rsplit(" at ", 1)[1])/"surface-vphone-parked/library/Phone/Disk.img"

    def kept(self):
        return (self.changes/"Test.shadow").stat().st_blocks*512

    def test_changes_are_kept_beside_an_image_that_stays_as_it_was(self):
        disk = self.open()
        with open(disk, "r+b") as file:
            file.write(b"changed")
        self.ask("close")
        self.assertEqual(self.sum(), self.before)
        with open(self.open(), "rb") as file:
            self.assertEqual(file.read(7), b"changed")
        self.assertIn("Run `close` first", self.ask("forget", "--sure", fails=True))
        self.ask("close")
        self.ask("forget", fails=True)
        self.ask("forget", "--sure")
        with open(self.open(), "rb") as file:
            self.assertEqual(file.read(7), self.first[:7])

    def test_what_was_read_comes_from_the_mac_afterwards(self):
        disk = self.open()
        self.ask("warm", fails=True)
        self.ask("close")
        # Attached anew, so nothing of it is in memory yet.
        disk = self.open()
        with open(disk, "rb") as file:
            file.seek(4 << 20)
            file.read(3 << 20)
            file.seek(15 << 20)
            file.read(1 << 20)
        self.ask("learn", "0")
        empty = self.kept()
        size = disk.stat().st_blocks
        self.assertRegex(self.ask("warm"), r"^[3-9] MB now")
        self.assertGreater(self.kept() - empty, 3 << 20)
        self.assertEqual(disk.stat().st_blocks, size, "a hole stays a hole")
        self.assertEqual(disk.read_bytes()[:10 << 20], self.first)
        self.ask("close")
        self.assertEqual(self.sum(), self.before)

    def test_a_disk_in_use_is_left_alone(self):
        disk = self.open()
        self.ask("learn", "0")
        with open(disk, "rb"):
            self.assertIn("Stop the iPhone first", self.ask("warm", fails=True))

    def test_changes_are_not_put_on_an_image_that_changed(self):
        self.open()
        self.ask("close")
        mount = self.mount()
        self.assertIn("without a shadow file", self.ask("open", fails=True))
        (mount/"new").write_bytes(b"x"*100000)
        self.mac("hdiutil", "detach", mount)
        self.assertIn("was changed since", self.ask("open", fails=True))
        self.ask("forget", "--sure")
        self.open()


if __name__ == "__main__":
    unittest.main()
