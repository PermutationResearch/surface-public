"""Loopback HTTP and one-way, bounded WebSocket status updates."""
import base64
import hashlib
import ipaddress
import json
import math
import os
import secrets
import select
import socket
import struct
import sys
import threading
from socketserver import TCPServer
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit, unquote

WEB = Path(__file__).parent / 'web'
MIB = 1 << 20
ASSETS = {'/': ('index.html', 'text/html'), '/canvas': ('index.html', 'text/html'),
          '/workspace.js': ('workspace.js', 'text/javascript'),
          '/surface.js': ('surface.js', 'text/javascript'), '/style.css': ('style.css', 'text/css')}


class Failure(Exception):
    def __init__(self, code, reason):
        super().__init__(reason)
        self.code = code


def encode(value):
    return json.dumps(value, allow_nan=False, separators=(',', ':')).encode()


def number(text):
    # Python reads NaN, and 1e999 as infinity, but JSON has no way to write them back.
    value = float(text)
    if not math.isfinite(value):
        raise Failure(400, 'Expected a finite number, not '+text[:40])
    return value


def credential(folder):
    if token := os.getenv('SURFACE_TOKEN'):
        return token
    path = folder / 'access-token'
    if not path.exists():
        with path.open('x') as f:
            f.write(secrets.token_hex(32))
    token = path.read_text().strip()
    if not token:
        raise ValueError('Empty credential file')
    return token


class Server(ThreadingHTTPServer):
    request_queue_size = 64

    def __init__(self, address, app, local):
        ip = ipaddress.ip_address(address[0])
        if not ip.is_loopback:
            raise ValueError('Choose a loopback address')
        if ip.version == 6:
            self.address_family = socket.AF_INET6
        self.capacity = threading.BoundedSemaphore(64)
        self.app = app
        self.local = secrets.token_hex(32) if local else None
        self.token = credential(app.folder)
        super().__init__(address, Handler)
        host = f'[{ip}]' if ip.version == 6 else str(ip)
        self.authority = f'{host}:{self.server_port}'

    def server_bind(self):
        # A numeric loopback listener has no need for a blocking reverse DNS lookup.
        TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]

    def process_request(self, request, addr):
        if not self.capacity.acquire(False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, addr)
        except Exception:
            self.capacity.release()
            raise

    def process_request_thread(self, *args):
        try:
            super().process_request_thread(*args)
        finally:
            self.capacity.release()


