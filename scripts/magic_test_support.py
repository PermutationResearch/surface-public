"""Use the same launcher and working directory for every scraper integration check."""
import json
import os
import subprocess
import tempfile
from pathlib import Path

STARTUP_TIMEOUT = int(os.getenv('SURFACE_TEST_STARTUP_TIMEOUT', '600'))
ROOT = Path(__file__).resolve().parents[1]
SURFACE = Path(os.getenv('SURFACE_TEST_BIN', ROOT / 'surface')).resolve()


def check_launcher():
    # The first launch of a newly linked macOS binary can take far longer than
    # requests to a running process. Keep the per-request timeouts independent.
    print(f'Checking scraper startup on {SURFACE}', flush=True)
    with tempfile.TemporaryDirectory() as home:
        try:
            result = subprocess.run(
                [SURFACE, 'scrape', 'status'], cwd=ROOT, capture_output=True, text=True,
                env=dict(os.environ, SURFACE_OPTCHAT_DIR=home, SURFACE_SCRAPE_ENGINE='blood'),
                timeout=STARTUP_TIMEOUT,
            )
        except subprocess.TimeoutExpired as exc:
            raise RuntimeError(f'{SURFACE} did not complete scrape status in {STARTUP_TIMEOUT} seconds') from exc
    if result.returncode:
        raise RuntimeError(f'Scraper startup failed on {SURFACE}: {result.stderr[-400:]}')
    status = json.loads(result.stdout)
    if not status.get('installed') or not status.get('extras', {}).get('blood_browser'):
        raise RuntimeError(f'{SURFACE} needs Magic Scraper and a Blood Browser executable')
    print(f"Ready with Magic Scraper {status['version']}", flush=True)
