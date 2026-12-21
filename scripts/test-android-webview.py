"""Static first paint only. These tests never initialize a browser."""
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.android_webview import bridge
from surface_app.android_layout import layout
from surface_app.native import Widget


class StaticWebView(unittest.TestCase):
    def setUp(self):
        self.view = Widget('WebView')
        self.files = {}
        self.reads = []
        self.guest = SimpleNamespace(root=self.view,dialog=None,toast=None,names={},read=self.read)

    def read(self, key):
        self.reads.append(key)
        return self.files[key]

    def invoke(self, name, *args):
        return bridge(self.guest,'Landroid/webkit/WebView;',name,[self.view,*args])

    def lines(self):
        return [node['text'] for node in layout(self.guest)['children']]

    def test_asset_text_no_active_or_hidden_content(self):
        self.files['assets/docs/page 1.html'] = (
            b'<head><title>Title</title></head><h1>Ready</h1>'
            b'<style>.sample {}</style><script>document.write("active")</script>'
            b'<p hidden>secret</p><div style="display: none">hidden</div>'
            b'<p>Read <strong>this</strong> &amp; that.</p>')
        self.invoke('loadUrl','file:///android_asset/docs/page%201.html#heading')
        self.assertEqual(self.lines(),['Ready','Read this & that.'])

    def test_replace_document(self):
        self.invoke('loadData','PGI+T25lPC9iPg==','text/html','base64')
        self.assertEqual(self.lines(),['One'])
        self.invoke('loadDataWithBaseURL',0,'<b>Two</b>','text/plain','utf-8',0)
        self.assertEqual(self.lines(),['<b>Two</b>'])

    def test_reject_remote_or_outside_assets_before_lookup(self):
        for url in ('file://host/android_asset/a',
                    'file:///android_asset/%2e%2e/a','file:///tmp/page.html','javascript:1'):
            with self.subTest(url=url),self.assertRaisesRegex(ValueError,'APK-local'):
                self.invoke('loadUrl',url)

    def test_scripts_cannot_supply_content(self):
        settings = self.invoke('getSettings')
        owner = 'Landroid/webkit/WebSettings;'
        bridge(self.guest,owner,'setJavaScriptEnabled',[settings,1])
        self.assertFalse(bridge(self.guest,owner,'getJavaScriptEnabled',[settings]))
        self.invoke('loadData','<script>document.write(1)</script>','text/html','utf-8')
        self.assertEqual(self.view.text,'')

    def test_remote_pages_show_offline_error_without_fetching(self):
        self.invoke('loadUrl','https://example.org/')
        self.assertTrue(self.view.text.startswith('Webpage not available'))
        self.assertIn('ERR_INTERNET_DISCONNECTED',self.view.text)
        self.assertEqual(self.reads,[])


if __name__=='__main__':
    unittest.main()
