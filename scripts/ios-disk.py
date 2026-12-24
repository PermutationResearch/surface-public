"""Run a saved iPhone from a big, slow disk with little room on the Mac.

    python3 scripts/ios-disk.py open     attach it, with what changes kept on the Mac
    python3 scripts/ios-disk.py learn    while it starts: note what it reads
    python3 scripts/ios-disk.py warm     once it is off: copy that to the Mac too
    python3 scripts/ios-disk.py close    detach it, and keep what changed
    python3 scripts/ios-disk.py forget --sure    drop all that changed since `open`
    python3 scripts/ios-disk.py status

The disk image stays as it is. macOS writes to a shadow file instead, and reads
from there what was written there. So `warm` only has to write the same bytes
over themselves, and from then on they come from the Mac's own disk.
"""
import ctypes
import fcntl
import mmap
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import time

IMAGE = Path(os.environ.get("SURFACE_IOS_IMAGE", "/Volumes/LaCie/SurfaceIOS.sparsebundle"))
CHANGES = Path(os.environ.get("SURFACE_IOS_CHANGES", Path.home()/"Library/Application Support/Surface/ios-changes"))
MACHINE = os.environ.get("SURFACE_IOS_MACHINE", "SurfaceLocal16")
PAGE = mmap.PAGESIZE
KEEP_FREE = 3 << 30


def run(*words):
    done = subprocess.run(words, capture_output=True)
    if done.returncode:
        sys.exit(done.stderr.decode().strip() or f"{words[0]} failed")
    return done.stdout


def detach(device):
    """macOS can hold a disk for a moment after its last file was closed."""
    end = time.monotonic() + 15
    while True:
        done = subprocess.run(["hdiutil", "detach", device], capture_output=True, text=True)
        if not done.returncode:
            return
        if "Resource busy" not in done.stderr or time.monotonic() >= end:
            sys.exit(done.stderr.strip() or "hdiutil failed")
        time.sleep(0.5)


def shadow():
    return CHANGES/(IMAGE.stem + ".shadow")


def stamp():
    """What tells that the image is still the one that the shadow belongs to."""
    parts = [IMAGE] if IMAGE.is_file() else [IMAGE/"Info.plist", *sorted((IMAGE/"bands").iterdir())]
    return [[part.name, part.stat().st_size, part.stat().st_mtime_ns] for part in parts]


def attached():
    """The disk it is attached as, where it is mounted, and whether with the shadow."""
    for image in plistlib.loads(run("hdiutil", "info", "-plist"))["images"]:
        if Path(image["image-path"]).resolve() == IMAGE.resolve():
            entities = image["system-entities"]
            mounts = [entity["mount-point"] for entity in entities if entity.get("mount-point")]
            return entities[0]["dev-entry"], Path(mounts[0]) if mounts else None, "shadow-path" in image
    return None, None, False


def disk():
    _, mount, ours = attached()
    if not mount:
        sys.exit("The iPhone's disk is not attached. Run `open` first.")
    if not ours:
        sys.exit("The iPhone's disk is attached without a shadow file, so nothing is kept on the Mac.")
    home = Path(os.environ.get("SURFACE_IOS_HOME", mount/"surface-vphone-parked"))
    image = home/"library"/MACHINE/"Disk.img"
    if not image.is_file():
        sys.exit(f"There is no saved iPhone at {image.parent}")
    return image


def used(path):
    """Whether a program has this file open. No answer is not a no."""
    done = subprocess.run(["lsof", "-t", "--", str(path)], capture_output=True, text=True)
    if done.returncode not in (0, 1) or done.stderr.strip():
        sys.exit(f"Could not tell whether {path} is in use: {done.stderr.strip()}")
    return bool(done.stdout.strip())


def open_disk():
    device, mount, ours = attached()
    if ours and mount:
        return print(f"Already attached at {mount}")
    if device and mount:
        sys.exit(f"{IMAGE} is mounted without a shadow file. Eject {mount} first.")
    if device:
        detach(device)
    CHANGES.mkdir(mode=0o700, parents=True, exist_ok=True)
    known, now = CHANGES/"image.plist", stamp()
    if not shadow().exists():
        known.write_bytes(plistlib.dumps(now))
    elif not known.exists() or plistlib.loads(known.read_bytes()) != now:
        # The two would no longer fit together, and the volume would be damaged.
        sys.exit(f"{IMAGE} was changed since {shadow()} was made for it. `forget --sure` drops the changes.")
    run("hdiutil", "attach", "-nobrowse", "-shadow", str(shadow()), str(IMAGE))
    print(f"Attached at {attached()[1]}")


