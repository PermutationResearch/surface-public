"""Small binary resource fixtures for Android's XML and table readers."""
from pathlib import Path
from struct import pack
import sys
from types import SimpleNamespace
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app.resources import resource, inflate
from surface_app.android_layout import layout


def chunk(kind, header, body=b''):
    return pack('<HHI', kind, 8+len(header), 8+len(header)+len(body))+header+body


def pool(*values):
    offsets = data = b''
    for value in values:
        raw = value.encode() if isinstance(value,str) else value
        offsets += pack('<I',len(data))
        data += bytes([len(raw.decode('utf8','surrogatepass')),len(raw)]) + raw + b'\0'
    return chunk(1,pack('<5I',len(values),0,256,28+len(offsets),0),offsets+data)


BASE = 0x7f010000


def table(index_format=0):
    values = pool('outer.xml','inner.xml',b'Play \xed\xa0\xbc\xed\xbe\xae')
    entries = b''.join(pack('<HHI',i,8|(kind<<8),value)
                       for i,(kind,value) in enumerate([(3,0),(3,1),(3,2),(1,BASE+2)]))
    indices = b''.join([pack('<I',8*i),pack('<HH',i,2*i),pack('<H',2*i)][index_format]
                       for i in range(4))
    header = pack('<BBHIII',1,index_format,0,4,24+len(indices),4)
    group = chunk(0x200,pack('<I',0x7f),chunk(0x201,header,indices+entries))
    return chunk(2,pack('<I',1),values+group)


def xml(root,child,*attrs):
    names = pool(root,child,*(name for name,_,_ in attrs))
    properties = b''.join(pack('<IIIHBBI',0xffffffff,i,0xffffffff,8,0,t,v)
                          for i,(_,t,v) in enumerate(attrs,2))
    def start(name,n,body):
        return chunk(0x102,bytes(8),pack('<II6H',0xffffffff,name,20,20,n,0,0,0)+body)
    def end(name):
        return chunk(0x103,bytes(8),pack('<II',0xffffffff,name))
    return chunk(3,b'',names+start(0,0,b'')+start(1,len(attrs),properties)+end(1)+end(0))


class LayoutTests(unittest.TestCase):
    def test_compact_resource_alias_and_supplementary_character(self):
        for fmt in (0,1,2):
            with self.subTest(index_format=fmt):
                self.assertEqual(resource(table(fmt),BASE+3),'Play 🎮')

    def test_merged_control_keeps_guest_identity_and_checked_label(self):
        files = {'resources.arsc':table(),
                 'outer.xml':xml('LinearLayout','include',('layout',1,BASE+1)),
                 'inner.xml':xml('merge','ToggleButton',('id',1,42),('textOn',1,BASE+3),
                                 ('checked',18,1))}
        wrapper,ids = inflate(files.__getitem__,BASE)
        root = wrapper.children[0]
        self.assertIs(root.children[0],ids[42])
        guest = SimpleNamespace(root=root,toast=None,dialog=None,names={})
        row = layout(guest)['children'][0]['children'][0]
        self.assertEqual(row['text'],'✓ Play 🎮')
        self.assertIs(guest.controls[row['name']],ids[42])

    def test_default_plural_uses_map_keys(self):
        # Store other before one to catch positional lookups.
        items = b''.join(pack('<IHBBI',key,8,0,3,i) for i,key in enumerate((0x01000004,0x01000006)))
        bag = pack('<HHIII',16,1,0,0,2)+items
        header = pack('<BBHIII',1,0,0,1,28,4)
        group = chunk(0x200,pack('<I',0x7f),chunk(0x201,header,bytes(4)+bag))
        blob = chunk(2,pack('<I',1),pool('sets','set')+group)
        self.assertEqual([resource(blob,BASE,quantity=n) for n in (0,1,2)],['sets','set','sets'])

    def test_include_cycle(self):
        files = {'resources.arsc':table(),'outer.xml':xml('LinearLayout','include',('layout',1,BASE))}
        with self.assertRaisesRegex(ValueError,'Cyclic'):
            inflate(files.__getitem__,BASE)

    def test_surfaceview_stays_unsupported(self):
        files = {'resources.arsc':table(),'outer.xml':xml('LinearLayout','SurfaceView')}
        with self.assertRaisesRegex(ValueError,'SurfaceView'):
            inflate(files.__getitem__,BASE)


if __name__=='__main__':
    unittest.main()
