"""Checks scripts/cloud-phones/phones.sh with a stand-in docker. No server is touched."""
import json,os,subprocess,sys,tempfile,unittest
from pathlib import Path

MEASURE=Path(__file__).resolve().parent/'cloud-phones'/'measure.sh'
SCRIPT=Path(__file__).resolve().parent/'cloud-phones'/'phones.sh'
# Keeps containers and volumes in a file. As with Docker's own, a name filter
# matches any part of a name, a named volume outlives its container, and a
# volume that a container uses cannot be removed.
DOCKER='''#!%s
import json,re,sys
path=%r
s=json.load(open(path))
box,vol=s['containers'],s['volumes']
a=sys.argv[1:]
def end(text='',code=0):
    json.dump(s,open(path,'w'))
    if text:print(text,file=sys.stderr if code else sys.stdout)
    sys.exit(code)
def values(*names):return [a[i+1] for i,x in enumerate(a[:-1]) if x in names]
def labels():return dict(x.partition('=')[::2] for x in values('--label'))
def listed(things):
    names=[]
    for name,thing in things.items():
        fits=True
        for f in values('--filter','-f'):
            kind,_,want=f.partition('=')
            if kind=='name':fits&=bool(re.search(want,name))
            elif kind=='label':
                key,_,value=want.partition('=')
                fits&=key in thing['labels'] and value in ('',thing['labels'][key])
            else:end('invalid filter '+kind,1)
        if fits:names.append(name)
    return '\\n'.join(names)
if s.get('down'):end('Cannot connect to the Docker daemon',1)
if a[0]=='run':
    name,=values('--name')
    if name in box:end('Conflict. The container name is already in use',125)
    used=values('-v')[0].split(':')[0]
    vol.setdefault(used,dict(labels={}))
    box[name]=dict(labels=labels(),volume=used)
    end('id')
if a[0]=='ps':end(listed(box))
if a[0]=='exec':
    name=a[2] if a[1]=='-d' else a[1]
    if name not in box:end('No such container: '+name,1)
    if 'rm' in a:
        box[name].pop('took',None)
        end()
    if a[1]=='-d':
        # A phone that is never up leaves its shell waiting.
        if name not in s.get('hangs',[]):box[name]['took']=41+len(name)
        end()
    if 'took' not in box[name]:end('No such file',1)
    end(str(box[name]['took']))
if a[0]=='stats':end('1.5GiB,12%%')
if a[0]=='stop' or a[0]=='rm':
    if a[-1] not in box:end('No such container: '+a[-1],1)
    if a[-1] in s.get('stuck',[]):end('cannot stop '+a[-1],1)
    del box[a[-1]]
    end(a[-1])
if a[:2]==['volume','create']:
    vol.setdefault(a[-1],dict(labels=labels()))
    end(a[-1])
if a[:2]==['volume','ls']:end(listed(vol))
if a[:2]==['volume','inspect']:
    if a[-1] not in vol:end('no such volume',1)
    end(vol[a[-1]]['labels'].get('surface',''))
if a[:2]==['volume','rm']:
    if s.get('dies'):
        s['down']=True
        end('Cannot connect to the Docker daemon',1)
    if a[-1] not in vol:end('no such volume',1)
    if any(c['volume']==a[-1] for c in box.values()):end('volume is in use',1)
    if s.get('busy',0):
        s['busy']-=1
        end('volume is in use',1)
    del vol[a[-1]]
    end(a[-1])
end('unknown command '+' '.join(a),1)
'''