def pages(path, size):
    """One byte for each page, 1 if the Mac has it in memory, so if it was read."""
    libc = ctypes.CDLL(None, use_errno=True)
    libc.mmap.restype = ctypes.c_void_p
    libc.mmap.argtypes = [ctypes.c_void_p, ctypes.c_size_t, *[ctypes.c_int]*3, ctypes.c_longlong]
    libc.mincore.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_char_p]
    with open(path, "rb") as file:
        at = libc.mmap(None, size, mmap.PROT_READ, mmap.MAP_SHARED, file.fileno(), 0)
    count, table = (size + PAGE - 1)//PAGE, bytes(byte & 1 for byte in range(256))
    found = ctypes.create_string_buffer(count)
    while True:
        if libc.mincore(at, size, found):
            sys.exit(os.strerror(ctypes.get_errno()))
        yield int.from_bytes(found.raw[:count].translate(table), "little")


def learn(seconds):
    image, notes = disk(), CHANGES/f"{MACHINE}.read"
    size = image.stat().st_size
    count = (size + PAGE - 1)//PAGE
    seen = int.from_bytes(notes.read_bytes(), "little") if notes.exists() else 0
    end = time.monotonic() + seconds
    for now in pages(image, size):
        seen |= now
        new = notes.with_suffix(".new")
        new.write_bytes(seen.to_bytes(count, "little"))
        new.replace(notes)
        print(f"{seen.bit_count()*PAGE >> 20} MB read so far", flush=True)
        if time.monotonic() >= end:
            return
        # Each look costs a second of the processor, which the iPhone needs too.
        time.sleep(10)


def warm():
    image, notes = disk(), CHANGES/f"{MACHINE}.read"
    if not notes.exists():
        sys.exit("Nothing was noted yet. Run `learn` while the iPhone starts.")
    if used(image):
        sys.exit("Stop the iPhone first.")
    seen, done = notes.read_bytes(), 0
    with open(image, "r+b", buffering=0) as file:
        at = seen.find(1)
        while at >= 0:
            # Neighbours go together, a megabyte at most.
            end = at
            while end < len(seen) and seen[end] and end - at < (1 << 20)//PAGE:
                end += 1
            if shutil.disk_usage(CHANGES).free < KEEP_FREE:
                print("Stopped early: the Mac is short of space.")
                break
            data = os.pread(file.fileno(), (end - at)*PAGE, at*PAGE)
            # What was never written takes no room, and must not begin to.
            if data.count(0) != len(data):
                os.pwrite(file.fileno(), data, at*PAGE)
                done += len(data)
            at = seen.find(1, end)
        fcntl.fcntl(file.fileno(), fcntl.F_FULLFSYNC)
    print(f"{done >> 20} MB now come from the Mac's own disk")


def close():
    device, mount, _ = attached()
    if not device:
        return print("It is not attached.")
    detach(device)
    print("Detached. What changed is kept on the Mac.")


def forget(sure):
    if attached()[0]:
        sys.exit("Run `close` first.")
    if not sure:
        sys.exit("This drops all that the iPhone changed since the first `open`. Add --sure to do it.")
    shadow().unlink(missing_ok=True)
    (CHANGES/"image.plist").unlink(missing_ok=True)
    print("The iPhone is as the disk image has it.")


def status():
    _, mount, ours = attached()
    where = f"attached at {mount}" + ("" if ours else ", without a shadow file") if mount else "not attached"
    kept = shadow().stat().st_blocks*512 if shadow().exists() else 0
    print(f"{IMAGE}: {where}\n{kept >> 20} MB kept on the Mac, {shutil.disk_usage(Path.home()).free >> 20} MB free")


def main(words):
    match words:
        case ["open"]: open_disk()
        case ["learn"]: learn(600)
        case ["learn", seconds] if seconds.isdigit(): learn(int(seconds))
        case ["warm"]: warm()
        case ["close"]: close()
        case ["forget"]: forget(False)
        case ["forget", "--sure"]: forget(True)
        case ["status"]: status()
        case _: sys.exit(__doc__.strip())


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except KeyboardInterrupt:
        # How `learn` ends when the iPhone is up. What it noted is kept.
        print()
