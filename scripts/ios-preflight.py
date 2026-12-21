"""Check the pinned local IPSWs and exercise a real DFU launch before extraction."""
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile


def cached_pair(directory):
    expected = [("26.6.2", "23G90"), ("26.4", "23E5207q")]
    found = {}
    for archive in directory.glob("*.ipsw"):
        if archive.name.startswith("."):
            continue
        try:
            with zipfile.ZipFile(archive) as z:
                manifest = plistlib.loads(z.read("BuildManifest.plist"))
        except (OSError, KeyError, ValueError, zipfile.BadZipFile, plistlib.InvalidFileException):
            continue
        build = manifest.get("ProductVersion"), manifest.get("ProductBuildVersion")
        if build == expected[0] and "iPhone17,3" not in manifest.get("SupportedProductTypes", []):
            continue
        if build in expected:
            if build in found:
                raise SystemExit(f"Multiple IPSWs for {build[1]}. Select a dedicated cache.")
            found[build] = archive
    for version, build in expected:
        if (version, build) not in found:
            raise SystemExit(f"Missing cached IPSW {version} ({build}). No download attempted.")
    return [found[key] for key in expected]


def probe(cli, library):
    # On slow disks the first launch of a new host can exceed vphone 3.1.1's
    # 30-second PCC deadline. Use a fresh identity and disk for every measurement.
    root = Path(tempfile.mkdtemp(prefix=".surface-probe-", dir=library))
    env = dict(os.environ, VPHONE_LIBRARY_ROOT=str(root))
    name = "SurfaceProbe"
    vm = root / name
    subprocess.run([cli, "vm", "new", name, "--cpu", "8", "--memory", "8192",
                    "--disk-size", "64"], env=env, stdout=subprocess.DEVNULL, check=True)
    trace = root / "launch.log"
    with trace.open("wb") as log:
        started = time.monotonic()
        proc = subprocess.Popen([cli, "vm", "launch", name, "--dfu", "-v"], env=env,
                                start_new_session=True, stdout=log, stderr=subprocess.STDOUT)
        try:
            while proc.poll() is None and time.monotonic() - started < 150:
                identity = vm / "udid-prediction.txt"
                if identity.is_file() and any(line.startswith("ECID=") and line[5:].strip()
                                              for line in identity.read_text().splitlines()):
                    elapsed = time.monotonic() - started
                    break
                time.sleep(.25)
            else:
                raise SystemExit(f"DFU did not report an ECID. See {trace}")
        finally:
            if proc.poll() is None:
                stop = subprocess.run([cli, "vm", "stop", name], env=env,
                                      stdout=log, stderr=subprocess.STDOUT)
                if stop.returncode:
                    raise SystemExit(f"DFU probe could not stop. See {trace}")
                proc.wait(timeout=90)
    if (vm / "vphone.sock").exists():
        raise SystemExit(f"Probe socket is still present. See {trace}")
    shutil.rmtree(root)
    return elapsed


def warm_up():
    library = Path(os.environ["VPHONE_LIBRARY_ROOT"])
    for _ in range(2):
        seconds = probe(os.environ["VPHONE_CLI"], library)
        print(f"DFU reported ECID in {seconds:.2f} s", flush=True)
        if seconds < 25:
            return
    raise SystemExit("DFU startup remains too close to the 30 s PCC timeout. Retry when disk load falls.")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "archives":
        print(*cached_pair(Path(sys.argv[2])), sep="\n")
    elif sys.argv[1:] == ["probe"]:
        warm_up()
    else:
        raise SystemExit("Usage: ios-preflight.py archives CACHE | probe")

