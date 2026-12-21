"""Protocol tests using a local package, an isolated temporary profile and no network."""
from io import BytesIO
from pathlib import Path
import sys
import tempfile
import unittest
from zipfile import ZipFile

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Failure


def package():
    buf = BytesIO()
    with ZipFile(buf, 'w') as archive:
        archive.writestr('AndroidManifest.xml', 'test')
        archive.writestr('classes.dex', 'test')
        archive.writestr('assets/capacitor.config.json','{"appName":"Files","appId":"local.files"}')
        archive.writestr('assets/public/index.html','<button>Start</button><p></p><script src="/app.js"></script>')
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

    def test_invalid_zip_does_not_create_session(self):
        with self.assertRaises(Failure) as error:
            self.app.route('POST',['builds'],b'PK invalid archive')
        self.assertEqual(error.exception.code,400)
        self.assertFalse(self.app.snapshot()['sessions'])


if __name__=='__main__':
    unittest.main()