class Handler(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    timeout = 5

    def log_message(self, *args):
        pass

    def reply(self, status, payload, content='application/json'):
        data = payload if isinstance(payload, bytes) else encode(payload)
        self.send_response(status)
        self.send_header('Content-Type', content)
        self.send_header('Content-Length', str(len(data)))
        self.send_header('Cache-Control', 'no-store')
        self.send_header('Connection', 'close')
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('Content-Security-Policy',
                         "default-src 'self'; img-src 'self' blob: data:; media-src 'self' blob:; "
                         "style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'")
        self.end_headers()
        self.wfile.write(data)

    def validate(self):
        if len(self.headers.as_bytes()) > 16384:
            raise Failure(431, 'Headers too large')
        if self.headers.get_all('Host', []) not in ([self.server.authority], [f'localhost:{self.server.server_port}']):
            raise Failure(403, 'Invalid Host')
        if self.headers.get_all('Origin', []) not in ([], ['http://' + self.headers['Host']]):
            raise Failure(403, 'Invalid Origin')
        if self.headers.get('Sec-Fetch-Site') not in (None, 'none', 'same-origin'):
            raise Failure(403, 'Cross-site request')
        if 'Transfer-Encoding' in self.headers or len(self.headers.get_all('Content-Length', [])) > 1:
            raise Failure(400, 'Expected one Content-Length')

    def body(self, path):
        if self.command != 'POST':
            return {}
        size = self.headers.get('Content-Length', '')
        if not size.isdecimal():
            raise Failure(411, 'Content-Length required')
        size = int(size)
        if (path=='/v1/builds' or path.startswith('/v1/builds/native')) and self.headers.get_content_type() == 'application/octet-stream':
            from .packages import MAX_BUILD
            if size > MAX_BUILD:
                raise Failure(413, 'Package exceeds 128 MiB')
            raw = self.rfile.read(size)
            if len(raw) != size:
                raise Failure(400, 'Incomplete package')
            return raw
        if size > (5 if path.endswith(('/diff', '/messages')) else 1) * MIB:
            raise Failure(413, 'Body too large')
        kind = self.headers.get_content_type()
        image = path.endswith('/diff') and kind == 'image/png'
        if not image and kind != 'application/json':
            raise Failure(415, 'Use application/json')
        raw = self.rfile.read(size)
        if len(raw) != size:
            raise Failure(400, 'Incomplete body')
        if image:
            return raw
        data = json.loads(raw, parse_float=number, parse_constant=number)
        if not isinstance(data, dict):
            raise Failure(400, 'Expected a JSON object')
        return data

    def handle_route(self):
        self.close_connection = True
        try:
            self.validate()
            path = unquote(urlsplit(self.path).path)
            if self.command == 'GET':
                if path == '/favicon.ico':
                    return self.reply(204, b'')
                if path == '/health':
                    return self.reply(200, {'ok': True})
                if path in ASSETS:
                    name, kind = ASSETS[path]
                    raw = (WEB / name).read_bytes()
                    if name == 'index.html':
                        raw = raw.replace(b'__LOCAL_KEY__', (self.server.local or '').encode())
                    return self.reply(200, raw, kind + '; charset=utf-8')
            auth = self.headers.get('Authorization', '').encode()
            if not any(secrets.compare_digest(auth, b'Bearer ' + k.encode())
                       for k in (self.server.token, self.server.local) if k):
                raise Failure(401, 'Access token required')
            if path == '/v1/stream' and self.command == 'GET':
                return self.stream()
            if not path.startswith('/v1/'):
                raise Failure(404, 'Unknown endpoint')
            parts = path[4:].strip('/').split('/')
            data = self.body(path)
            if self.command == 'GET' and path.startswith('/v1/scrape'):
                data = {key: values[-1] for key, values in parse_qs(urlsplit(self.path).query).items()}
            output = self.server.app.route(self.command, parts, data)
            if isinstance(output, tuple):
                content, data = output
                if content == 'video/h264':
                    return self.video(data)
                return self.reply(200, data, content)
            self.reply(200, output)
        except Failure as e:
            self.reply(e.code, {'error': str(e)})
        except (TimeoutError, ConnectionError):
            pass
        except (ValueError, TypeError, KeyError, IndexError, OverflowError, RecursionError):
            self.reply(400, {'error': 'Invalid request'})
        except OSError:
            self.reply(503, {'error': 'Local resource unavailable'})

    do_GET = do_POST = do_DELETE = handle_route

    def video(self, proc):
        try:
            self.send_response(200)
            self.send_header('Content-Type', 'video/h264')
            self.send_header('Connection', 'close')
            self.end_headers()
            while block := proc.stdout.read1(65536):
                self.wfile.write(block)
        finally:
            proc.terminate()
            proc.wait()
            proc.stdout.close()

    def stream(self):
        key = self.headers.get('Sec-WebSocket-Key', '')
        if (self.headers.get('Upgrade', '').lower() != 'websocket'
                or 'upgrade' not in self.headers.get('Connection', '').lower()
                or self.headers.get('Sec-WebSocket-Version') != '13'
                or len(base64.b64decode(key, validate=True)) != 16):
            raise Failure(400, 'WebSocket upgrade required')
        digest = hashlib.sha1((key + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').encode()).digest()
        self.send_response(101)
        self.send_header('Upgrade', 'websocket')
        self.send_header('Connection', 'Upgrade')
        self.send_header('Sec-WebSocket-Accept', base64.b64encode(digest).decode())
        self.end_headers()
        previous = None
        while True:
            data = encode(self.server.app.snapshot())
            if previous != data:
                n = len(data)
                header = bytes([n]) if n < 126 else (
                    struct.pack('!BH', 126, n) if n <= 65535 else struct.pack('!BQ', 127, n))
                self.wfile.write(b'\x81' + header + data)
                previous = data
            if select.select([self.connection], [], [], .3)[0]:
                return


def serve(app, bind, local):
    host, port = bind.rsplit(':', 1)
    with Server((host.strip('[]'), int(port)), app, local) as httpd:
        print(f'Surface http://{httpd.authority}/canvas', file=sys.stderr, flush=True)
        if not local and not os.getenv('SURFACE_TOKEN'):
            print(f'Token file {app.folder / "access-token"}', file=sys.stderr)
        try:
            httpd.serve_forever()
        finally:
            app.close()
