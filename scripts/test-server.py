"""Run against a throwaway server, never the installed service."""
import http.client
import io
import json
import os
from pathlib import Path
import plistlib
import sqlite3
import struct
import subprocess
import sys
import tempfile
import time
import unittest
import zipfile

BINARY = Path(sys.argv.pop(1)).resolve()
TOKEN = "isolated-test-control-credential"
# The Python app keeps some things in other places, and opens native apps itself.
PYTHON = (BINARY.parent / "surface_app").is_dir()
AUTH = {"Authorization": "Bearer " + TOKEN}
JSON = dict(AUTH, **{"Content-Type": "application/json"})


def apk(package, extra=b"", split=False):
    """As small as an APK can be: the compiled <manifest package="..."> and little else."""
    texts = ["package", "split", "manifest", package]
    data = b"".join(struct.pack("<H", len(text)) + text.encode("utf-16-le") + b"\0\0" for text in texts)
    data += bytes(-len(data) % 4)
    offsets, at = [], 0
    for text in texts:
        offsets.append(at)
        at += 4 + 2*len(text)
    head = 28 + 4*len(texts)
    pool = struct.pack("<HHIIIIII4I", 1, 28, head+len(data), len(texts), 0, 0, head, 0, *offsets) + data
    values = [(0, 3)] + [(1, 3)]*split
    fields = b"".join(struct.pack("<iiiHBBi", -1, name, text, 8, 0, 3, text) for name, text in values)
    element = struct.pack("<HHIIiiiHHHHHH", 0x102, 16, 36+len(fields), 1, -1, -1, 2, 20, 20, len(values), 0, 0, 0) + fields
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as package:
        package.writestr("AndroidManifest.xml", struct.pack("<HHI", 3, 8, 8+len(pool)+len(element)) + pool + element)
        package.writestr("extra", extra, zipfile.ZIP_STORED)
    return out.getvalue()


def ipa(app, **about):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as package:
        # One of its extensions, which is not the app.
        package.writestr("Payload/A.app/PlugIns/B.appex/Info.plist", plistlib.dumps(dict(CFBundleIdentifier="no")))
        package.writestr("Payload/A.app/Info.plist", plistlib.dumps(dict(about, CFBundleIdentifier=app), fmt=plistlib.FMT_BINARY))
    return out.getvalue()


