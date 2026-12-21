"""Verify the launcher against a small, partially extracted pair of IPSWs."""
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import tempfile
import time
import unittest
import urllib.request
import zipfile


class Progress(unittest.TestCase):
    def test_live_extraction(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            staging = home / "library/Surface16/.firmware-prepare-fixture"
            phone = staging / "iPhone17,3_26.6.2_23G90_Restore"
            phone.mkdir(parents=True)
            cloud = staging / "cloudOS"
            cloud.mkdir()
            cache = home / "ipsws"
            cache.mkdir()
            for name, size in [(phone.name.replace(",", "_"), 8000), ("cloud", 2000)]:
                with zipfile.ZipFile(cache / (name + ".ipsw"), "w", zipfile.ZIP_DEFLATED) as z:
                    z.writestr("payload", b"x" * size)
            (phone / "payload").write_bytes(b"x" * 2500)
            (phone / "extra").write_bytes(b"ignored")
            (staging.parent / "Disk.img").write_bytes(b"ignored")
            token = secrets.token_hex(24)
            env = dict(os.environ, SURFACE_IOS_PORT="0", SURFACE_IOS_HOME=tmp,
                       SURFACE_IOS_MACHINE="Surface16", SURFACE_IOS_IPSWS=str(cache),
                       SURFACE_OPTCHAT_DIR=tmp, SURFACE_OPTCHAT_URL="", SURFACE_TOKEN=token)
            with subprocess.Popen(["scripts/ios-vm.sh", "serve"], stderr=subprocess.PIPE,
                                  text=True, env=env) as server:
                try:
                    url = re.search(r"http://127\.0\.0\.1:\d+", server.stderr.readline())[0]
                    request = urllib.request.Request(url + "/v1/devices",
                                                     headers={"Authorization": "Bearer " + token})

                    def wait_for(written):
                        for _ in range(80):
                            with urllib.request.urlopen(request, timeout=4) as response:
                                sample = json.load(response).get("ios_setup") or {}
                            if sample.get("written") == written:
                                return sample
                            time.sleep(0.2)
                        self.fail(f"Expected {written} extracted bytes, got {sample}")

                    first = wait_for(2500)
                    self.assertEqual(first["total"], 10000)
                    self.assertEqual(first["version"], "26.6.2")
                    self.assertIsNone(first["eta"])
                    (phone / "payload").write_bytes(b"x" * 8000)
                    current = cloud / "payload"
                    current.write_bytes(b"x" * 1000)
                    modified = time.time() + 20
                    os.utime(current, (modified, modified))
                    second = wait_for(9000)
                    self.assertGreater(second["speed"], 0)
                    self.assertAlmostEqual(second["eta"], 1000 / second["speed"], delta=1)
                    cloud.rename(staging / ".pcc-restoration-fixture")
                    (home / "Surface16.log").write_text("[*] Restoring cloudOS in a temporary vphone VM")
                    self.assertEqual(wait_for(None).get("stage"), "cloud")
                finally:
                    server.terminate()
                    server.wait(timeout=10)


if __name__ == "__main__":
    unittest.main()
