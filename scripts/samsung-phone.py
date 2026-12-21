#!/usr/bin/env python3
"""Opt-in macOS launcher for an already provisioned Samsung phone."""
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import time

LABEL = "com.surface.samsung"
HOME = Path.home()
ROOT = HOME / "Samsung-Phone-Emulator"
VOLUME = Path("/Volumes/SurfaceAndroid")
IMAGE = Path("/Volumes/LaCie/surface-android.sparseimage")
LOG = HOME / "Library/Logs/surface-samsung.log"


def install():
    # launchd owns the VM separately so restarting Surface leaves Android running.
    plist = HOME / f"Library/LaunchAgents/{LABEL}.plist"
    plist.parent.mkdir(parents=True, exist_ok=True)
    service = dict(Label=LABEL, ProgramArguments=[sys.executable, str(Path(__file__).resolve())],
                   EnvironmentVariables={"PATH": "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"},
                   StandardOutPath=str(LOG), StandardErrorPath=str(LOG), ProcessType="Interactive")
    data = plistlib.dumps(service)
    if plist.exists() and plist.read_bytes() != data:
        raise SystemExit(f"Existing launch configuration differs: {plist}")
    if not plist.exists():
        plist.write_bytes(data)
    domain = f"gui/{os.getuid()}"
    if subprocess.run(["launchctl", "print", f"{domain}/{LABEL}"], stdout=subprocess.DEVNULL,
                      stderr=subprocess.DEVNULL).returncode:
        subprocess.run(["launchctl", "bootstrap", domain, plist], check=True)


def mount_storage():
    if not VOLUME.is_mount():
        print(f"Waiting for {IMAGE}", flush=True)
        while not IMAGE.is_file() and not VOLUME.is_mount():
            time.sleep(5)
        if not VOLUME.is_mount():
            subprocess.run(["hdiutil", "attach", "-nobrowse", IMAGE], check=True)
    if not VOLUME.is_mount():
        raise RuntimeError(f"Expected the existing Android volume at {VOLUME}")


def in_use(disk):
    result = subprocess.run(["lsof", "-nP", "-Fpc", disk], capture_output=True, text=True)
    if result.returncode == 1 and not result.stdout and not result.stderr:
        return False
    commands = [s[1:] for s in result.stdout.splitlines() if s.startswith("c")]
    if result.returncode or commands != ["dm2q-emu"]:
        raise RuntimeError(f"Cannot confirm exclusive use of {disk}: {result.stderr or commands}")
    return True


def launch():
    mount_storage()
    inputs = ROOT / "boot-inputs/S23"
    disk = ROOT / "run-macos/S23-disk.img"
    # Never let run-stock.sh's first-run copy replace a missing user disk.
    for path in (disk, Path(str(disk) + ".efs-overlay"), Path(str(disk) + ".hwvault")):
        if not path.is_file() or not path.stat().st_size:
            raise RuntimeError(f"Missing saved phone state: {path}")
    if disk.samefile(inputs / "disk.img") or disk.stat().st_size != (inputs / "disk.img").stat().st_size:
        raise RuntimeError("Expected the existing writable clone, separate from the firmware")
    # dm2q registers its chosen port as emulator-N. An additional adb connect
    # to localhost would compete with that transport for the same USB device.
    subprocess.run(["adb", "start-server"], check=True)
    if in_use(disk):
        print("Reusing running SM-S916B", flush=True)
        return
    os.chdir(ROOT)
    os.environ["DM2Q_SLOW_DISK"] = "1"
    print(f"Starting SM-S916B from {disk}", flush=True)
    os.execl("/bin/sh", "sh", "tools/macos/run-stock.sh", "--firmware", "boot-inputs/S23",
             "--ram", "4G", "--run-seconds", "0")


if __name__ == "__main__":
    if sys.argv[1:] == ["--install"]:
        install()
    elif not sys.argv[1:]:
        launch()
    else:
        sys.exit("usage: samsung-phone.py [--install]")

