"""Fetch the pinned upstream packages for Surface's native compatibility checks."""
from pathlib import Path
from urllib.request import urlopen
import hashlib
import json

root = Path(__file__).resolve().parents[1]
dest = root/'var/native-releases'
dest.mkdir(parents=True, exist_ok=True)
for item in json.loads((root/'surface_app/releases.json').read_text()).values():
    path = dest/item['file']
    if path.exists():
        data = path.read_bytes()
    else:
        with urlopen(item['url'],timeout=60) as response:
            data = response.read(8*1024*1024+1)
    if hashlib.sha256(data).hexdigest()!=item['sha256']:
        raise SystemExit(f'Unexpected SHA-256 for {path.name}. No files overwritten.')
    if not path.exists():
        with path.open('xb') as f:
            f.write(data)
    print('Verified',path.name)
