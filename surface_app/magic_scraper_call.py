"""Call the installed Magic Scraper package with Surface's address policy."""
import asyncio
from importlib.util import find_spec
import json
import os
import shutil
import sys
from pathlib import Path


def blood_executable():
    local = Path(__file__).resolve().parents[1] / 'var/bin/blood-browser'
    return os.getenv('SURFACE_BLOOD_BROWSER') or (str(local) if local.is_file() else 'blood-browser')


def use_blood(executable):
    """Select the engine before the pinned package imports its browser consumers.

    This helper is a one-command child process. The package accepts a factory for
    page scraping but imports BrowserRuntime directly for sessions and other tools.
    """
    from magic_scraper import browser_runtime, stream_cdp

    if __package__:
        from .blood_streams import BloodStreams
    else:
        from blood_streams import BloodStreams
    stream_cdp.StreamCDP = BloodStreams

    class BloodRuntime(browser_runtime.BrowserRuntime):
        async def __aenter__(self):
            from playwright._impl._driver import compute_driver_executable
            from playwright.async_api import Error, async_playwright
            path = shutil.which(executable)
            if self.headless and not path:
                raise ValueError('Install blood-browser in var/bin or set SURFACE_BLOOD_BROWSER')
            self.playwright = await async_playwright().start()
            try:
                if not self.headless:
                    # Interactive profile preparation is explicitly requested.
                    # Start a fresh browser, never the user's running profile.
                    chrome = os.getenv('SURFACE_CHROME')
                    options = {}
                    if chrome:
                        options['executable_path'] = chrome
                    elif not Path(self.playwright.chromium.executable_path).is_file():
                        options['channel'] = 'chrome'
                    self.browser = await self.playwright.chromium.launch(headless=False, **options)
                    self.selected = 'chromium'
                    await self.probe_socket_policy(self.selected)
                    return self

                # Playwright's CDP client starts its own bundled Node, which
                # relays the pipe to Blood. No Chromium binary is launched.
                args = [str(Path(__file__).with_name('blood_cdp.cjs')), path, '--remote-debugging-pipe']
                if self.streams:
                    args.append('--site-per-process')
                self.browser = await self.playwright.chromium.launch(
                    executable_path=compute_driver_executable()[0], ignore_default_args=True,
                    args=args,
                    timeout=10000)
                self.selected = 'blood'
                self.stream_endpoint = self.browser
                await self.probe_socket_policy(self.selected)
                if self.popups:
                    try:
                        await self.probe_popups(self.selected)
                    except Error as error:
                        # Blood 0.1.1 sometimes exhausts its first popup heap
                        # loading the Playwright selector script. Retry only
                        # the synthetic probe in a fresh, isolated context.
                        if 'Page memory limit exceeded' not in str(error):
                            raise
                        await self.probe_popups(self.selected)
                if self.downloads:
                    await self.probe_downloads(self.selected)
                return self
            except BaseException:
                await self.__aexit__(*sys.exc_info())
                raise

    browser_runtime.BrowserRuntime = BloodRuntime

    # Keep policy enforcement on the original document. Use the same
    # bounded HTTP transport and routed DOM rendering as automatic mode, while
    # preserving force_render so failures cannot silently return static HTML.
    from magic_scraper import page_scrape

    class BloodPageReader(page_scrape.PageReader):
        async def start(self):
            if self.run.rendering is not None:
                runtime = await self._browser('chromium')
                self.run.rendering.update(started=True, engine=runtime.selected, transport='http')

    page_scrape.PageReader = BloodPageReader


def runtime_for(args):
    # Explicit native browser selections belong to the original CLI.
    engine = os.getenv('SURFACE_SCRAPE_ENGINE', 'blood')
    if engine not in ('blood', 'upstream'):
        raise ValueError('SURFACE_SCRAPE_ENGINE must be blood or upstream')
    if args[:1] == ['native'] and any(
            arg == '--browser' or arg.startswith('--browser=') for arg in args[2:]):
        return 'upstream'
    return engine


