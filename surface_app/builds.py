"""Local interpretation of small development builds, without installation."""
from io import BytesIO
from struct import error as StructError
from zlib import error as ZlibError
from zipfile import ZipFile, BadZipFile, ZIP_STORED, ZIP_DEFLATED
import plistlib
import hashlib
from pathlib import Path
import os
import re

from .dalvik import Dex
from .native import NativeSimulator
from .uikit import Controller

LIMIT = 8 * 1024 * 1024


def member(archive, name):
    item = archive.getinfo(name)
    if item.file_size > LIMIT or item.compress_type not in (ZIP_STORED, ZIP_DEFLATED):
        raise ValueError('Build member exceeds native limits or uses unsupported compression')
    with archive.open(item) as stream:
        return stream.read(LIMIT+1)


def resource(program, name):
    with ZipFile(BytesIO(program.bundle)) as archive:
        return member(archive,program.resources[name])


def unpack(data):
    if not data.startswith(b'PK'):
        return data
    with ZipFile(BytesIO(data)) as archive:
        names = archive.namelist()
        if 'classes.dex' in names:
            return member(archive,'classes.dex')
        info = [name for name in names if re.fullmatch(r'Payload/[^/]+\.app/Info\.plist',name)]
        if not info and 'AndroidManifest.xml' in names and any(n.startswith('lib/') and n.endswith('.so') for n in names):
            raise ValueError('Native-only APK needs a native activity runtime. JNI calls from DEX are supported separately.')
        if len(info) != 1:
            raise ValueError('Expected an APK or IPA')
        metadata = plistlib.loads(member(archive,info[0]))
        if not isinstance(metadata,dict) or not isinstance(metadata.get('CFBundleExecutable'),str):
            raise ValueError('Missing app executable')
        return member(archive, info[0].removesuffix('Info.plist')+metadata['CFBundleExecutable'])


def secondary_dex(data, primary):
    if not data.startswith(b'PK'):
        return []
    with ZipFile(BytesIO(data)) as archive:
        files = [n for n in archive.namelist() if re.fullmatch(r'classes[0-9]+\.dex',n)]
        if not files:
            return []
        if len(files)>31 or set(files)!={f'classes{i}.dex' for i in range(2,len(files)+2)}:
            raise ValueError('Expected contiguous secondary DEX files up to classes32.dex')
        if len(primary)+sum(archive.getinfo(n).file_size for n in files)>64<<20:
            raise ValueError('Multidex exceeds 64 MiB')
        return [member(archive,f'classes{i}.dex') for i in range(2,len(files)+2)]


def gpu_allowed(data):
    if os.getenv('SURFACE_METAL')!='1':
        return False
    from .releases import CATALOG
    digest = hashlib.sha256(data).hexdigest()
    if digest in {CATALOG[k]['sha256'] for k in ('system','gpu')}:
        return True
    path = os.getenv('SURFACE_METAL_ALLOWLIST')
    return bool(path and digest in Path(path).read_text().splitlines())


def open_native(data, profile='phone', controller=None, *, live=False):
    if len(data) > LIMIT:
        raise ValueError('Native development builds must be at most 8 MiB')
    try:
        code = unpack(data)
        if code.startswith(b'dex\n'):
            def read(name):
                with ZipFile(BytesIO(data)) as archive:
                    return member(archive, name)
            extra = secondary_dex(data,code)
            program = Dex(code, read if data.startswith(b'PK') else None, extra=extra).start()
        else:
            from .simulator import PROFILES
            program = Controller(code,controller)
            if data.startswith(b'PK'):
                with ZipFile(BytesIO(data)) as archive:
                    info = next(n for n in archive.namelist() if re.fullmatch(r'Payload/[^/]+\.app/Info\.plist',n))
                    meta = plistlib.loads(member(archive,info))
                    program.info_dictionary = meta
                    prefix = info.removesuffix('Info.plist')
                    local = prefix+'en.lproj/Localizable.strings'
                    if program.launch=='_main' and local in archive.namelist():
                        program.localizations = plistlib.loads(member(archive,local))
                    program.resources = {name[len(prefix):]:name for name in archive.namelist()
                                         if name.startswith(prefix) and name.lower().endswith(('.mp4','.metallib','.nib','.storyboard','.storyboardc/info.plist'))}
                    if program.resources:
                        program.bundle = data
            if any(str(name).startswith(('_gl','_MTL')) for name in program.calls.values()) and gpu_allowed(data):
                from .metal_gpu import GPU
                try:
                    program.graphics = GPU(live=True) if live else GPU()
                except (OSError, RuntimeError) as exc:
                    raise ValueError('Metal initialization failed. Check SURFACE_ANGLE_DIR and GPU access.') from exc
            program = program.start(PROFILES[profile][:2])
            title = program.info_dictionary.get('CFBundleDisplayName') or program.info_dictionary.get('CFBundleName')
            if isinstance(title,str) and title:
                program.name = title+(' · '+controller if controller else '')
        if live and not getattr(program,'graphics',None):
            raise ValueError('Live GPU requires a trusted Metal-enabled iOS build with supported graphics imports')
        return NativeSimulator(program, profile)
    except (StructError, BadZipFile, KeyError, IndexError, TypeError, RuntimeError,
            ArithmeticError, AttributeError, StopIteration, ZlibError, plistlib.InvalidFileException, EOFError) as error:
        raise ValueError('Malformed or unsupported native development build') from error


def preview(data):
    """Static spec for callers that only want the initial screen."""
    return open_native(data).spec