class Phones(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir=Path(tmp.name)
        self.state=self.dir/'state.json'
        self.save(containers={},volumes={})
        for name,text in dict(docker=DOCKER%(sys.executable,str(self.state)),sleep='#!/bin/sh\n',
                              nproc='#!/bin/sh\necho 8\n',free='#!/bin/sh\necho Mem: 9 5\n').items():
            (self.dir/name).write_text(text)
            (self.dir/name).chmod(0o755)
    def save(self,**fields):
        old=json.loads(self.state.read_text()) if self.state.exists() else {}
        self.state.write_text(json.dumps({**old,**fields}))
    def names(self,kind):
        return sorted(json.loads(self.state.read_text())[kind])
    def run_script(self,*args):
        env={**os.environ,'PHONE_START_LIMIT':'3','PATH':str(self.dir)+os.pathsep+os.environ['PATH']}
        return subprocess.run(['sh',str(SCRIPT),*args],env=env,capture_output=True,text=True,timeout=60)
    def other(self,name):
        s=json.loads(self.state.read_text())
        s['containers'][name]=s['volumes'][name]=dict(labels={},volume=name)
        self.save(**s)
    def test_stop_removes_the_phones_and_their_data(self):
        self.assertEqual(self.run_script('start','2').returncode,0)
        self.assertEqual(self.names('volumes'),['phone-0','phone-1'])
        out=self.run_script('stop')
        self.assertEqual((out.returncode,self.names('containers'),self.names('volumes')),(0,[],[]),out)
        self.assertIn('phone-1',out.stdout)
    def test_the_time_to_start_is_kept_from_the_start(self):
        out=self.run_script('start','2')
        self.assertEqual(out.returncode,0,out)
        self.assertIn('phone-1 started in 48 s',out.stdout)
        env={**os.environ,'PATH':str(self.dir)+os.pathsep+os.environ['PATH']}
        out=subprocess.run(['sh',str(MEASURE)],env=env,capture_output=True,text=True,timeout=60)
        self.assertIn('phone-0,48,1.5GiB,12%',out.stdout.splitlines(),out)
    def test_a_phone_that_never_starts_is_an_error(self):
        self.save(hangs=['phone-1'])
        out=self.run_script('start','2')
        self.assertNotEqual(out.returncode,0)
        self.assertIn('phone-1',out.stderr)
    def test_what_others_run_is_left_alone(self):
        for name in ['headphone-api','phone-shop','phone-7']:self.other(name)
        self.run_script('start','1')
        self.assertEqual(self.run_script('list').stdout.split(),['phone-0'])
        self.assertEqual(self.run_script('stop').returncode,0)
        left=['headphone-api','phone-7','phone-shop']
        self.assertEqual((self.names('containers'),self.names('volumes')),(left,left))
    def test_data_is_wiped_when_the_phones_are_gone(self):
        self.run_script('start','2')
        self.save(containers={})  # A restart of the server ends them, and --rm removes them.
        out=self.run_script('stop')
        self.assertEqual((out.returncode,self.names('volumes')),(0,[]),out)
        self.assertIn('phone-1',out.stdout)
    def test_data_that_is_left_is_an_error(self):
        self.run_script('start','2')
        self.save(stuck=['phone-0'])
        out=self.run_script('stop')
        self.assertNotEqual(out.returncode,0)
        self.assertIn('phone-0',out.stderr)
        self.assertNotIn('phone-0',out.stdout)
        self.assertEqual(self.names('volumes'),['phone-0'],'the other is still wiped')
    def test_a_volume_that_is_let_go_late_is_wiped(self):
        self.run_script('start','1')
        self.save(busy=2)
        self.assertEqual((self.run_script('stop').returncode,self.names('volumes')),(0,[]))
    def test_docker_that_does_not_answer_is_an_error(self):
        self.run_script('start','1')
        self.save(down=True)
        self.assertNotEqual(self.run_script('stop').returncode,0)
    def test_data_is_not_called_wiped_when_docker_ends(self):
        self.run_script('start','1')
        self.save(dies=True)
        out=self.run_script('stop')
        self.assertNotEqual(out.returncode,0)
        self.assertNotIn('wiped',out.stdout)
    def test_a_phone_is_not_started_on_the_data_of_others(self):
        self.save(volumes={'phone-0':dict(labels={})})
        out=self.run_script('start','1')
        self.assertNotEqual(out.returncode,0)
        self.assertIn('phone-0',out.stderr)
        self.assertEqual(self.names('containers'),[])

if __name__=='__main__':unittest.main()
