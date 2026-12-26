#!/usr/bin/env python3
"""Install the pinned Magic Scraper commit into var/magic-scraper."""
import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PIN = json.loads((ROOT / 'third_party' / 'magic-scraper.json').read_text())
HOME = ROOT / 'var' / 'magic-scraper'
SRC = HOME / 'src'
VENV = HOME / 'venv'


def run(args, cwd=None):
    subprocess.run(args, cwd=cwd, check=True)


def main():
    if sys.version_info < (3, 11):
        raise SystemExit('Magic Scraper needs Python 3.11 or later')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--extra', action='append', default=[], choices=[
        'visual-capture', 'visual-ocr', 'document-layout', 'documents', 'vision', 'vision-vlm',
        'tableau', 'data', 'dev', 'document-tests', 'all',
    ], help='Add an optional dependency group from the pinned package. Repeat for multiple groups.')
    options = parser.parse_args()
    HOME.mkdir(parents=True, exist_ok=True)
    os.chmod(HOME, 0o700)
    if not (SRC / '.git').is_dir():
        run(['git', 'clone', '--filter=blob:none', PIN['repository'], str(SRC)])
    run(['git', 'fetch', '--depth', '1', 'origin', PIN['commit']], cwd=SRC)
    run(['git', 'checkout', '--detach', PIN['commit']], cwd=SRC)
    head = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=SRC, text=True).strip()
    if head != PIN['commit']:
        raise SystemExit('checked out %s, expected %s' % (head, PIN['commit']))
    python = VENV / ('Scripts/python.exe' if os.name == 'nt' else 'bin/python')
    pip = VENV / ('Scripts/pip.exe' if os.name == 'nt' else 'bin/pip')
    if not python.is_file():
        run([sys.executable, '-m', 'venv', str(VENV)])
    if not pip.is_file():
        run([str(python), '-m', 'ensurepip', '--default-pip'])
    run([str(pip), 'install', '--upgrade', 'pip'])
    groups = ['browser-capture', 'browsers', 'captcha', 'parquet', 'pdf-extraction', *options.extra]
    run([str(pip), 'install', f"{SRC}[{','.join(groups)}]", 'openpyxl>=3.1.0'])
    if (HOME / 'ms-playwright').is_dir():
        os.environ.setdefault('PLAYWRIGHT_BROWSERS_PATH', str(HOME / 'ms-playwright'))
    run([str(python), '-m', 'playwright', 'install', 'chromium'])
    scrapling = VENV / ('Scripts/scrapling.exe' if os.name == 'nt' else 'bin/scrapling')
    if scrapling.is_file():
        run([str(scrapling), 'install'])
    binary = VENV / ('Scripts/magic-scraper.exe' if os.name == 'nt' else 'bin/magic-scraper')
    if not binary.is_file():
        raise SystemExit('magic-scraper was not installed at %s' % binary)
    print(binary)


if __name__ == '__main__':
    main()
