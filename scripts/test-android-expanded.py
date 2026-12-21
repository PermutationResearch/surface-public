"""Exercise published APKs from the pinned local catalog with Surface guest actions."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.builds import open_native
from surface_app.releases import read


class PublishedAndroidTests(unittest.TestCase):
    def launch(self,key):
        data,_ = read(key)
        self.sim = open_native(data)
        self.assertEqual(self.sim.native['engine'],'DEX')

    def labels(self,role=None):
        return [n['label'] for n in self.sim.observe()['tree']
                if n['visible'] and (not role or n['role']==role)]

    def act(self,kind,**options):
        result = self.sim.run(dict(type=kind,**options))
        self.assertTrue(result['ok'],result)

    def tap(self,*labels):
        for label in labels:
            self.act('tap',query=dict(label=label,role='Button',visible=True))

    def test_click_counter(self):
        self.launch('counter')
        self.tap('Increase counter','Increase counter','Decrease counter')
        self.assertIn('Counter: 1',self.labels())
        self.tap('Reset counter')
        self.assertIn('Counter: 0',self.labels())

    def test_dadosd(self):
        self.launch('dice')
        previous = self.labels('Text')
        self.tap('Gerar Dados')
        self.assertNotEqual(previous,self.labels('Text'))
        self.tap('Sobre')
        self.assertIn('Desenvolvedores',self.labels())
        self.act('back')
        self.assertIn('Gerar Dados',self.labels('Button'))

    def test_signboard(self):
        self.launch('signboard')
        self.act('long_press',query=dict(label='Long-press to edit'))
        self.act('tap',query=dict(role='TextInput'))
        self.act('clear')
        self.act('type',text='Platform 7')
        self.tap('OK')
        self.assertIn('Platform 7',self.labels('Text'))
        self.act('long_press',query=dict(label='Platform 7'))
        self.assertIn('Platform 7',self.labels('Button'))
        self.tap('×')
        self.assertNotIn('Platform 7',self.labels('Button'))
        self.tap('Cancel')
        self.assertIn('Platform 7',self.labels('Text'))

    def test_breathing(self):
        self.launch('breathing')
        self.assertIn('Before you start',self.labels())
        self.tap('I understand','⚙')
        self.assertIn('Settings',self.labels())
        self.act('back')
        self.tap('Start')
        self.act('advance',ms=5000)
        self.assertIn('Breathe in 3',self.labels())
        self.tap('Pause')
        self.act('advance',ms=4000)
        self.assertIn('Breathe in 3',self.labels())
        self.tap('Resume')
        self.act('advance',ms=4000)
        self.assertIn('Hold 3',self.labels())
        self.tap('Reset')
        self.assertIn('Start',self.labels('Button'))

    def test_heading(self):
        self.launch('heading')
        self.tap('9','0','TAS','1','0','0','WD','0','WS','1','0')
        display = self.labels('Text')
        self.assertEqual(display[display.index('TH')+1],'84')
        self.assertEqual(display[display.index('GS')+1],'99')
        self.tap('DEL')
        display = self.labels('Text')
        self.assertEqual(display[display.index('WS')+1],'1')


if __name__=='__main__':
    unittest.main()
