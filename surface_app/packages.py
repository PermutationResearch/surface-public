"""Read a packaged WebView app without unpacking files onto the host."""
from io import BytesIO
from pathlib import PurePosixPath
import json
import mimetypes
import plistlib
import re
from urllib.parse import unquote, urlsplit
from zipfile import BadZipFile, ZipFile, ZIP_STORED, ZIP_DEFLATED
from zlib import error as ZlibError

from .httpd import Failure, MIB

MAX_BUILD = 128*MIB
ORIGIN = 'https://surface-app.invalid'
TYPES = {'.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css',
         '.html': 'text/html', '.wasm': 'application/wasm', '.woff2': 'font/woff2',
         '.svg': 'image/svg+xml', '.json': 'application/json'}


def read_entry(archive, name, limit):
    item = archive.getinfo(name)
    if item.file_size > limit or item.compress_type not in (ZIP_STORED, ZIP_DEFLATED):
        raise Failure(413, 'App asset exceeds limits or uses unsupported compression')
    return archive.read(item)


class Package:
    @classmethod
    def detect(cls, data):
        if len(data) > MAX_BUILD:
            raise Failure(413, 'Package exceeds 128 MiB')
        if not data.startswith(b'PK'):
            return None
        try:
            archive = ZipFile(BytesIO(data))
            names = set(archive.namelist())
            if 'AndroidManifest.xml' in names and 'classes.dex' in names:
                base, platform = 'assets/', 'android'
                version, fallback = '', 'Android app'
            else:
                infos = [n for n in names if re.fullmatch(r'Payload/[^/]+\.app/Info\.plist', n)]
                if len(infos) != 1:
                    return None
                base, platform = infos[0][:-len('Info.plist')], 'ios'
                meta = plistlib.loads(read_entry(archive, infos[0], MIB))
                if not isinstance(meta, dict) or base+str(meta.get('CFBundleExecutable')) not in names:
                    raise ValueError('Missing executable')
                version = str(meta.get('CFBundleShortVersionString', ''))
                fallback = str(meta.get('CFBundleDisplayName') or meta.get('CFBundleName') or 'iOS app')
            for directory in ('public/', 'www/'):
                prefix = base+directory
                if prefix+'index.html' in names:
                    config = base+'capacitor.config.json'
                    settings = json.loads(read_entry(archive, config, MIB)) if config in names else {}
                    if not isinstance(settings, dict):
                        raise ValueError('Invalid configuration')
                    return cls(archive, prefix, platform, str(settings.get('appName') or fallback),
                               str(settings.get('appId') or ''), version, config in names)
            return None
        except (BadZipFile, RuntimeError, ValueError, KeyError, TypeError, OverflowError, EOFError,
                ZlibError, plistlib.InvalidFileException) as error:
            raise Failure(400, 'Cannot read package metadata') from error

    def __init__(self, archive, prefix, platform, name, identifier, version, capacitor):
        self.archive = archive
        self.prefix = prefix
        self.info = dict(platform=platform, name=name, id=identifier, version=version,
                         engine='Capacitor' if capacitor else 'WebView')

    def asset(self, url, document=False):
        if not url.startswith(ORIGIN+'/'):
            return None
        name = unquote(urlsplit(url).path[1:]) or 'index.html'
        if any(part in ('', '.', '..') for part in name.split('/')) or '\\' in name:
            return None
        if self.prefix+name not in self.archive.NameToInfo:
            if not document:
                return None
            name = 'index.html'
        ext = PurePosixPath(name).suffix.lower()
        kind = TYPES.get(ext) or mimetypes.guess_type(name)[0] or 'application/octet-stream'
        return kind, read_entry(self.archive, self.prefix+name, 32*MIB)
