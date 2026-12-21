"""Restore a newly prepared vphone guest with fast local NVRAM and SEP storage."""
import os
from pathlib import Path
import plistlib
import re
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time


def wait_until(proc, ready, description):
    deadline = time.monotonic() + 150
    while proc.poll() is None and time.monotonic() < deadline:
        if ready():
            return
        time.sleep(0.25)
    raise RuntimeError(f"DFU did not report {description}")


def device_id(vm):
    path = vm / "udid-prediction.txt"
    if path.is_file():
        for line in path.read_text().splitlines():
            if re.fullmatch(r"ECID=0x[0-9a-fA-F]+", line):
                return line[5:]
    return None


def initialize(cli, vm, log):
    """Use the regular host to generate this machine's own identity."""
    proc = subprocess.Popen([cli, "vm", "launch", vm.name, "--dfu", "-v"],
                            stdout=log, stderr=subprocess.STDOUT)
    try:
        wait_until(proc, lambda: device_id(vm), "the machine identity")
    finally:
        if proc.poll() is None:
            subprocess.run([cli, "vm", "stop", vm.name], check=True,
                           stdout=log, stderr=subprocess.STDOUT)
        proc.wait(timeout=90)


def restore(cli, hv, vm):
    if vm.is_symlink() or not vm.is_dir():
        raise ValueError("Expected a local VM directory")
    disk = vm / "Disk.img"
    for name in ("Disk.img", "config.plist", "SEPStorage", "OpenAVB.bin", "OpenSEP.bin"):
        if not stat.S_ISREG((vm / name).lstat().st_mode):
            raise ValueError(f"Expected a regular VM file for {name}")
    if disk.stat().st_blocks or any(vm.glob("*.sock")):
        raise ValueError("External restore requires a stopped VM with a new empty disk")
    if not any(vm.glob("iPhone*_Restore/BuildManifest.plist")):
        raise ValueError("Run firmware preparation first")
    config = plistlib.loads((vm / "config.plist").read_bytes())
    if (config["diskImage"], config["nvramStorage"], config["sepStorage"]) != (
            "Disk.img", "nvram.bin", "SEPStorage"):
        raise ValueError("Only the standard vphone storage layout is supported")

    with (vm / "dfu.log").open("ab") as log:
        initialize(cli, vm, log)
    ecid = device_id(vm)
    if not ecid:
        raise RuntimeError("No ECID after DFU startup")
    state = Path(tempfile.mkdtemp(prefix="surface-restore-", dir="/private/tmp"))
    print(f"Temporary VM state in {state}", flush=True)
    for name in ("SEPStorage", "nvram.bin"):
        source = vm / name
        if source.exists():
            if not stat.S_ISREG(source.lstat().st_mode):
                raise ValueError(f"Invalid VM state file {name}")
            shutil.copyfile(source, state / name)

    usb, mux = vm / "vphone-usb.sock", vm / "vphone-usbmuxd.sock"
    command = [
        hv, "--config", vm / "config.plist", "--dfu", "--headless", "--boot-disk",
        "--wd", "0", "--dram-mb", str(config["memorySize"] // (1024 * 1024)),
        "--smp", str(config["cpuCount"]), "--ecid", ecid,
        "--rom", vm / "OpenAVB.bin", "--opensep", vm / "OpenSEP.bin",
        "--nvram", state / "nvram.bin", "--sep-storage", state / "SEPStorage",
        "--disk", disk, "--usb-sock", usb, "--usbmuxd-sock", mux,
    ]
    with (state / "guest.log").open("wb") as log:
        proc = subprocess.Popen(command, cwd=vm, stdin=subprocess.DEVNULL,
                                stdout=log, stderr=subprocess.STDOUT)
        try:
            wait_until(proc, lambda: usb.is_socket() and mux.is_socket(), "USB readiness")
            time.sleep(4)
            if proc.poll() is not None:
                raise RuntimeError("DFU stopped before restore")
            result = subprocess.run([cli, "restore", vm.name, "-v"])
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGINT)
            proc.wait(timeout=90)

    # Keep the staged files until the host has exited and every copy succeeded.
    # Rename within the destination volume so a partial write cannot truncate state.
    for name in ("SEPStorage", "nvram.bin"):
        staging = vm / (name + ".restoring")
        with staging.open("xb") as out, (state / name).open("rb") as source:
            shutil.copyfileobj(source, out)
        staging.replace(vm / name)
    shutil.copyfile(state / "guest.log", vm / "restore-guest.log")
    shutil.rmtree(state)
    result.check_returncode()


if __name__ == "__main__":
    os.umask(0o077)
    name = sys.argv[1]
    if not re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9_.-]*", name):
        sys.exit("Invalid VM name")
    try:
        restore(os.environ["VPHONE_CLI"], os.environ["SURFACE_RESTORE_HOST"],
                Path(os.environ["VPHONE_LIBRARY_ROOT"]) / name)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(f"Error: {error}")
