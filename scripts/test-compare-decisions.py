"""Checks scripts/compare-decisions.py against a stand-in model server. Nothing is asked of a real model."""
import contextlib,importlib.util,io,json,os,sys,tempfile,threading,unittest
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace as At

spec=importlib.util.spec_from_file_location('compare',Path(__file__).with_name('compare-decisions.py'))
compare=importlib.util.module_from_spec(spec); spec.loader.exec_module(compare)

CASES=[dict(id='check-000',kind='check',family='sent',picture='a.png',claim='it was sent',truth=True),
    dict(id='check-001',kind='check',family='sent',picture='a.png',claim='it was read',truth=False),
    dict(id='where-00',kind='where',family='find',picture='a.png',claim='the bell',truth=[.5,.5,.6,.6])]

class Server(BaseHTTPRequestHandler):
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.server.seen.append((self.path,self.headers.get('Authorization'),body))
        code,answer=self.server.reply(body['questions']['q'],len(self.server.seen))
        out=json.dumps(dict(answers=dict(q=answer),usage=dict(cost=.001))).encode()
        self.send_response(code); self.send_header('Content-Length',str(len(out))); self.end_headers(); self.wfile.write(out)
    def log_message(self,*_):pass

class Compare(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory(); self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name); (self.root/'a.png').write_bytes(b'png'); compare.write(self.root/'cases.json',CASES)
        self.server=ThreadingHTTPServer(('127.0.0.1',0),Server); self.server.seen=[]
        threading.Thread(target=self.server.serve_forever,daemon=True).start()
        self.addCleanup(self.server.server_close); self.addCleanup(self.server.shutdown)

    def ask(self,reply,model='m-1'):
        self.server.reply=reply
        at=At(dir=self.root,url=f'http://127.0.0.1:{self.server.server_port}',model=model,kinds='check,where',workers=1,timeout=5)
        out=io.StringIO()
        with contextlib.redirect_stdout(out):
            try:compare.ask(at)
            except SystemExit as end:return end.code
        return json.loads((self.root/f'answers-{model}.json').read_text())['answers']

    def test_asks_scores_and_does_not_ask_twice(self):
        reply=lambda q,_:(200,dict(noul=.97) if q['type']=='noul' else dict(box=dict(left=.4,top=.4,right=.7,bottom=.7)))
        answers=self.ask(reply)
        got=compare.score(CASES,answers)
        self.assertEqual((got['checks'],got['right'],got['false_yes'],got['false_no']),(2,1,1,0))
        self.assertEqual((got['sure'],got['sure_wrong'],got['sure_false_yes']),(2,1,1))
        self.assertEqual((got['finds'],got['found']),(1,1))
        self.assertAlmostEqual(got['cost'],1)
        self.ask(reply)
        self.assertEqual(len(self.server.seen),3)

    def test_a_tap_beside_the_thing_is_not_found(self):
        got=compare.score(CASES,{'where-00':dict(box=[.1,.5,.2,.6],ms=1)})
        self.assertEqual((got['finds'],got['found']),(1,0))

    def test_a_refusal_is_wrong_and_unsure(self):
        got=compare.score(CASES,self.ask(lambda q,_:(200,dict(type='refusal'))))
        self.assertEqual((got['right'],got['refused'],got['sure'],got['found']),(0,2,0,0))

    def test_a_failed_call_is_no_answer(self):
        self.assertEqual(self.ask(lambda q,_:(400,{})),1)
        self.assertFalse(list(self.root.glob('answers-*.json')))

    def test_the_key_goes_only_to_openrouter(self):
        os.environ['OPENROUTER_API_KEY']='secret'; self.addCleanup(os.environ.pop,'OPENROUTER_API_KEY')
        self.ask(lambda q,_:(200,dict(noul=.5)))
        self.assertEqual({seen[1] for seen in self.server.seen},{None})

    def test_an_alias_is_refused(self):
        self.assertIn('exact model',self.ask(lambda q,_:(200,{}),'~vendor/latest'))

    def test_statements_come_in_pairs_with_other_screens(self):
        made=list(compare.cases())
        self.assertGreaterEqual(len(made),100)
        for yes,no in zip(made[::2],made[1::2]):
            self.assertEqual((yes[2],no[2]),(True,False)); self.assertEqual(yes[3],no[3]); self.assertNotEqual(yes[4],no[4])

if __name__=='__main__':unittest.main()
