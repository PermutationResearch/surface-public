"""Exercise cached-only provisioning without a real VM or Apple signing requests."""
import json
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import unittest
import zipfile


class CachedFirmware(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        self.cache = self.home / "cached firmware"
        self.cache.mkdir()
        host = self.home / "runtime/VPhone.bundle/Contents/MacOS/vphone-cli"
        host.parent.mkdir(parents=True)
        host.write_text("""#!/usr/bin/env python3
import json, os, sys, time
from pathlib import Path
args = sys.argv[1:]
if args[:2] == ["vm", "new"]:
    (Path(os.environ["VPHONE_LIBRARY_ROOT"]) / args[2]).mkdir()
elif args[:2] == ["vm", "launch"]:
    vm = Path(os.environ["VPHONE_LIBRARY_ROOT"]) / args[2]
    (vm / "udid-prediction.txt").write_text("ECID=123")
    for _ in range(100):
        if (vm / "stop").exists():
            break
        time.sleep(.05)
elif args[:2] == ["vm", "stop"]:
    (Path(os.environ["VPHONE_LIBRARY_ROOT"]) / args[2] / "stop").touch()
elif args[:2] == ["vm", "create"]:
    (Path(os.environ["VPHONE_ROOT"]) / "creation.json").write_text(json.dumps(args))
elif args != ["host", "preflight"]:
    sys.exit(1)
""")
        host.chmod(0o700)
        self.phone = self.archive("phone", "26.6.2", "23G90", "iPhone17,3")

    def archive(self, name, version, build, device):
        path = self.cache / (name + ".ipsw")
        manifest = dict(ProductVersion=version, ProductBuildVersion=build,
                        SupportedProductTypes=[device])
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr("BuildManifest.plist", plistlib.dumps(manifest))
        return str(path)

    def create(self):
        env = dict(os.environ, SURFACE_IOS_HOME=str(self.home), SURFACE_IOS_HOST="release",
                   SURFACE_IOS_IPSWS=str(self.cache), SURFACE_IOS_MACHINE="Surface16")
        return subprocess.run(["scripts/ios-vm.sh", "create-cached"], env=env,
                              capture_output=True, timeout=20, text=True)

    def test_local_paths(self):
        cloud = self.archive("cloud", "26.4", "23E5207q", "iPhone99,11")
        result = self.create()
        self.assertEqual(result.returncode, 0, result.stderr)
        args = json.loads((self.home / "creation.json").read_text())
        self.assertEqual(args[args.index("--iphone-source") + 1], self.phone)
        self.assertEqual(args[args.index("--cloudos-source") + 1], cloud)
        self.assertNotIn("--iphone-version", args)
        self.assertIn("DFU reported ECID", result.stdout)
        self.assertEqual(list((self.home / "library").iterdir()), [])

    def test_no_download_fallback(self):
        result = self.create()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Missing cached IPSW", result.stderr)
        self.assertFalse((self.home / "creation.json").exists())


if __name__ == "__main__":
    unittest.main()
