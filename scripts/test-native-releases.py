"""Run the publisher binaries through the public Surface session and action paths."""
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.application import Application
from surface_app.pixels import decode
from surface_app.releases import FOLDER


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.app = Application(tmp.name,'off',None)
        self.addCleanup(self.app.close)

    def launch(self,key):
        row = self.app.route('POST',['releases',key],{})
        self.assertNotIn('package',row)
        self.assertTrue(row['native'])
        self.path = ['sessions',row['id']]
        return row

    def act(self,*actions):
        result = self.app.route('POST',self.path+['actions'],dict(actions=list(actions)))
        self.assertTrue(result['ok'],result)
        return self.app.route('GET',self.path+['tree'],{})['nodes']

    def frame(self):
        return self.app.route('GET',self.path+['screenshot.png'],{})[1]

    def test_expression_history(self):
        self.launch('evaluator')
        for expression,answer in [('2+3*4','14.0'),('sqrt(81)','9.0'),('2^10','1024.0'),
                                  ('1.5+2.25','3.75'),('x=12','12.0'),('x+=5','17.0'),
                                  ('x+8','25.0'),('1/0','Infinity'),('help','pressing [done]'),
                                  ('(50-8)/2','21.0')]:
            nodes = self.act(dict(type='type',text=expression),dict(type='enter'),
                             dict(type='assert',contains=answer))
            self.assertTrue(any(n['focused'] and n['visible'] and n['role']=='TextInput' for n in nodes))

    def test_color_wheel(self):
        self.launch('pixels')
        self.act(dict(type='assert',contains='Swipe on screen'))
        for color in ['ff0000','00ff00','0000ff','00ffff','ff00ff','ffff00','ffffff','000000']:
            self.act({'type':'swipe','from':[350,400],'to':[20,400],'ms':250})
            rgba = decode(self.frame())
            self.assertTrue(rgba == bytes.fromhex(color+"ff")*(390*844),color)
        nodes = self.act({'type':'swipe','from':[20,400],'to':[350,400],'ms':250})
        self.assertEqual(nodes[0]['background'],'#ffffff')
        nodes = self.act(dict(type='tap',x=150,y=200))
        self.assertEqual(nodes[0]['background'],'#000000')

    def test_intent_relaunch(self):
        self.launch('red')
        self.assertEqual(decode(self.frame())[:4],bytes.fromhex('ff0000ff'))
        for extras,expected in [({'color':'blue'},'#0000ff'),({'colour':'#01f2b3'},'#01f2b3')]:
            self.assertEqual(self.act(dict(type='intent',extras=extras))[0]['background'],expected)

    def test_motion(self):
        for key in ('motion','system'):
            with self.subTest(key=key):
                row = self.launch(key)
                if key=='system':
                    index = row['native']['tabs'].index('Motion')
                    self.act(dict(type='tab',index=index))
                    row = self.app.route('GET',self.path,{})
                    self.assertEqual(row['native']['active'],'MotionController')
                self.assertTrue(row['native']['motion'])
                start = self.act(dict(type='assert',contains='available: accel 1'))
                def front(nodes):
                    return next(n['frame'] for n in nodes if n['label']=='K40')
                before = self.frame()
                tilted = self.act(dict(type='tilt',roll=45),dict(type='assert',contains='+45.0'))
                self.assertLess(front(tilted)['h'],front(start)['h'])
                self.assertNotEqual(self.frame(),before)
                reset = self.act(dict(type='tap',x=190,y=220))
                self.assertEqual(front(reset),front(start))
                back = self.act(dict(type='tilt',roll=-135))
                self.assertFalse(any(n['label']=='K40' for n in back))
                self.assertGreaterEqual(len(self.app.route('GET',self.path,{})['frame_ids']),4)

    def test_system_check(self):
        row = self.launch('system')
        tabs = row['native']['tabs']
        self.assertEqual(tabs,['GPU','Metal','Sensors','GPS','Motion','Video','Effects','Pixels'])
        def visit(name,*steps):
            nodes = self.act(dict(type='tab',index=tabs.index(name)),*steps)
            self.assertEqual(self.app.route('GET',self.path,{})['native']['selected'],tabs.index(name))
            return ' '.join(n['label'] for n in nodes)
        def tap(text):
            return dict(type='tap',query=dict(label=text,role='Button'))
        self.assertIn('83 of 83',visit('GPU',tap('Run')))
        self.assertIn('Run again',visit('Metal',tap('Run')))
        self.assertIn('Device motion',visit('Sensors',tap('Next rows')))
        self.assertIn('10 km',visit('GPS',tap('Position hidden')))
        self.assertIn('K40',visit('Motion'))
        self.assertIn('time 1.50',visit('Video',tap('Run'),
            dict(type='playback',ms=1500,width=640,height=360,playing=True)))
        kind,media = self.app.route('GET',self.path+['media.mp4'],{})
        self.assertEqual(kind,'video/mp4')
        self.assertEqual(media[4:8],b'ftyp')
        self.assertIn('scenario: fps',visit('Effects',tap('Run')))
        self.assertIn('Run again',visit('Pixels',tap('Run')))
        self.assertIn('83 of 83',visit('GPU'))

    def test_swift_views(self):
        row = self.launch('cpu')
        self.assertIn('SwiftUI preview',row['native']['engine'])
        self.assertEqual(row['native']['tabs'],['CPU','RAM','STORAGE','UPTIME','HARDWARE SPECS'])
        for index,label in enumerate(row['native']['tabs']):
            nodes = self.act(dict(type='tab',index=index))
            self.assertIn(label,[n['label'] for n in nodes if n['role']=='Text' and n['testID']!='screen-title'])

    def test_direct_upload(self):
        data = (FOLDER/'SystemCheck-1.5.ipa').read_bytes()
        auto = self.app.route('POST',['builds','native'],data)
        self.assertEqual(auto['native']['entry'],'CheckDelegate')
        self.assertEqual(auto['native']['active'],'GPUController')
        row = self.app.route('POST',['builds','native','MotionController'],data)
        self.assertTrue(row['native']['motion'])


if __name__=='__main__':
    unittest.main()
