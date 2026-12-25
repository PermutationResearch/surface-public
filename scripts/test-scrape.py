"""Checks for the optional Magic Scraper bridge, using a stand-in program."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
SURFACE = ROOT / 'surface'
RUN = 'a' * 32

FAKE = r'''#!/usr/bin/env python3
import json, sys
args = sys.argv[1:]
if args[:1] == ["--version"]:
    print("magic-scraper 3.0.0a69")
    raise SystemExit(0)
if args[:1] == ["scrape"]:
    profile = args[args.index("--profile")+1] if "--profile" in args else None
    print(json.dumps({"status": "ok", "run_id": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                      "url": args[1], "stop": "done", "pages": 1, "profile": profile}))
    raise SystemExit(0)
if args[:1] == ["prepare-session"]:
    print(json.dumps({"status": "prepared", "profile": args[1], "url": args[2], "ok": True}))
    raise SystemExit(0)
if args[:1] == ["inspect-session"]:
    print(json.dumps({"status": "stored", "profile": args[1], "ok": True}))
    raise SystemExit(0)
if args[:1] == ["read"]:
    print(json.dumps({"status": "ok", "run_id": args[1], "section": "records",
                      "rows": [{"author": "Ada"}]}))
    raise SystemExit(0)
print("unknown command", file=sys.stderr)
raise SystemExit(3)
'''


class ScrapeBridge(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.fake = self.root / 'fake-scraper.py'
        self.fake.write_text(FAKE)
        self.env = dict(os.environ, SURFACE_OPTCHAT_DIR=str(self.root / 'data'),
                        SURFACE_TOKEN='fixture-token-value', SURFACE_MAGIC_SCRAPER=str(self.fake),
                        HOME=str(self.root), PYTHONNOUSERSITE='1')
        self.env.pop('SURFACE_SCRAPE_ALLOW_PRIVATE', None)

    def cli(self, *args, env=None):
        return subprocess.run([SURFACE, 'scrape', *args], env=env or self.env, text=True,
                              capture_output=True, cwd=self.root, timeout=15)

    def test_status_reports_the_stand_in(self):
        out = self.cli('status')
        self.assertEqual(out.returncode, 0, out.stderr)
        info = json.loads(out.stdout)
        self.assertTrue(info['installed'])
        self.assertEqual(info['pin']['commit'], '8206d57c63ef3b7e45a15d1e35d990f7049a76a2')

    def test_missing_install_is_reported(self):
        env = dict(self.env, SURFACE_MAGIC_SCRAPER='off')
        out = self.cli('status', env=env)
        self.assertNotEqual(out.returncode, 0)
        self.assertIn('install-magic-scraper', out.stdout)

    def test_refuses_local_and_credentialed_urls(self):
        for url in ('http://127.0.0.1/', 'file:///etc/passwd', 'https://user:secret@example.com/'):
            out = self.cli(url)
            self.assertNotEqual(out.returncode, 0, url)
            self.assertTrue(out.stderr)

    def test_scrape_and_read_round_trip(self):
        scraped = self.cli('https://1.1.1.1/list', '--row', '.item', '--field', 'name=.title',
                           '--profile', 'shop')
        self.assertEqual(scraped.returncode, 0, scraped.stderr)
        result = json.loads(scraped.stdout)
        self.assertEqual(result['run_id'], RUN)
        self.assertEqual(result['profile'], 'shop')
        prepared = self.cli('prepare', 'shop', 'https://1.1.1.1/login', '--ready-selector', '#ok', '--headed')
        self.assertEqual(prepared.returncode, 0, prepared.stderr)
        self.assertEqual(json.loads(prepared.stdout)['status'], 'prepared')
        inspected = self.cli('inspect', 'shop')
        self.assertEqual(inspected.returncode, 0, inspected.stderr)
        self.assertEqual(json.loads(inspected.stdout)['profile'], 'shop')
        read = self.cli('read', RUN, '--limit', '5')
        self.assertEqual(read.returncode, 0, read.stderr)
        self.assertEqual(json.loads(read.stdout)['rows'][0]['author'], 'Ada')

    def test_http_routes_need_the_token_and_return_records(self):
        process = subprocess.Popen(
            [SURFACE, 'serve', '--bind', '127.0.0.1:0', '--adb', 'off', '--no-ios'],
            env=self.env, stderr=subprocess.PIPE, text=True)
        self.addCleanup(lambda: (process.terminate(), process.wait(5), process.stderr.close()))
        base = process.stderr.readline().strip().split()[-1].split('/canvas')[0] + '/v1/'

        def call(path, data=None, token='fixture-token-value'):
            body = None if data is None else json.dumps(data).encode()
            req = urllib.request.Request(
                base + path, data=body,
                headers={'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json'})
            try:
                with urllib.request.urlopen(req, timeout=10) as res:
                    return res.status, json.load(res)
            except urllib.error.HTTPError as error:
                return error.code, json.load(error)

        self.assertEqual(call('scrape', token='wrong')[0], 401)
        status, info = call('scrape')
        self.assertEqual(status, 200)
        self.assertTrue(info['installed'])
        status, refused = call('scrape', {'url': 'http://127.0.0.1/'})
        self.assertEqual(status, 400)
        self.assertIn('Private', refused['error'])
        status, scraped = call('scrape', {'url': 'https://1.1.1.1/', 'profile': 'shop'})
        self.assertEqual(status, 200, scraped)
        self.assertEqual(scraped['run_id'], RUN)
        self.assertEqual(scraped['profile'], 'shop')
        status, prepared = call('scrape/session', {'profile': 'shop', 'url': 'https://1.1.1.1/login',
                                                   'ready_selector': '#ok', 'headed': True})
        self.assertEqual(status, 200, prepared)
        self.assertEqual(prepared['status'], 'prepared')
        status, inspected = call('scrape/session/shop')
        self.assertEqual(status, 200, inspected)
        self.assertEqual(inspected['profile'], 'shop')
        status, rows = call('scrape/' + RUN + '?limit=5')
        self.assertEqual(status, 200, rows)
        self.assertEqual(rows['rows'][0]['author'], 'Ada')


if __name__ == '__main__':
    unittest.main()
