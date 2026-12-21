"""Published Android releases exercising guest-local framework services."""
from hashlib import sha256
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.builds import open_native


class DeviceTests(unittest.TestCase):
    def launch(self,file,digest):
        path = FOLDER/file
        if not path.is_file():
            self.skipTest('Missing cached release '+file)
        raw = path.read_bytes()
        self.assertEqual(sha256(raw).hexdigest(),digest)
        sim = open_native(raw)
        self.assertTrue(any(n.get('label') for n in sim.nodes))
        return sim

    def test_snapfade(self):
        sim = self.launch('app.snapfade_4.apk',
                          '649278943702ad5cb5f1bde9aa0943794c1f6d7d0935aeedd905359d24dc8ff5')

    def test_alarmclock(self):
        sim = self.launch('com.angrydoughnuts.android.alarmclock_27.apk',
                          'bf15ea9de21c513ff57124b85ca0eb28cceeeee95de523c2095503aebe4709cb')

    def test_jtt(self):
        sim = self.launch('com.aragaer.jtt_36.apk',
                          '8ffa7288a604109650def2ff3d1f44e535545278eebecd148c0ddbf56d873b3c')

    def test_hayago(self):
        sim = self.launch('com.biotstoiq.hayago_21.apk',
                          'c7f8e8b03ff8f99e99386408d159eaeadcfb1729ff86f6fed362dc719861492c')

    def test_speedtest(self):
        sim = self.launch('com.dosse.speedtest_9.apk',
                          'c3056ecf5dd4a0b543a6b46f4465e0336f6d74a584118580258e053d4097114a')

    def test_gps(self):
        sim = self.launch('com.github.mrrar.gps_locker_11.apk',
                          '88b1310c94d5e8c0e9992388789bce8d02fa71ba5610487749ea93af32071fec')

    def test_balancetheball(self):
        sim = self.launch('com.jeffliu.balancetheball_4.apk',
                          '6180534b151e4d50365b21483f3719e32f207a42675dee20227de449c875c1e2')

    def test_autoshine(self):
        sim = self.launch('com.mine.autoshine_6.apk',
                          '11de1c25078cd5c028939be47d3db00b06184f8eda3fed9a4c76253f6b70a4cd')

    def test_roam(self):
        sim = self.launch('com.nic.roam_7.apk',
                          '7bf434e19007603f61dd48ce5e3eb853942fb1607e6f115d753449cfc6650af5')

    def test_applicationsinfo(self):
        sim = self.launch('com.oF2pks.applicationsinfo_19.apk',
                          'c0188f5f1f566e12324bd6bf4bf4f1b9408d852c6cc6b113706503031f13eebd')

    def test_kalturadeviceinfos(self):
        sim = self.launch('com.oF2pks.kalturadeviceinfos_24.apk',
                          '218e213d1014a5ae981160274173bcd5f259defa3805e3465f1c10e4f8ea73d9')

    def test_bizzle(self):
        sim = self.launch('com.page.bizzle_2.apk',
                          '918a8e017d7fd0eb9cc42dccf583643c5040476c039481c786d2d4a8fd3b7f5c')

    def test_phonefonefun(self):
        sim = self.launch('com.quaap.phonefonefun_13.apk',
                          'c0cc0d0f7978f7b472c43edf8a27837a71dbfbc4a04a473c9b53c0ad385ac8c1')

    def test_clipboardeditor(self):
        sim = self.launch('com.trianguloy.clipboardeditor_9.apk',
                          'c48ea80d4a5362dae4108f5b522a56b26e5be0083c6da8bc7978c6ef631068df')

    def test_isuseramonkey(self):
        sim = self.launch('com.trianguloy.isUserAMonkey_3.apk',
                          '8b6e0b95b5ff16811d6c43fbad6dfa00db3c36f28b94023db84c0175478ebebd')

    def test_android(self):
        sim = self.launch('com.tss.android_72.apk',
                          'bf47d0e803271cfcd512943f3072b453cca96d89ff91fb4fbcf6b28c91242314')

    def test_headphoneindicator(self):
        sim = self.launch('de.cweiske.headphoneindicator_3.apk',
                          '816e49cacfe137c91929a3983a0418fccd8c15c9e94fdb8a58b245f3bc262fb5')

    def test_usercontrolleddecryptionoperations(self):
        sim = self.launch('de.nellessen.usercontrolleddecryptionoperations_6.apk',
                          'cdf399505f4af06ed1d513877d1c8de2f0c3ee8a0216594affa94aeb2ba029c7')

    def test_gc(self):
        sim = self.launch('dev.scarf.gc_7.apk',
                          '206e665639ffaa7c358f9defd3a1114a211196d3cca7de33be92d456f12e3ad2')

    def test_camerasilencer(self):
        sim = self.launch('dev.serika.camerasilencer_5.apk',
                          'b3f10402aa07384aaad7d612fc0c1bc0cecd7d8e1ec20691a2f472c9b9cc9042')
        sim.step(dict(type='tap',query=dict(label='Start manual guard')))
        self.assertTrue(any(n.get('label')=='Stop manual guard' for n in sim.nodes))

    def test_btcwidget(self):
        sim = self.launch('org.cheeserobot.btcwidget_17.apk',
                          '98ad03eb56e764fad3b22736e3f981874c2e47dde439ac8001b927d35a42e480')

    def test_termbin(self):
        sim = self.launch('org.droidtr.termbin_1.apk',
                          '347c21bdcfe1095aa982b0e232c3f6c7daafb6a5b4b629c03ab6db5a23b73483')

    def test_ghostrain(self):
        sim = self.launch('org.ghostrain_22.apk',
                          'd52ded1efca59ca764e6437af5c3fc4a41e4ad181fdff128c8b891a11b138ea9')

    def test_vi(self):
        sim = self.launch('org.vi_server.androidudpbus_1.apk',
                          'e6085f344fcd764625a9f4491c0aa6803256d754feb3bf1d0797ad2169cfc87f')

    def test_andiodine_options_menu(self):
        # Menu items without showAsAction sit behind the overflow button, as on a phone.
        sim = self.launch('org.xapek.andiodine_7.apk',
                          'fd1d6320de402ca2d7b67fe18856cc1287ffd917bb389ef7b13437243dd4e288')
        self.assertNotIn('About',[n.get('label') for n in sim.nodes])
        sim.step(dict(type='tap',query=dict(label='⋮')))
        self.assertIn('About',[n.get('label') for n in sim.nodes])

    def test_termuc_editable_buffer(self):
        # Its TextViews declare bufferType="editable" and clear their Editable at launch.
        self.launch('cn.rbc.termuc_13.apk','d27b05c6a214b2cc02a4d27255cab2fad06e803b02940572a3baf163102b14cc')

    def test_scribe4_meta_data_splash(self):
        # The splash reads its timeout from manifest meta-data and shows an empty asset page.
        self.launch('eu.veldsoft.scribe4_4.apk','a1e64c18f4512b399b0ce3d77ac2f2e7dac797a0f4472f365f5eb445f351120c')

    def test_tuner_multidimensional_array(self):
        self.launch('org.billthefarmer.tuner_158.apk',
                    '7fbfaee87f3402f7c4b269ac42a36a2ff2c91b382655647efad23d631caff944')

    def test_scope_toast_view(self):
        sim = self.launch('org.billthefarmer.scope_140.apk',
                          '0e34439ce43bfd47d039ab91a7056051e0cf94c03948eb97236d7d2648ea17de')
        button = next(n for n in sim.nodes if n['role']=='Button' and n.get('label'))
        sim.step(dict(type='tap',query={'name':button['name']}))

    def test_trovepass_asset_loader(self):
        # Its WebViewClient serves https://appassets.androidplatform.net/ from the APK, so no offline page.
        sim = self.launch('io.github.u_20240816.trovepass_10000.apk',
                          '8d7252e776aa587d58ae5a2f486a0e353ca916524cec69322cf4c2584d6c6dfa')
        labels = [n.get('label') or '' for n in sim.nodes]
        self.assertFalse(any('Webpage not available' in label for label in labels),labels[:4])
        self.assertGreater(len([label for label in labels if label]),1)


if __name__=='__main__':
    FOLDER = Path(sys.argv.pop(1)) if len(sys.argv)>1 else ROOT/'var/compat-lab/apks'
    unittest.main()