class Server(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.start()

    def start(self):
        env = dict(os.environ, SURFACE_TOKEN=TOKEN, SURFACE_OPTCHAT_URL="",
                   SURFACE_ADB="no-such-adb",
                   SURFACE_HEALTH_DB=str(Path(self.temp.name, "accounts.db")),
                   SURFACE_OPTCHAT_DIR=self.temp.name)
        self.server = subprocess.Popen([BINARY, "serve", "--bind", "127.0.0.1:0"],
                                       env=env, cwd=self.temp.name, stderr=subprocess.PIPE, text=True)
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

    @unittest.skipIf(PYTHON, "the Python app also opens native builds, see test-webview.py")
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

    def test_earlier_screens(self):
        session = "sessions/" + self.request("sessions", {})["id"]
        self.request(session+"/actions", {"actions": [
            {"type": "tap", "query": {"testID": "ticket-t1"}}, {"type": "back"}]})
        ids = self.request("sessions")["sessions"][0]["frame_ids"]
        self.assertEqual(len(ids), 3)
        frame = self.request(session+"/frames/"+str(ids[1]))
        self.assertEqual(frame["action"], "tap")
        self.assertIn("Water by the mailboxes", [node["label"] for node in frame["nodes"]])
        for missing in ("999", "x"):
            self.request(session+"/frames/"+missing, status=404)

    @unittest.skipIf(PYTHON, "the Python app sends no pictures of simulated screens")
    def test_pictures_of_earlier_screens(self):
        session = "sessions/" + self.request("sessions", {})["id"]
        before = self.request(session+"/screenshot.png")
        self.request(session+"/actions", {"type": "tap", "query": {"testID": "ticket-t1"}})
        self.assertEqual(self.request(session+"/frames/0.png"), before)
        self.assertNotEqual(self.request(session+"/screenshot.png"), before)
        self.request(session+"/frames/999.png", status=404)

    def test_account_health(self):
        path = Path(self.temp.name, "accounts.db")
        self.request("health", headers={}, status=401)
        self.assertEqual(self.request("health"), {"state": "unavailable"})
        self.assertFalse(path.exists())
        # The monitor keeps its database open while it is read.
        monitor = sqlite3.connect(path)
        self.addCleanup(monitor.close)
        monitor.execute("PRAGMA journal_mode=WAL")
        monitor.execute("CREATE TABLE accounts (account_id,health_score,last_checked,is_flagged)")
        now = time.time()
        monitor.commit()
        self.assertEqual(self.request("health"), dict(state="ready", total=0, flagged=0, recent=0, score=None))
        monitor.executemany("INSERT INTO accounts VALUES (?,?,?,?)", [
            ("a", 0, now, 1), ("b", 40, now, 0), ("c", 41, now, None), ("d", 100, now-90000, 0), ("e", 700, now, 0)])
        monitor.commit()
        self.assertEqual(self.request("health"), dict(state="ready", total=5, flagged=1, recent=3, score=27))

    @unittest.skipIf(PYTHON, "the Python app installs nothing on phones")
    def test_android_apps(self):
        kind = dict(AUTH, **{"Content-Type": "application/octet-stream"})
        self.assertEqual(self.request("android-apps"), {"apps": []})
        build = apk("org.example.app") + bytes(3 << 20)
        self.request("android-apps", build, {"Content-Type": kind["Content-Type"]}, status=401)
        self.request("android-apps", build[:99], status=415)
        self.assertEqual(self.request("android-apps", apk("org.example.app", b"old"), kind)["id"], "org.example.app")
        self.request("android-apps", apk("org.example.app", b"a newer build"), kind)
        kept = self.request("android-apps")["apps"]
        self.assertEqual([app["id"] for app in kept], ["org.example.app"])
        file = Path(self.temp.name, "apps/org.example.app.apk")
        self.assertIn(b"a newer build", file.read_bytes())
        for bad, why in [(b"", "not an APK"), (b"PK nothing", "not an APK"), (apk("../../escape"), "damaged"),
                         (apk("org.example.app", split=True), "one part")]:
            self.assertIn(why, self.request("android-apps", bad, kind, status=422)["detail"])
        self.assertEqual(os.listdir(file.parent), [file.name])

        install = "android-apps/org.example.app/install"
        self.request(install, {}, status=400)
        self.request(install, {"devices": []}, status=400)
        out = self.request(install, {"devices": ["gone"], "by": "You"})
        self.assertEqual((out["ok"], out["installed"], out["phones"][0]["id"]), (False, 0, "gone"))
        self.request("android-apps/org.other/install", {"devices": ["gone"]}, status=404)
        self.request("android-apps/..%2Faccess/install", {"devices": ["gone"]}, status=404)
        self.request("android-apps/org.example.app", method="DELETE")
        self.assertEqual(os.listdir(file.parent), [])

    @unittest.skipIf(PYTHON, "the Python app installs nothing on phones")
    def test_apps_for_iphones(self):
        kind = dict(AUTH, **{"Content-Type": "application/octet-stream"})
        folder = Path(self.temp.name, "apps")
        saved = self.request("android-apps", ipa("org.example.my-app"), kind)
        self.assertEqual((saved["id"], saved["platform"]), ("org.example.my-app", "ios"))
        # One id can be an app for both kinds of phone.
        self.request("android-apps", ipa("org.example.app"), kind)
        self.request("android-apps", apk("org.example.app"), kind)
        kept = self.request("android-apps")["apps"]
        self.assertEqual([(app["id"], app["platform"]) for app in kept],
                         [("org.example.app", "android"), ("org.example.app", "ios"), ("org.example.my-app", "ios")])
        for bad in ("../../escape", "", "plain"):
            self.assertIn("damaged", self.request("android-apps", ipa(bad), kind, status=422)["detail"])
        self.request("android-apps/org.example.app", method="DELETE")
        self.request("android-apps/org.example.app", method="DELETE", status=404)
        self.assertEqual(os.listdir(folder), ["org.example.my-app.ipa"])

    @unittest.skipIf(PYTHON, "the Python app installs nothing on phones")
    def test_an_upload_that_stops_leaves_nothing(self):
        import socket
        with socket.create_connection(("127.0.0.1", self.port), timeout=9) as line:
            head = "POST /v1/android-apps HTTP/1.1\r\nHost: 127.0.0.1:%d\r\nAuthorization: %s\r\n" % (self.port, AUTH["Authorization"])
            line.sendall((head + "Content-Type: application/octet-stream\r\nContent-Length: 99999\r\n\r\nPK").encode())
            line.shutdown(socket.SHUT_WR)
            # An answer can come in pieces, so read to the end of its first line.
            with line.makefile("rb") as answer:
                self.assertIn(b" 400 ", answer.readline())
        self.assertEqual(os.listdir(Path(self.temp.name, "apps")), [])

    @unittest.skipIf(PYTHON, "the Python app installs nothing on phones")
    def test_published_apps_are_the_published_files(self):
        folder = Path(self.temp.name, "var/native-releases")
        folder.mkdir(parents=True)
        (folder/"Click-Counter-1.0.0.apk").write_text("changed")
        self.assertEqual(self.request("android-apps")["apps"], [dict(id="counter", name="Click Counter", platform="android", own=False, bytes=7)])
        self.assertIn("differs", self.request("android-apps/counter/install", {"devices": ["gone"]}, status=422)["detail"])
        self.request("android-apps/counter", method="DELETE", status=404)
        self.assertTrue((folder/"Click-Counter-1.0.0.apk").exists())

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
