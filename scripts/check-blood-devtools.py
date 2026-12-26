"""Run the pinned Magic Scraper network and download tests on Blood."""
import os
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MODULES = (
    'test_fetch_stream_capture.py',
    'test_line_stream_capture.py',
    'test_native_downloads.py',
    'test_browser_files.py',
)
SELECTION = (
    'stream or combined_response_gate or popup_download or real_browser_files '
    'or native_redirect or native_download_is_guarded'
)


def main():
    tests = Path(sys.argv[1]).resolve() if sys.argv[1:] else ROOT / 'var/magic-scraper/src/tests'
    sys.path[:0] = [str(ROOT), str(tests)]
    from surface_app.magic_scraper_call import blood_executable, use_blood

    with tempfile.TemporaryDirectory() as tmp:
        os.environ['MAGIC_SCRAPER_DATA_DIR'] = tmp
        os.environ['PLAYWRIGHT_BROWSERS_PATH'] = str(Path(tmp) / 'empty')
        use_blood(blood_executable())
        import pytest

        return pytest.main(['-q', '--asyncio-mode=auto', '-k', SELECTION,
                            *[str(tests / filename) for filename in MODULES]])


if __name__ == '__main__':
    sys.exit(main())
