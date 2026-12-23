"""Public device API checks. These tests never connect to a real device."""
import sys,tempfile,time,unittest
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Failure
from surface_app.transports import IPhone

class Claims(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.app=Application(tmp.name,'adb',None)
        self.addCleanup(self.app.close)
        self.model,self.lost=b'QA',None
        def command(exe,*args,**kwargs):
            if args[0]=='devices':
                if self.lost=='adb':raise Failure(502,'Android device did not respond')
                if self.lost=='phone':return b'emulator-5582 device model:QA\n'
                if self.model!=b'QA':return b'emulator-5580 device model:'+self.model+b'\n'
                return b'emulator-5580 device model:QA\nemulator-5582 device model:QA\n'
            if 'size' in args[-1]:return b'720x1280'
            if 'density' in args[-1]:return b'320'
            return b''
        for module in ['devices','transports']:
            mock=patch('surface_app.'+module+'.adb',command)
            mock.start()
            self.addCleanup(mock.stop)
    def claim(self,serial,agent):
        return self.app.route('POST',['devices','claim'],dict(id=serial,agent=agent))
    def test_target(self):
        self.assertEqual(self.claim('emulator-5582','a')['id'],'emulator-5582')
    def test_busy(self):
        self.claim('emulator-5580','a')
        with self.assertRaises(Failure):
            self.claim('emulator-5580','b')
    def test_missing(self):
        with self.assertRaises(Failure):
            self.claim('bad','a')
    def test_renew(self):
        self.claim('emulator-5580','a')
        self.assertEqual(self.claim('emulator-5580','a')['id'],'emulator-5580')
    def poll(self,lost=None):
        self.lost=lost
        return [d['id'] for d in self.app.route('GET',['devices'],{})['devices']]
    def test_a_claim_outlasts_a_lost_connection(self):
        for lost in ['adb','phone']:
            self.claim('emulator-5580','a')
            self.assertNotIn('emulator-5580',self.poll(lost))
            self.poll(lost)
            with self.assertRaises(Failure):self.claim('emulator-5580','b')
            self.poll()
            with self.assertRaises(Failure) as refused:self.claim('emulator-5580','b')
            self.assertEqual(refused.exception.code,409)
            out=self.app.route('POST',['devices','emulator-5580','actions'],dict(type='home',agent='a'))
            self.assertTrue(out['ok'],out)
    def test_any_free_phone_is_never_the_one_that_came_back(self):
        self.claim('emulator-5580','a')
        self.poll('adb')
        self.lost=None
        got=self.app.route('POST',['devices','claim'],dict(agent='b'))
        self.assertEqual(got['id'],'emulator-5582')
    def test_a_claim_still_ends_while_the_phone_is_away(self):
        self.claim('emulator-5580','a')
        self.poll('adb')
        with patch('surface_app.devices.time.monotonic',lambda now=time.monotonic()+61:now):
            self.poll()
            self.assertEqual(self.claim('emulator-5580','b')['agent'],'b')
    def test_a_phone_that_is_away_can_be_released(self):
        self.claim('emulator-5580','a')
        self.poll('phone')
        release=lambda agent:self.app.route('POST',['devices','emulator-5580','release'],dict(agent=agent))
        with self.assertRaises(Failure):release('b')
        self.assertTrue(release('a')['ok'])
        self.poll()
        self.assertEqual(self.claim('emulator-5580','b')['agent'],'b')
    def test_another_phone_in_its_place_is_free(self):
        self.claim('emulator-5580','a')
        self.poll('phone')
        self.model=b'Other'
        self.poll()
        self.assertEqual(self.claim('emulator-5580','b')['agent'],'b')
    def test_anonymous_action(self):
        self.claim('emulator-5580','a')
        with self.assertRaises(Failure):
            self.app.route('POST',['devices','emulator-5580','actions'],dict(type='home'))

FIELD='<node class="android.widget.EditText" resource-id="app:id/%s" text="%s" password="%s" focused="%s" bounds="[0,%d][720,%d]" />'

class Ports(unittest.TestCase):
    """Another emulator of the same model takes the port of one that crashed."""
    def setUp(self):
        self.name,self.sent='A',[]
        def command(exe,*args,**kwargs):
            line=args[-1]
            if args[0]=='devices':return b'emulator-5580 device model:QA\n'
            if line=='getprop ro.boot.qemu.avd_name':
                if not self.name:raise Failure(502,'Android device did not respond')
                return self.name.encode()+b'\n'
            if 'size' in line:return b'720x1280'
            if 'density' in line:return b'320'
            if line.startswith('input'):self.sent.append(self.name)
            return b''
        for name in ['devices.adb','transports.adb']:
            mock=patch('surface_app.'+name,command)
            mock.start()
            self.addCleanup(mock.stop)
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.app=Application(tmp.name,'adb',None)
        self.addCleanup(self.app.close)
        self.claim('a')
    def claim(self,agent):
        return self.app.route('POST',['devices','claim'],dict(id='emulator-5580',agent=agent))
    def tap(self,agent):
        return self.app.route('POST',['devices','emulator-5580','actions'],dict(type='tap',x=5,y=5,agent=agent))
    def test_a_touch_for_one_does_not_reach_the_other(self):
        self.assertTrue(self.tap('a')['ok'])
        self.name='B'
        with self.assertRaises(Failure) as refused:self.tap('a')
        self.assertEqual(refused.exception.code,409)
        self.assertEqual(self.sent,['A'])
        self.assertTrue(self.tap('b')['ok'])
        self.assertEqual(self.sent,['A','B'])
    def test_one_missed_answer_keeps_the_phone(self):
        self.name=''
        self.assertEqual(len(self.app.route('GET',['devices'],{})['devices']),1)
        self.name='A'
        with self.assertRaises(Failure) as refused:self.claim('b')
        self.assertEqual(str(refused.exception),'No free phone')
    def test_the_other_is_not_claimed(self):
        with self.assertRaises(Failure):self.claim('b')
        self.name='B'
        self.assertEqual(self.claim('b')['agent'],'b')

class Turning(unittest.TestCase):
    def setUp(self):
        self.size,self.sent='1080x2400',[]
        def command(exe,*args,**kwargs):
            line=args[-1]
            if args[0]=='devices':return b'emulator-5580 device model:QA\n'
            if 'uiautomator' in args:return b'<hierarchy rotation="1"></hierarchy>'
            if line=='wm size':return b'Physical size: 1080x2400'
            if 'density' in line:return b'420'
            if 'dumpsys window displays' in line:
                return ('    init=1080x2400 420dpi cur=%s app=1080x2400 rng=1080x1017-2400x2337'%self.size).encode()
            if 'user-rotation' in line:self.size='2400x1080'
            if line.startswith('input'):self.sent.append(line)
            return b''
        for name in ['devices.adb','transports.adb']:
            mock=patch('surface_app.'+name,command)
            mock.start()
            self.addCleanup(mock.stop)
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.app=Application(tmp.name,'adb',None)
        self.addCleanup(self.app.close)
    def act(self,**action):
        return self.app.route('POST',['devices','emulator-5580','actions'],action)
    def shown(self):
        phone,=self.app.route('GET',['devices'],{})['devices']
        return phone['width'],phone['height']
    def test_a_turned_phone_can_be_touched_everywhere(self):
        self.assertEqual(self.shown(),(1080,2400))
        self.assertTrue(self.act(type='display',rotation=1)['ok'])
        self.assertEqual(self.shown(),(2400,1080))
        self.assertTrue(self.act(type='tap',x=2300,y=1000)['ok'])
        self.assertFalse(self.act(type='tap',x=1000,y=2300)['ok'])
        self.assertTrue(self.act(type='scroll',dy=400)['ok'])
        self.assertEqual(self.sent,['input tap 2300 1000','input swipe 1200 740 1200 340 350'])
    def test_a_swipe_can_hold_first(self):
        self.shown()
        self.assertTrue(self.act(type='swipe',**{'from':[500,900],'to':[500,300],'ms':800,'hold':True})['ok'])
        self.assertTrue(self.act(type='swipe',**{'from':[500,900],'to':[500,300],'ms':800})['ok'])
        self.assertEqual(self.sent,['input draganddrop 500 900 500 300 800','input swipe 500 900 500 300 800'])
    def test_a_phone_that_turned_by_itself_is_noticed(self):
        self.shown()
        self.size='2400x1080'
        self.assertTrue(self.act(type='tap',x=2300,y=1000)['ok'])
        self.size='1080x2400'
        self.assertTrue(self.act(type='home',then='look')['ok'])
        self.assertEqual(self.shown(),(1080,2400))

class Typing(unittest.TestCase):
    def setUp(self):
        self.fields=[('name','old','false','true')]
        self.sent=[]
        def command(exe,*args,**kwargs):
            if args[0]=='devices':return b'emulator-5580 device model:QA\n'
            if 'uiautomator' in args:
                rows=[FIELD%(name,text.replace('\n','&#10;'),*more,i*100,i*100+100) for i,(name,text,*more) in enumerate(self.fields)]
                return ('<hierarchy>'+''.join(rows)+'</hierarchy>').encode()
            if 'size' in args[-1]:return b'720x1280'
            if 'density' in args[-1]:return b'320'
            if args[-1].startswith('input'):self.sent.append(args[-1])
            if args[-1].startswith('input keyevent'):self.press(args[-1].split()[2:])
            return b''
        for name in ['devices.adb','transports.adb']:self.patch('surface_app.'+name,command)
        self.patch('surface_app.devices.time.sleep',lambda seconds:None)
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.app=Application(tmp.name,'adb',None)
        self.addCleanup(self.app.close)
    def patch(self,name,new):
        mock=patch(name,new)
        mock.start()
        self.addCleanup(mock.stop)
    def press(self,keys):
        # The cursor is at the end of the first line, where 123 puts it.
        for i,(name,text,password,focused) in enumerate(self.fields):
            if focused=='true':
                line,end,rest=text.partition('\n')
                after=(end+rest)[keys.count('112'):]
                self.fields[i]=(name,line[:max(0,len(line)-keys.count('67'))]+after,password,focused)
    def type(self,**fields):
        self.sent.clear()
        return self.app.route('POST',['devices','emulator-5580','actions'],dict(type='type',**fields))
    def test_replace_empties_the_field_first(self):
        self.assertTrue(self.type(text='new',replace=True)['ok'])
        self.assertEqual(self.sent,['input keyevent 123 67 67 67','input text new'])
    def test_without_replace_the_text_is_added(self):
        self.type(text='new')
        self.assertEqual(self.sent,['input text new'])
    def test_an_empty_field_has_nothing_to_delete(self):
        self.fields=[('name','','false','true')]
        self.type(text='new',replace=True)
        self.assertEqual(self.sent,['input text new'])
    def test_a_password_is_replaced_and_its_length_is_not_told(self):
        self.fields=[('pin','\u2022\u2022\u2022\u2022','true','true')]
        out=self.type(text='new',replace=True,then='look')
        self.assertEqual(self.sent,['input keyevent 123 67 67 67 67','input text new'])
        tree=self.app.route('GET',['devices','emulator-5580','tree'],{})
        self.assertNotIn('\u2022',str(out)+str(tree))
        self.assertNotIn('length',str(tree))
    def test_the_field_that_is_named_is_tapped_first(self):
        self.fields=[('name','old','false','true'),('city','Rome','false','false')]
        self.assertTrue(self.type(text='new',query=dict(testID='city'))['ok'])
        self.assertEqual(self.sent,['input tap 360 150','input text new'])
    def test_text_that_cannot_be_typed_deletes_nothing(self):
        self.assertFalse(self.type(text='caf\u00e9',replace=True)['ok'])
        self.assertFalse(self.type(replace=True)['ok'])
        self.assertEqual(self.sent,[])
    def test_a_long_text_of_several_lines_is_replaced_whole(self):
        self.fields=[('note','one\n'+'x'*700+'\nend','false','true')]
        self.assertTrue(self.type(text='new',replace=True)['ok'])
        self.assertEqual(self.fields[0][1],'')
        self.assertEqual(self.sent[-1],'input text new')
    def test_an_iphone_field_is_emptied_first(self):
        phone,sent=IPhone('/tmp/vm/socket'),[]
        phone.request=lambda **msg:sent.append(msg.get('name') or msg['params']['text']) or {}
        phone.act('type',dict(text='new',replace=True))
        self.assertEqual(sent,['cmd+a','delete','new'])
        sent.clear()
        phone.act('type',dict(text='new'))
        self.assertEqual(sent,['new'])

if __name__=='__main__':unittest.main()
