"""Protocol tests using a local package, an isolated temporary profile and no network."""
from io import BytesIO
from pathlib import Path
import socket
import sys
import tempfile
import unittest
from zipfile import ZipFile

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Failure


def package(page=None):
    buf = BytesIO()
    with ZipFile(buf, 'w') as archive:
        archive.writestr('AndroidManifest.xml', 'test')
        archive.writestr('classes.dex', 'test')
        archive.writestr('assets/capacitor.config.json','{"appName":"Files","appId":"local.files"}')
        archive.writestr('assets/public/index.html',page or '<button>Start</button><p></p><script src="/app.js"></script>')
        archive.writestr('assets/public/app.js', """
        const report = value => document.querySelector('p').textContent = value;
        const call = (method,extra={}) => Capacitor.nativePromise('Preferences', method, {key:'count',...extra});
        call('get').then(({value})=>report(value || 'empty'));
        document.querySelector('button').onclick = async () => {
          await call('set',{value:'saved'});
          try { await fetch('https://outside.invalid/test'); report('unexpected network'); }
          catch {report('blocked');}
        };
        """)
    return buf.getvalue()


class WebView(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.app = Application(tmp.name, 'off', None)
        self.addCleanup(self.app.close)

    def test_preferences_are_session_scoped(self):
        def launch():
            app = self.app.route('POST', ['builds'], package())
            return ['sessions', app['id']]
        first = launch()
        result = self.app.route('POST',first+['actions'],{'actions':[
            {'type':'tap','query':{'label':'Start'}},
            {'type':'wait','contains':'blocked'},
            {'type':'reload'},
            {'type':'wait','contains':'saved'}]})
        self.assertTrue(result['ok'],result)
        self.app.route('DELETE',first,{})
        second = launch()
        result = self.app.route('POST',second+['actions'],{'type':'assert','contains':'empty'})
        self.assertTrue(result['ok'],result)

    def launch(self, script):
        page = '<!doctype html><title>Test</title><button id=b>Go</button><p id=out>waiting</p><script>'
        page += "const out=t=>document.getElementById('out').textContent=t;"+script+'</script>'
        app = self.app.route('POST', ['builds'], package(page))
        return ['sessions', app['id']]

    def test_a_dialog_does_not_freeze_the_app(self):
        path = self.launch("""document.getElementById('b').onclick=()=>{
            alert('Saved');out('answers '+confirm('Delete it all?')+' '+prompt('Name?'))}""")
        result = self.app.route('POST',path+['actions'],{'actions':[
            {'type':'tap','query':{'label':'Go'}},
            {'type':'wait','contains':'answers false null'}]})
        self.assertTrue(result['ok'],result)

    def test_a_call_between_browsers_reaches_nobody(self):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as server:
            server.bind(('127.0.0.1', 0))
            path = self.launch("""const pc=new RTCPeerConnection({iceServers:[{urls:'stun:127.0.0.1:%d'}]});
                pc.createDataChannel('x');pc.createOffer().then(o=>pc.setLocalDescription(o));
                setTimeout(()=>out('tried'),2000);""" % server.getsockname()[1])
            result = self.app.route('POST',path+['actions'],{'type':'wait','contains':'tried'})
            self.assertTrue(result['ok'],result)
            server.setblocking(False)
            with self.assertRaises(BlockingIOError):
                server.recvfrom(2048)

    def test_invalid_zip_does_not_create_session(self):
        with self.assertRaises(Failure) as error:
            self.app.route('POST',['builds'],b'PK invalid archive')
        self.assertEqual(error.exception.code,400)
        self.assertFalse(self.app.snapshot()['sessions'])


if __name__=='__main__':
    unittest.main()
