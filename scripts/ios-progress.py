"""Read-only vphone 3.1.1 extraction telemetry for the local Surface launcher."""
import json
from pathlib import Path
import signal
import sys
import time
import zipfile


def archive_sizes(cache, iphone):
    # The staging directory uses a comma in the device ID. The cache uses "_".
    prefix = iphone.replace(",", "_")
    files = [p for p in cache.glob("*.ipsw") if not p.name.startswith(".")]
    ios = [p for p in files if p.name.startswith(prefix)]
    # The launcher uses a dedicated cache. Don't guess if it has multiple donors.
    cloud = [p for p in files if not p.name.startswith(("iPhone", "iPad"))]
    if len(ios) != 1 or len(cloud) != 1:
        return {}
    sizes = {}
    for folder, path in [(iphone, ios[0]), ("cloudOS", cloud[0])]:
        with zipfile.ZipFile(path) as archive:
            for entry in archive.infolist():
                if not entry.is_dir():
                    sizes[folder + "/" + entry.filename] = entry.file_size
    return sizes


def last_stage(log):
    if not log.is_file():
        return None
    with log.open("rb") as stream:
        stream.seek(max(0, log.stat().st_size - 16384))
        lines = stream.read().decode("utf-8", "replace").splitlines()
    for line in reversed(lines):
        if "vphoned ping succeeded" in line or "CFW VM created" in line:
            return None
        if line.startswith(("Error:", "[-]", "[!] Error")):
            return "failed"
        if "Restoring cloudOS" in line:
            return "cloud"
        if line.startswith("=== "):
            line = line.lower()
            if "restore" in line:
                return "restore"
            if "patch" in line:
                return "patch"
            if "cfw" in line:
                return "install"
            if "boot" in line:
                return "boot"
            return None
    return None


class Extraction:
    def __init__(self, folder, cache):
        self.folder = folder
        self.iphone = next(p for p in folder.glob("iPhone*_Restore") if p.is_dir())
        self.version = self.iphone.name.split("_")[1]
        self.sizes = archive_sizes(cache, self.iphone.name)
        self.total = sum(self.sizes.values())
        self.active = None
        self.completed = 0
        self.initial = 0
        stat = self.iphone.stat()
        self.started = getattr(stat, "st_birthtime", None)

    def measure(self):
        # A single disk read can take minutes on a busy external volume. While a
        # large entry is growing, stat just that file, never the whole archive.
        if self.active:
            path, expected = self.active
            stat = path.stat()
            if stat.st_size < expected:
                return self.completed + stat.st_size, stat.st_mtime
            self.active = None
        written, last, partial = 0, 0, 0
        for directory in (self.iphone, self.folder / "cloudOS"):
            for path in directory.rglob("*"):
                if not path.is_file():
                    continue
                stat = path.stat()
                key = path.relative_to(self.folder).as_posix()
                if self.sizes and key not in self.sizes:
                    continue
                size = self.sizes.get(key, stat.st_size)
                last = max(last, stat.st_mtime)
                if stat.st_size < size:
                    self.active = (path, size)
                    partial = stat.st_size
                written += min(stat.st_size, size)
        if self.active:
            self.completed = written - partial
        return written, last

    def snapshot(self):
        done, last = self.measure()
        if not self.started:
            self.started = time.time()
            self.initial = done
        elapsed = last - self.started
        speed = (done - self.initial) / elapsed if elapsed >= 10 else 0
        return dict(stage="extract", version=self.version, written=done, total=self.total,
                    updated=int(last or self.started), speed=round(speed),
                    eta=round((self.total - done) / speed) if speed > 0 and self.total > done else None)


def watch(vm, cache, log):
    extraction = None
    while True:
        try:
            if extraction is None:
                folder = max(vm.glob(".firmware-prepare-*"),
                             key=lambda p: p.stat().st_mtime, default=None)
                if folder:
                    extraction = Extraction(folder, cache)
            if extraction and extraction.folder.is_dir():
                if (extraction.folder / "cloudOS").is_dir():
                    yield extraction.snapshot()
                else:
                    # vphone moves cloudOS into the temporary PCC VM after extraction.
                    yield {"stage": last_stage(log) or "cloud"}
            else:
                extraction = None
                stage = last_stage(log)
                yield dict(stage=stage) if stage else None
        except (OSError, StopIteration, zipfile.BadZipFile):
            extraction = None
            yield None
        time.sleep(10)


if __name__ == "__main__":
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    for result in watch(*map(Path, sys.argv[1:])):
        print(json.dumps(result), flush=True)
