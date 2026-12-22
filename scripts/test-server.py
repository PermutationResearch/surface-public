"""Run against a throwaway server, never the installed service."""
import http.client
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile

BINARY = Path(sys.argv.pop(1)).resolve()
TOKEN = "isolated-test-control-credential"
AUTH = {"Authorization": "Bearer " + TOKEN}
JSON = dict(AUTH, **{"Content-Type": "application/json"})


class Server(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.start()

    def start(self):
        env = dict(os.environ, SURFACE_TOKEN=TOKEN, SURFACE_OPTCHAT_URL="",
                   SURFACE_ADB="no-such-adb",
                   SURFACE_OPTCHAT_DIR=self.temp.name)
        self.server = subprocess.Popen([BINARY, "serve", "--bind", "127.0.0.1:0"],
                                       env=env, stderr=subprocess.PIPE, text=True)
        self.addCleanup(self.stop)
        line = self.server.stderr.readline()
        self.assertIn("http://127.0.0.1:", line)
        self.port = int(line.split(":")[-1].split("/")[0])

    def stop(self):
        if self.server.poll() is None:
            self.server.terminate()
            self.server.wait(5)
        self.server.stderr.close()

    def request(self, path, data=None, headers=None, method=None, status=200):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
        try:
            if data is not None and not isinstance(data, bytes):
                data = json.dumps(data)
            conn.request(method or ("POST" if data is not None else "GET"),
                         "/v1/" + path, data, JSON if headers is None else headers)
            response = conn.getresponse()
            body = response.read()
            self.assertEqual(response.status, status, body[:200])
            return json.loads(body) if response.getheader("Content-Type").startswith("application/json") else body
        finally:
            conn.close()

    def test_authorization(self):
        self.request("sessions", headers={}, status=401)
        self.request("sessions", headers=dict(AUTH, Host="untrusted.invalid"), status=403)
        self.request("sessions", {}, dict(JSON, Origin="https://untrusted.invalid"), status=403)
        self.request("sessions", {}, AUTH, status=415)
        self.request("sessions", b"{", status=400)
        self.request("chats", [], status=400)
        self.assertEqual(self.request("sessions")["sessions"], [])

    def test_phones_need_the_token_and_say_when_adb_is_missing(self):
        for path in ("devices", "devices/p/tree", "devices/p/video"):
            self.request(path, headers={}, status=401)
        self.request("devices/p/actions", {}, dict(JSON, Origin="https://untrusted.invalid"), status=403)
        for path in ("devices/p", "devices/p/screenshot.png", "devices/p/video"):
            self.request(path, headers=AUTH, status=404)
        listed = self.request("devices", headers=AUTH)
        self.assertEqual(listed["devices"], [])
        self.assertIn("could not run no-such-adb", listed["problem"])

    def test_input_limits(self):
        self.request("sessions", b"", dict(JSON, **{"Content-Length": "1048577"}), status=413)
        self.request("sessions", {"appp": "condo"}, status=400)
        self.request("sessions", {"app": "../condo"}, status=400)
        chat = self.request("chats", {})["chat"]["id"]
        self.request("chats/"+chat+"/messages", {"text":"x"*1048577}, status=413)
        self.assertEqual(self.request("chats/"+chat)["messages"], 1)

    def test_stream_authorization(self):
        upgrade = {"Connection":"Upgrade", "Upgrade":"websocket",
                   "Sec-WebSocket-Version":"13", "Sec-WebSocket-Key":"dGhlIHNhbXBsZSBub25jZQ=="}
        self.request("stream", headers=upgrade, status=401)
        self.request("stream", headers=dict(upgrade, **AUTH, Origin="https://untrusted.invalid"), status=403)
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
        self.addCleanup(conn.close)
        conn.request("GET", "/v1/stream", headers=dict(upgrade, **AUTH))
        response = conn.getresponse()
        self.addCleanup(response.close)
        self.assertEqual(response.status, 101)
        self.assertEqual(response.getheader("Upgrade").lower(), "websocket")

    def test_reports_and_images(self):
        created = self.request("chats", {"app": "condo"})
        chat = "chats/" + created["chat"]["id"]
        session = "sessions/" + created["session"]["id"]
        self.assertFalse(self.request(session+"/actions", {"actions": "invalid"})["ok"])
        image = self.request(session+"/screenshot.png")
        png = dict(AUTH, **{"Content-Type": "image/png"})
        self.assertTrue(self.request(session+"/diff", image, png)["ok"])
        out = self.request(chat+"/subagents", {"task":"ticket"})
        self.assertTrue(out["report"]["ok"])
        self.assertFalse(self.request(session+"/diff", image, png)["ok"])
        self.assertNotIn("contains Hello desk", json.dumps(out["view"]))
        self.assertFalse(self.request(chat+"/subagents", {"task":"ticket"})["report"]["ok"])
        self.assertIn("fail", json.dumps(self.request(chat+"/view")).lower())
        parts = self.request(chat+"/zoom", {"id":0, "n":3})["text"]
        self.assertEqual(len(parts.splitlines()), 2)
        self.request(chat+"/zoom", {"id":0, "n":99}, status=400)
        self.request(chat, method="DELETE")
        self.assertEqual(self.request("sessions")["sessions"], [])

    def test_sessions_are_independent(self):
        from concurrent.futures import ThreadPoolExecutor
        def drive(index):
            session = "sessions/" + self.request("sessions", {})["id"]
            action = {"type":"memory", "key":"worker", "value":index}
            self.assertTrue(self.request(session+"/actions", action)["ok"])
            self.assertEqual(self.request(session+"/recording")["memory"], {"worker":index})
            return session
        with ThreadPoolExecutor(max_workers=8) as workers:
            opened = list(workers.map(drive, range(32)))
        self.assertEqual(len(self.request("sessions")["sessions"]), 32)
        self.assertEqual(len(set(opened)), 32)
        for session in opened:
            self.request(session, method="DELETE")
        self.assertEqual(self.request("sessions")["sessions"], [])

    @unittest.skipIf((BINARY.parent / "surface_app").is_dir(), "the Python app also opens native builds, see test-webview.py")
    def test_packaged_apps(self):
        """The app itself is tried in crates/surface-webapp, as that needs Chrome."""
        kind = dict(AUTH, **{"Content-Type": "application/octet-stream"})
        native = io.BytesIO()
        with zipfile.ZipFile(native, "w") as package:
            package.writestr("AndroidManifest.xml", "x")
            package.writestr("classes.dex", "x")
        self.request("builds", b"PK", {"Content-Type": kind["Content-Type"]}, status=401)
        self.request("builds", b"PK", status=415)
        self.request("builds", b"PK damaged", kind, status=400)
        reply = self.request("builds", native.getvalue(), kind, status=422)
        self.assertIn("not web pages", reply["detail"])
        # Large packages are accepted there, and nowhere else.
        large = b"PK" + bytes(2 << 20)
        self.request("builds", large, kind, status=400)
        self.request("sessions", large, kind, status=415)
        self.assertEqual(self.request("sessions")["sessions"], [])

    def test_restart_restores_history_and_session(self):
        chat = self.request("chats", {"device":"phone120"})["chat"]["id"]
        path = "chats/" + chat
        self.request(path+"/messages", {"tool":"surface.open", "input":{"url":"form"}})
        self.request(path+"/messages", {"text":"after navigation"})
        before = self.request(path+"/log")
        self.stop()
        self.start()
        restored = self.request("chats", {"restore":chat})
        self.assertEqual(restored["session"]["screen"]["device"]["hz"],120)
        self.assertEqual(restored["session"]["screen"]["nav"][-1],"form")
        self.assertEqual(self.request(path+"/log"), before)
        self.request("chats", {"restore":chat}, status=409)
        self.request(path+"/messages", {"tool":"surface.close"})
        self.assertEqual(self.request("chats")["chats"], [])

if __name__ == "__main__":
    unittest.main()
