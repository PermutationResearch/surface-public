"""Verify live rendering in the dashboard's authenticated request path."""
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import threading
import unittest
from urllib.request import urlopen,Request
from urllib.error import HTTPError

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Server

@unittest.skipUnless(sys.platform=='darwin' and os.getenv('SURFACE_METAL')=='1','needs Metal')
class LiveFrames(unittest.TestCase):
    def test_gpu_check(self):
        with tempfile.TemporaryDirectory() as folder:
            app=Application(folder,'off',None)
            self.addCleanup(app.close)
            with Server(('127.0.0.1',0),app,False) as server:
                worker=threading.Thread(target=server.serve_forever)
                worker.start()
                def api(route,method='GET'):
                    req=Request('http://'+server.authority+'/v1/'+route,method=method,
                                data=b'{}' if method=='POST' else None,
                                headers={'Authorization':'Bearer '+server.token,'Content-Type':'application/json'})
                    with urlopen(req,timeout=75) as result:
                        if result.headers.get_content_type()=='image/png':
                            return result.read()
                        return json.load(result)
                try:
                    with self.assertRaises(HTTPError) as denied:
                        api('releases/counter/live','POST')
                    self.assertEqual(denied.exception.code,400)
                    denied.exception.close()
                    session=api('releases/gpu/live','POST')
                    self.assertTrue(session['native']['gpu']['active'])
                    path='sessions/'+session['id']
                    frames=set()
                    for _ in range(1200):
                        result=api(path+'/gpu-frame','POST')
                        if isinstance(result,bytes):
                            self.assertTrue(result.startswith(b'\x89PNG'))
                            if not frames:
                                self.assertEqual(api(path+'/screenshot.png'),result)
                            frames.add(hashlib.sha256(result).digest())
                        elif not result['active']:
                            break
                    self.assertGreater(len(frames),10)
                    final=api(path)
                    self.assertFalse(final['native']['gpu']['active'])
                    self.assertGreater(final['revision'],session['revision'])
                    self.assertIn('83 of 83 · 83 pass · 0 fail',str(api(path+'/tree')))
                    print(len(frames),'distinct HTTP frames',final['native']['gpu'])
                    api(path,'DELETE')
                    self.assertFalse(api('sessions')['sessions'])
                finally:
                    server.shutdown()
                    worker.join()

if __name__=='__main__':
    unittest.main()
