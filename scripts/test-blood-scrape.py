"""Exercise the pinned Magic Scraper and Blood Browser on a local fixture."""
import csv
import json
import os
import shutil
import subprocess
import tempfile
import threading
import unittest
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SURFACE = Path(os.environ.get('SURFACE_TEST_BIN', ROOT / 'surface')).resolve()
BLOOD = os.environ.get('SURFACE_BLOOD_BROWSER') or shutil.which(str(ROOT / 'var/bin/blood-browser')) or shutil.which('blood-browser')
VENV = ROOT / 'var/magic-scraper/venv'


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == '/robots.txt':
            body = b'User-agent: *\nAllow: /\n'
            mime = 'text/plain'
        elif self.path in ('/jobs', '/mixed', '/empty', '/loading'):
            graph = []
            if self.path in ('/jobs', '/mixed'):
                graph.append({'@type': 'NewsMediaOrganization', 'name': 'Daily', '@id': '#publisher'})
            if self.path == '/mixed':
                graph.append({'@type': 'JobPosting', 'title': 'Editor'})
            message = 'Loading...' if self.path == '/loading' else ''
            body = (f'<title>Job Listings</title><div id="root">{message}</div>'
                    f'<script type="application/ld+json">{json.dumps(graph)}</script>'
                    '<script>void 0</script>').encode()
            mime = 'text/html'
        elif self.path == '/reuse':
            body = (b'<html><body><b></b><script>document.querySelector("b").textContent = '
                    b'localStorage.getItem("test") || "missing"</script></body></html>')
            mime = 'text/html'
        else:
            name = 'Ada' if self.path == '/one' else 'Grace'
            link = '<a id="next" href="/two">Next</a>' if self.path == '/one' else ''
            body = (f'<!doctype html><html><body><main id="ready"></main>{link}'
                    '<script>localStorage.setItem("test", "fixture");'
                    'document.querySelector("main").innerHTML = '
                    f'"<article><b>{name}</b></article>";</script></body></html>').encode()
            mime = 'text/html'
        self.send_response(200)
        self.send_header('Content-Type', mime)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)


