"""Private Chromium renderer. Pipe transport, no debugging listener or shared profile."""
import base64
import json
import os
from pathlib import Path
import queue
import shutil
import signal
import tempfile
import threading
from collections import deque

from .httpd import Failure
from .packages import ORIGIN

POLICY = ("default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; "
          "style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; font-src 'self' data:; "
          "connect-src 'self' blob: data:; media-src 'self' blob: data:; worker-src 'none'; "
          "object-src 'none'; frame-src 'none'; base-uri 'self'; form-action 'self'")


def chromium():
    choices = [os.getenv('SURFACE_CHROME'), '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
               'chromium', 'chromium-browser', 'google-chrome']
    for path in choices:
        if path and shutil.which(path):
            return shutil.which(path)
    raise Failure(503, 'Install Chromium or set SURFACE_CHROME to the local Chrome executable')


class Renderer:
    def __init__(self, package):
        if os.name != 'posix':
            raise Failure(503, 'The local WebView runtime requires macOS or Linux')
        import fcntl
        self.package = package
        exe = chromium()
        self.profile = tempfile.TemporaryDirectory(prefix='surface-webview-',ignore_cleanup_errors=True)
        args = [exe, '--headless=new', '--remote-debugging-pipe', '--user-data-dir='+self.profile.name,
                '--disable-background-networking', '--disable-component-update', '--disable-sync',
                '--disable-extensions', '--no-first-run', '--no-default-browser-check',
                '--disable-default-apps', '--disable-dev-shm-usage', '--disable-notifications',
                '--disable-breakpad', '--disable-features=MediaRouter,Translate',
                '--proxy-server=http://127.0.0.1:0', '--proxy-bypass-list=<-loopback>',
                '--host-resolver-rules=MAP * ~NOTFOUND',
                # Calls between browsers go around the proxy otherwise. Older ones know
                # only the second name.
                '--webrtc-ip-handling-policy=disable_non_proxied_udp',
                '--force-webrtc-ip-handling-policy=disable_non_proxied_udp', '--mute-audio', 'about:blank']
        incoming, outgoing = os.pipe()
        replies, events = os.pipe()
        # dup2(fd, fd) leaves Python's close-on-exec flag set on macOS.
        if incoming == 3:
            other = fcntl.fcntl(incoming, fcntl.F_DUPFD_CLOEXEC, 5)
            os.close(incoming)
            incoming = other
        # Chrome reads protocol messages on fd 3 and writes them on fd 4.
        actions = [(os.POSIX_SPAWN_DUP2, incoming, 3), (os.POSIX_SPAWN_DUP2, events, 4),
                   (os.POSIX_SPAWN_OPEN, 2, os.devnull, os.O_WRONLY, 0)]
        try:
            env = {k:os.environ[k] for k in ('PATH','HOME','TMPDIR','LANG','DISPLAY','XDG_RUNTIME_DIR') if k in os.environ}
            self.pid = os.posix_spawn(exe, args, env, file_actions=actions)
        except OSError:
            os.close(outgoing)
            os.close(replies)
            self.profile.cleanup()
            raise
        finally:
            os.close(incoming)
            os.close(events)
        self.write_lock = threading.Lock()
        self.writer = os.fdopen(outgoing,'wb')
        self.serial = 0
        self.responses = queue.Queue()
        self.session = None
        self.log = deque(maxlen=30)
        self.reader = threading.Thread(target=self.receive, args=(replies,), daemon=True)
        self.reader.start()

    def send(self, message):
        data = json.dumps(message, separators=(',',':')).encode()+b'\0'
        with self.write_lock:
            self.writer.write(data)
            self.writer.flush()

    def call(self, method, **params):
        self.serial += 1
        body = dict(id=self.serial, method=method, params=params)
        if self.session:
            body['sessionId'] = self.session
        # The first answer comes when Chrome has started, which is slow on a busy computer.
        limit = 40 if self.serial == 1 else 12
        try:
            self.send(body)
            while True:
                reply = self.responses.get(timeout=limit)
                if reply is None:
                    raise Failure(503, 'WebView renderer exited')
                if reply['id'] == self.serial:
                    break
        except (queue.Empty, OSError, ValueError) as exc:
            raise Failure(503, 'WebView renderer unavailable') from exc
        if 'error' in reply:
            raise Failure(400, method+' failed: '+reply['error']['message'])
        return reply['result']

    def receive(self, fd):
        buffer = bytearray()
        try:
            with os.fdopen(fd,'rb',buffering=0) as stream:
                while chunk := stream.read(65536):
                    buffer.extend(chunk)
                    while 0 in buffer:
                        end = buffer.index(0)
                        msg = json.loads(buffer[:end])
                        del buffer[:end+1]
                        if msg.get('id',0)>0:
                            self.responses.put(msg)
                        elif msg.get('method') == 'Fetch.requestPaused':
                            self.respond(msg)
                        elif msg.get('method') == 'Page.javascriptDialogOpening':
                            self.dismiss(msg)
                        elif msg.get('method') == 'Runtime.exceptionThrown':
                            detail = msg['params']['exceptionDetails']
                            self.log.append(detail.get('exception',{}).get('description',detail['text'])[:180])
        except (OSError, ValueError):
            pass
        finally:
            self.responses.put(None)

    def dismiss(self, msg):
        """The page stands still until its dialog is closed, and nobody sees one here.
        Nothing is agreed to but leaving the page, which is what was asked for."""
        kind, text = (msg['params'].get(key, '') for key in ('type', 'message'))
        self.log.append(f'Closed the {kind} dialog: {text}'[:180])
        self.send(dict(id=0, sessionId=msg['sessionId'], method='Page.handleJavaScriptDialog',
                       params=dict(accept=kind in ('alert', 'beforeunload'))))

    def respond(self, msg):
        params = msg['params']
        req = params['request']
        reply = dict(id=0, sessionId=msg['sessionId'])
        options = dict(requestId=params['requestId'])
        try:
            asset = self.package.asset(req['url'],params['resourceType']=='Document') if req['method']=='GET' else None
        except Exception:
            asset = None
            self.log.append('Unreadable package asset')
        if asset:
            mime, data = asset
            headers = {'Content-Type':mime,'Content-Security-Policy':POLICY,
                       'Permissions-Policy':'camera=(), microphone=(), geolocation=(), usb=()'}
            options.update(responseCode=200, body=base64.b64encode(data).decode(),
                           responseHeaders=[dict(name=k,value=v) for k,v in headers.items()])
            self.send(dict(reply,method='Fetch.fulfillRequest',params=options))
        else:
            code = 'FileNotFound' if req['url'].startswith(ORIGIN+'/') else 'BlockedByClient'
            self.send(dict(reply,method='Fetch.failRequest',params=dict(options,errorReason=code)))

    def open(self, width, height):
        target = next((t for t in self.call('Target.getTargets')['targetInfos'] if t['type']=='page'), None)
        if not target:
            target = self.call('Target.createTarget', url='about:blank')
        self.call('Browser.setDownloadBehavior', behavior='deny')
        self.session = self.call('Target.attachToTarget', targetId=target['targetId'], flatten=True)['sessionId']
        self.call('Page.enable')
        self.call('Runtime.enable')
        self.call('Emulation.setDeviceMetricsOverride',width=width,height=height,mobile=True,deviceScaleFactor=1)
        self.call('Emulation.setTouchEmulationEnabled',enabled=True)
        self.call('Fetch.enable',patterns=[dict(urlPattern='*')])
        source = Path(__file__).with_name('bridge.js').read_text()
        self.call('Page.addScriptToEvaluateOnNewDocument',
                  source='('+source+')('+json.dumps(self.package.info)+')')
        self.call('Page.navigate',url=ORIGIN+'/index.html')

    def evaluate(self, expression):
        data = self.call('Runtime.evaluate', expression=expression, returnByValue=True, timeout=2500)
        if 'exceptionDetails' in data:
            raise Failure(400,'App document unavailable')
        return data['result'].get('value')

    def screenshot(self):
        return base64.b64decode(self.call('Page.captureScreenshot', format='png',optimizeForSpeed=True)['data'])

    def close(self):
        if self.writer.closed:
            return
        try:
            self.writer.close()
        except BrokenPipeError:
            pass
        try:
            os.kill(self.pid,signal.SIGTERM)
        except ProcessLookupError:
            pass
        os.waitpid(self.pid,0)
        self.reader.join(timeout=2)
        self.profile.cleanup()
