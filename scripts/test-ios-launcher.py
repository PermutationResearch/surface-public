"""What the iPhone launcher has the pinned host do. No real host, guest or firmware is used."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

LAUNCHER = Path(__file__).resolve().parent/"ios-vm.sh"


class Launcher(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        (self.root/"library/Phone").mkdir(parents=True)
        host = self.root/"runtime/VPhone.bundle/Contents/MacOS/vphone-cli"
        host.parent.mkdir(parents=True)
        host.write_text('#!/bin/sh\necho "$@" >> "$VPHONE_ROOT/asked"\n')
        host.chmod(0o700)

    def run_with(self, *words):
        env = dict(os.environ, SURFACE_IOS_HOME=str(self.root), SURFACE_IOS_MACHINE="Phone", SURFACE_IOS_HOST="release")
        done = subprocess.run(["bash", LAUNCHER, *words], env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60)
        asked = self.root/"asked"
        lines = asked.read_text().splitlines() if asked.exists() else []
        asked.unlink(missing_ok=True)
        return done.returncode, lines, done.stdout + done.stderr

    def test_a_copy_can_run_beside_the_first(self):
        code, asked, said = self.run_with("copy", "Phone-2")
        self.assertEqual((code, asked), (0, ["vm clone Phone Phone-2 --new-identity"]), said)
        self.assertIn("SURFACE_IOS_MACHINE=Phone-2", said)

    def test_a_copy_replaces_nothing_and_stays_in_the_library(self):
        for name in ("Phone", "../away", "--help", ""):
            code, asked, _ = self.run_with("copy", name)
            self.assertEqual((code, asked), (1, []), name)

    def test_a_state_is_kept_and_put_back(self):
        self.assertEqual(self.run_with("keep", "clean")[:2], (0, ["vm snapshot create Phone clean"]))
        self.assertEqual(self.run_with("back", "clean", "--sure")[:2], (0, ["vm snapshot revert Phone clean --force"]))
        # The host would ask, and wait for an answer that nobody can give.
        code, asked, said = self.run_with("back", "clean")
        self.assertEqual((code, asked), (1, []))
        self.assertIn("--sure", said)
        self.assertEqual(self.run_with("kept")[:2], (0, ["vm snapshot list Phone"]))
        self.assertEqual(self.run_with("back")[:2], (1, []))

    def test_nothing_is_copied_from_an_iphone_that_is_not_there(self):
        (self.root/"library/Phone").rmdir()
        for words in (("copy", "Phone-2"), ("keep", "clean"), ("back", "clean")):
            self.assertEqual(self.run_with(*words)[:2], (1, []), words)


if __name__ == "__main__":
    unittest.main()
