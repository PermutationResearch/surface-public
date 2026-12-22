"""What a client sends must not leave the server with something it cannot send back."""
import http.client
import json
from pathlib import Path
import sys
import tempfile
import threading
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Server

SPEC = '{"spec":{"name":"t","entry":"a","screens":{"a":{"chrome":{"title":%s},"body":{"type":"View"}}}}}'


class Input(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        app = Application(tmp.name,'off',None)
        self.addCleanup(app.close)
        self.server = Server(('127.0.0.1',0),app,False)
        thread = threading.Thread(target=self.server.serve_forever,args=(.05,))
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    def call(self, method, path, body=None):
        conn = http.client.HTTPConnection('127.0.0.1',self.server.server_port,timeout=10)
        self.addCleanup(conn.close)
        conn.request(method,'/v1/'+path,body,{'Authorization':'Bearer '+self.server.token,
                                             'Content-Type':'application/json'})
        reply = conn.getresponse()
        return reply.status,json.loads(reply.read())

    def test_a_bad_number_does_not_block_the_session_list(self):
        self.assertEqual(self.call('POST','sessions',SPEC % '"good"')[0],200)
        for number in ('NaN','Infinity','-Infinity','1e999','-1e999'):
            with self.subTest(number):
                status,reply = self.call('POST','sessions',SPEC % number)
                self.assertEqual(status,400)
                listed,sessions = self.call('GET','sessions')
                self.assertEqual((listed,len(sessions.get('sessions',[]))),(200,1),sessions)
                self.assertIn('number',reply['error'])

    def test_a_bad_number_does_not_stop_a_chat_from_saving(self):
        key = self.call('POST','chats','{"app":"condo"}')[1]['chat']['id']
        memory = '{"type":"memory","key":"a","value":%s}'
        for number in ('NaN','1e999'):
            with self.subTest(number):
                self.assertEqual(self.call('POST',f'chats/{key}/actions',memory % number)[0],400)
                status,reply = self.call('POST',f'chats/{key}/actions',memory % '1.5')
                self.assertEqual((status,reply.get('ok')),(200,True),reply)

    def test_ordinary_numbers_are_kept(self):
        for number in ('0','-3','1.5','1e300','2.5e-3'):
            status,reply = self.call('POST','sessions',SPEC % number)
            self.assertEqual((status,reply['screen']['title']),(200,json.loads(number)))


if __name__=='__main__':
    unittest.main()
