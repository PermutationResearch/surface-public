"""Reflection over guest classes: declared methods, modifiers and runtime-visible annotations from the DEX."""
from io import BytesIO
from pathlib import Path
import sys
import unittest
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.dalvik import Dex

MINOS = ROOT/'var/compat-lab/apks/de.tcrass.minos_10004.apk'
ACTIVITY = 'Lde/tcrass/minos/MainActivity;'
SUBSCRIBE = 'Lorg/greenrobot/eventbus/Subscribe;'
CLASS = 'Ljava/lang/Class;'
METHOD = 'Ljava/lang/reflect/Method;'


class GuestReflection(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not MINOS.is_file():
            raise unittest.SkipTest('Missing local APK '+MINOS.name)
        archive = ZipFile(BytesIO(MINOS.read_bytes()))
        cls.vm = Dex(archive.read('classes.dex'),archive.read)
        try:
            cls.vm.start()  # Links the classes, then launches; only the linked classes matter here.
        except ValueError:
            pass  # GuestException is a ValueError: a launch that stops early leaves the classes linked.

    def call(self,owner,name,result,params,args):
        return self.vm.invoke((owner,name,result,params),args,0,virtual=True)

    def declared(self):
        return self.call(CLASS,'getDeclaredMethods','[Ljava/lang/reflect/Method;',(),[ACTIVITY])

    def test_declared_methods_are_the_classes_own(self):
        names = {self.call(METHOD,'getName','Ljava/lang/String;',(),[m]) for m in self.declared()}
        self.assertIn('onGameSettingsChanged',names)
        self.assertIn('onCreate',names)
        self.assertNotIn('<init>',names,'constructors are not methods')

    def test_subscribe_annotation_and_its_elements(self):
        method = next(m for m in self.declared() if m.text=='onGameSettingsChanged')
        self.assertEqual(self.call(METHOD,'getModifiers','I',(),[method])&1,1,'EventBus requires a public method')
        found = self.call(METHOD,'getAnnotation','Ljava/lang/annotation/Annotation;',(CLASS,),[method,SUBSCRIBE])
        self.assertEqual(found.fields['annotationType'],SUBSCRIBE)
        # The app writes a bare @Subscribe: every element comes from Subscribe's AnnotationDefault.
        mode = self.call(SUBSCRIBE,'threadMode','Lorg/greenrobot/eventbus/ThreadMode;',(),[found])
        self.assertEqual(mode.text,'POSTING')
        self.assertIs(mode,self.vm.statics[('Lorg/greenrobot/eventbus/ThreadMode;','POSTING','Lorg/greenrobot/eventbus/ThreadMode;')],
                      'an enum element is the enum constant itself')
        self.assertEqual(self.call(SUBSCRIBE,'priority','I',(),[found]),0)
        self.assertEqual(self.call(SUBSCRIBE,'sticky','Z',(),[found]),0)

    def test_unannotated_method_has_no_annotation(self):
        method = next(m for m in self.declared() if m.text=='onCreate')
        self.assertEqual(self.call(METHOD,'getAnnotation','Ljava/lang/annotation/Annotation;',(CLASS,),[method,SUBSCRIBE]),0)


    def test_declared_fields_with_types_and_modifiers(self):
        found = self.call(CLASS,'getDeclaredFields','[Ljava/lang/reflect/Field;',(),[ACTIVITY])
        names = [field.text for field in found]
        self.assertIn('gameContainer',names)
        container = found[names.index('gameContainer')]
        self.assertEqual(self.call('Ljava/lang/reflect/Field;','getType','Ljava/lang/Class;',(),[container]),
                         'Landroid/widget/FrameLayout;')
        self.assertEqual(self.call('Ljava/lang/reflect/Field;','getModifiers','I',(),[container])&8,0,'an instance field')

    def test_system_annotations_are_not_visible(self):
        # MainActivity$3 carries only the build's EnclosingMethod and InnerClass annotations (SYSTEM visibility).
        found = self.call(CLASS,'getAnnotations','[Ljava/lang/annotation/Annotation;',(),['Lde/tcrass/minos/MainActivity$3;'])
        self.assertEqual(found,[])


if __name__=='__main__':
    unittest.main()
