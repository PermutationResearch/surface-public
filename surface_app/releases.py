"""Local release catalog. Only explicitly pinned files can be launched."""
import hashlib
import json
from pathlib import Path

from .httpd import Failure

ROOT = Path(__file__).resolve().parents[1]
FOLDER = ROOT/'var/native-releases'
CATALOG = json.loads((ROOT/'surface_app/releases.json').read_text())


def available():
    return [dict(id=key,name=entry['name'],file=entry['file'])
            for key,entry in CATALOG.items() if (FOLDER/entry['file']).is_file()]


def read(key):
    entry = CATALOG.get(key)
    if not entry or not (FOLDER/entry['file']).is_file():
        raise Failure(404,'Release unavailable')
    from .builds import LIMIT
    with (FOLDER/entry['file']).open('rb') as f:
        data = f.read(LIMIT+1)
    if hashlib.sha256(data).hexdigest()!=entry['sha256']:
        raise Failure(422,'File differs from the published release')
    return data,entry.get('controller')