@unittest.skipUnless(BLOOD and VENV.exists(), 'needs Blood Browser and installed Magic Scraper')
class BloodScrape(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.env = dict(os.environ, SURFACE_OPTCHAT_DIR=str(Path(root.name).resolve()),
                        SURFACE_SCRAPE_ALLOW_PRIVATE='1',
                        PLAYWRIGHT_BROWSERS_PATH=str(Path(root.name) / 'empty'))
        server = ThreadingHTTPServer(('127.0.0.1', 0), Fixture)
        self.addCleanup(server.server_close)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        self.url = f'http://127.0.0.1:{server.server_port}/one'

    def cli(self, *args):
        out = subprocess.run([SURFACE, 'scrape', *args], cwd=ROOT, env=self.env,
                             capture_output=True, text=True, timeout=60, check=False)
        self.assertEqual(out.returncode, 0, (out.stderr, out.stdout[:1500]))
        return json.loads(out.stdout)

    def test_private_is_per_request(self):
        self.env.pop('SURFACE_SCRAPE_ALLOW_PRIVATE', None)
        for args in [(self.url, '--allow-private'), ('--allow-private', self.url)]:
            run = self.cli(*args, '--field', 'label=#next')
            self.assertEqual(self.cli('read', run['run_id'])['rows'][0]['label'], 'Next')
        denied = subprocess.run([SURFACE, 'scrape', self.url], env=self.env,
                                capture_output=True, text=True, timeout=20)
        self.assertNotEqual(denied.returncode, 0)
        self.assertIn('Private and local addresses', denied.stderr)

    def test_native_auto_exports(self):
        self.env.pop('SURFACE_SCRAPE_ALLOW_PRIVATE', None)
        with tempfile.TemporaryDirectory() as out:
            for name in ('jobs', 'empty', 'loading', 'mixed'):
                with self.subTest(page=name):
                    url = self.url.replace('/one', '/' + name)
                    result = subprocess.run([SURFACE, 'scrape', 'native', 'scrape', url,
                                             '--render', 'auto', '--allow-private', '--out', out],
                                            env=self.env, cwd=ROOT, capture_output=True, text=True,
                                            timeout=65)
                    self.assertIn(result.returncode, (0, 2), result.stderr)
                    run = json.loads(result.stdout)
                    with open(run['exported']['csv_path'], newline='', encoding='utf-8') as table:
                        records = list(csv.DictReader(table))
                    if name == 'mixed':
                        self.assertEqual([row['title'] for row in records], ['Editor'])
                    else:
                        self.assertEqual(run['quality']['completeness'], 0)
                        self.assertEqual(run['quality']['rows'], 0)
                        self.assertEqual(records, [])
                        exported = json.loads(Path(run['exported']['json_path']).read_text())
                        self.assertEqual(exported['records'], [])
                        self.assertEqual(run['exported']['section'], 'records')
                        if name == 'jobs':
                            self.assertEqual(run['sections']['json_ld'], 1)
                            self.assertIn('publisher_metadata_excluded', run['warnings'])

    def test_dynamic_pages_and_saved_records(self):
        run = self.cli(self.url, '--render', 'always', '--row', 'article', '--field', 'name=b',
                       '--required', 'name', '--max-pages', '2', '--next-selector', '#next')
        self.assertEqual(run['rendering']['engine'], 'blood')
        saved = self.cli('read', run['run_id'])
        native = self.cli('native', 'read', run['run_id'], '--section', 'records')
        self.assertEqual(native['rows'], saved['rows'])
        self.assertEqual([row['name'] for row in saved['rows']], ['Ada', 'Grace'])

    def test_auto_and_static_modes(self):
        self.assertTrue(self.cli('status')['extras']['blood_browser'])
        run = self.cli(self.url, '--render', 'auto', '--row', 'article', '--field', 'name=b',
                       '--max-pages', '2', '--next-selector', '#next')
        self.assertEqual(run['engine'], 'blood')
        self.env['SURFACE_BLOOD_BROWSER'] = '/missing/blood-browser'
        static = self.cli(self.url, '--render', 'off', '--field', 'label=#next')
        self.assertEqual(self.cli('read', static['run_id'])['rows'][0]['label'], 'Next')

    def test_authenticated_http_render(self):
        self.env.pop('SURFACE_SCRAPE_ALLOW_PRIVATE', None)
        token = 'local-fixture-token'
        with subprocess.Popen([SURFACE, 'serve', '--bind', '127.0.0.1:0', '--adb', 'off', '--no-ios'],
                              cwd=ROOT, env=dict(self.env, SURFACE_TOKEN=token),
                              stderr=subprocess.PIPE, text=True) as server:
            try:
                address = server.stderr.readline().split()[-1].split('/canvas')[0]
                data = json.dumps({'url': self.url, 'allow_private': True, 'render': 'always', 'row': 'article',
                                       'fields': {'name': 'b'}}).encode()
                req = urllib.request.Request(address + '/v1/scrape', data=data, headers={
                    'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json'})
                with urllib.request.urlopen(req, timeout=40) as response:
                    self.assertEqual(json.load(response)['rendering']['engine'], 'blood')
            finally:
                server.terminate()

    def test_devtools_capabilities(self):
        probe = """
import asyncio
from surface_app.magic_scraper_call import blood_executable, runtime_for, use_blood
from magic_scraper import captcha
defaults = (captcha.can_solve, captcha._SOLVERS)
assert runtime_for(['native', 'explore', '--browser', 'chromium']) == 'upstream'
assert runtime_for(['native', 'explore', '--browser=obscura']) == 'upstream'
use_blood(blood_executable())
assert (captcha.can_solve, captcha._SOLVERS) == defaults
from magic_scraper.browser_runtime import BrowserRuntime

async def run():
    async with BrowserRuntime(popups=True, downloads=True) as runtime:
        assert runtime.selected == 'blood'
        print(runtime.notes)

asyncio.run(run())
"""
        subprocess.run([VENV / 'bin/python', '-B', '-c', probe], cwd=ROOT, env=self.env,
                       timeout=45, check=True)

    @unittest.skipUnless(os.getenv('SURFACE_TEST_HEADED'), 'requires a visible browser')
    def test_visible_profile_reused_by_blood(self):
        prepared = self.cli('prepare', 'visible', self.url, '--ready-selector', 'article', '--headed')
        self.assertEqual(prepared['engine'], 'chromium')
        self.assertEqual(self.cli('inspect', 'visible')['storage_origin_count'], 1)
        run = self.cli(self.url.replace('/one', '/reuse'), '--render', 'always', '--profile', 'visible',
                       '--field', 'state=b', '--required', 'state')
        self.assertEqual(run['rendering']['engine'], 'blood')
        self.assertEqual(self.cli('read', run['run_id'])['rows'][0]['state'], 'fixture')

    def test_profile(self):
        prepared = self.cli('prepare', 'fixture', self.url, '--ready-selector', 'article')
        self.assertEqual(prepared['engine'], 'blood')
        profile = self.cli('inspect', 'fixture')
        self.assertEqual(profile['status'], 'stored')
        self.assertEqual(profile['storage_origin_count'], 1)
        run = self.cli(self.url, '--render', 'always', '--profile', 'fixture', '--row', 'article',
                       '--field', 'name=b')
        self.assertEqual(run['rendering']['engine'], 'blood')


if __name__ == '__main__':
    unittest.main()
