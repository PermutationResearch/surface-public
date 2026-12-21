"""The session's phone as apps query it: the display, its metrics, and the vibrator."""
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.builds import open_native
from surface_app.native import Widget

MINOS = ROOT/'var/compat-lab/apks/de.tcrass.minos_10004.apk'  # Reads the display, its dpi and the vibrator.
CONTEXT = 'Landroid/content/Context;'


class Screen(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not MINOS.is_file():
            raise unittest.SkipTest('Missing local APK '+MINOS.name)
        cls.vm = open_native(MINOS.read_bytes()).program

    def call(self,owner,name,result,params,args):
        return self.vm.invoke((owner,name,result,params),args,0,virtual=True)

    def service(self,name):
        return self.call(CONTEXT,'getSystemService','Ljava/lang/Object;',('Ljava/lang/String;',),[self.vm.activity,name])

    def test_default_display_size(self):
        manager = self.service('window')
        display = self.call('Landroid/view/WindowManager;','getDefaultDisplay','Landroid/view/Display;',(),[manager])
        self.assertEqual(self.call('Landroid/view/Display;','getWidth','I',(),[display]),390)
        self.assertEqual(self.call('Landroid/view/Display;','getHeight','I',(),[display]),844)

    def test_display_metrics_dpi(self):
        manager = self.service('window')
        display = self.call('Landroid/view/WindowManager;','getDefaultDisplay','Landroid/view/Display;',(),[manager])
        metrics = Widget('Landroid/util/DisplayMetrics;')
        self.call('Landroid/view/Display;','getMetrics','V',('Landroid/util/DisplayMetrics;',),[display,metrics])
        xdpi = next((v for k,v in metrics.fields.items() if k[1]=='xdpi'),None)
        self.assertEqual(xdpi,160.0,'an mdpi screen; apps divide by it')

    def test_vibrator_records_requests(self):
        vibrator = self.service('vibrator')
        self.assertEqual(self.call('Landroid/os/Vibrator;','hasVibrator','Z',(),[vibrator]),1)
        before = len(vibrator.fields.get('vibrations',[]))
        self.call('Landroid/os/Vibrator;','vibrate','V',('J',),[vibrator,250,0])
        self.assertEqual(vibrator.fields['vibrations'][before:],[250])


if __name__=='__main__':
    unittest.main()