def main():
    args = sys.argv[1:]
    if args[:1] == ['--version']:
        from magic_scraper import __version__
        print(__version__)
        return 0
    if args[:1] == ['status-extras']:
        print(json.dumps(extras()))
        return 0
    if args[:2] == ['native', 'blood-check']:
        if __package__:
            from . import blood_check
        else:
            import blood_check
        return blood_check.main(args[2:], blood_executable(), use_blood)
    cache = Path(__file__).resolve().parents[1] / 'var/magic-scraper/ms-playwright'
    if cache.is_dir():
        os.environ.setdefault('PLAYWRIGHT_BROWSERS_PATH', str(cache))
    legacy = args[:2] == ['native', 'abom81-scraper']
    if legacy and os.getenv('SURFACE_LEGACY_DATA_DIR'):
        # Legacy modules cache these directories at import time.
        from abom81.config import settings
        root = Path(os.environ['SURFACE_LEGACY_DATA_DIR']).resolve()
        settings.knowledge_dir = root / 'knowledge'
        settings.sessions_dir = root / 'sessions'
        settings.generated_dir = root / 'generated_scrapers'
    if args[:1] in (['scrape'], ['prepare-session'], ['native']) and runtime_for(args) == 'blood':
        use_blood(blood_executable())
        if legacy:
            from abom81 import tableau
            if __package__:
                from .blood_tableau import establish
            else:
                from blood_tableau import establish
            tableau._establish = establish
    if legacy:
        from mcp_server import main as legacy_mcp
        sys.argv[:] = args[1:]
        return legacy_mcp()
    if __package__:
        from .scrape_records import install_record_rules
    else:
        from scrape_records import install_record_rules
    install_record_rules()
    if args[:1] == ['native']:
        if args[1:2] == ['mcp']:
            from magic_scraper.mcp import main as mcp
            return mcp(args[2:])
        from magic_scraper.cli import main as upstream
        from magic_scraper.commands import pages

        original_commands = pages.add_commands

        def add_commands(commands):
            original_commands(commands)
            commands.choices['scrape'].add_argument(
                '--allow-private', action='store_true',
                help='Allow private addresses for this authorized scrape only')

        pages.add_commands = add_commands
        sys.argv[:] = ['magic-scraper', *args[1:]]
        return upstream()
    allow_private = os.getenv('SURFACE_SCRAPE_ALLOW_PRIVATE') == '1'
    if args[:1] == ['scrape']:
        from magic_scraper.keychain import scrape
        parsed = parse_scrape(args[1:])
        parsed.setdefault('allow_private', allow_private)
        result = asyncio.run(scrape(**parsed))
        print(json.dumps(result, indent=2, allow_nan=False))
        return 0 if result.get('status') == 'ok' else 2
    if args[:1] == ['prepare-session']:
        from magic_scraper.sessions import PrepareSessionRequest, prepare_session
        parsed = parse_prepare(args[1:])
        parsed['allow_private'] = allow_private
        result = asyncio.run(prepare_session(PrepareSessionRequest.model_validate(parsed)))
        print(json.dumps(result, indent=2, allow_nan=False))
        return 0 if result.get('status') in (None, 'ok', 'ready', 'prepared') or result.get('ok') else 2
    if args[:1] == ['inspect-session']:
        from magic_scraper.sessions import ProfileLease
        if len(args) < 2:
            raise SystemExit('Name the profile to inspect')
        profile = ProfileLease(args[1], None, allow_expired=True)
        try:
            print(json.dumps(profile.metadata(), indent=2, allow_nan=False))
        finally:
            close = getattr(profile, 'close', None)
            if close:
                close()
        return 0
    if args[:1] == ['read']:
        from magic_scraper.keychain import read_result
        parsed = parse_read(args[1:])
        result = asyncio.run(read_result(**parsed))
        print(json.dumps(result, indent=2, allow_nan=False))
        return 2 if result.get('status') == 'unknown_section' else 0
    print('unknown command', file=sys.stderr)
    return 3


def parse_scrape(args):
    if not args:
        raise SystemExit('Give an http or https URL')
    out = {'url': args[0], 'fields': {}, 'required_fields': []}
    rest = args[1:]
    while rest:
        flag = rest.pop(0)
        if flag == '--allow-private':
            out['allow_private'] = True
        elif flag == '--render':
            out['render'] = rest.pop(0)
        elif flag == '--max-pages':
            out['max_pages'] = int(rest.pop(0))
        elif flag == '--row':
            out['row'] = rest.pop(0)
        elif flag == '--next-selector':
            out['next_selector'] = rest.pop(0)
        elif flag == '--required':
            out['required_fields'].append(rest.pop(0))
        elif flag == '--field':
            name, _, css = rest.pop(0).partition('=')
            out['fields'][name] = css
        elif flag == '--profile':
            out['access_profile'] = rest.pop(0)
        else:
            raise SystemExit('Unknown scrape option')
    if not out['fields']:
        out['fields'] = None
    if not out['required_fields']:
        out['required_fields'] = None
    return out


def parse_prepare(args):
    if len(args) < 2:
        raise SystemExit('Name the profile and the page to prepare')
    out = {'access_profile': args[0], 'url': args[1], 'headed': False}
    rest = args[2:]
    while rest:
        flag = rest.pop(0)
        if flag == '--headed':
            out['headed'] = True
        elif flag == '--ready-selector':
            out['ready_selector'] = rest.pop(0)
        elif flag == '--max-seconds':
            out['max_seconds'] = float(rest.pop(0))
        else:
            raise SystemExit('Unknown scrape option')
    if not out.get('ready_selector'):
        raise SystemExit('Give --ready-selector for the signed-in page')
    return out


def extras():
    blood = blood_executable()
    found = {'blood_browser': bool(blood and shutil.which(blood)), 'engine': runtime_for([])}
    # Inspect installation without executing optional packages on every status request.
    for name in ('playwright', 'scrapling', 'patchright', 'camoufox', 'twocaptcha', 'capsolver',
                 'pyarrow', 'pymupdf', 'rapidocr', 'docling', 'zendriver', 'openpyxl',
                 'rapidocr_onnxruntime', 'tableauscraper', 'polars', 'duckdb'):
        found[name] = find_spec(name) is not None
    return found


def parse_read(args):
    out = {'run_id': args[0], 'section': 'records', 'limit': 25, 'offset': 0}
    rest = args[1:]
    while rest:
        flag = rest.pop(0)
        if flag == '--section':
            out['section'] = rest.pop(0)
        elif flag == '--limit':
            out['limit'] = int(rest.pop(0))
        elif flag == '--offset':
            out['offset'] = int(rest.pop(0))
        else:
            raise SystemExit('Unknown scrape option')
    return out


if __name__ == '__main__':
    try:
        raise SystemExit(main())
    except SystemExit:
        raise
    except Exception as error:
        print(str(error), file=sys.stderr)
        raise SystemExit(3)
