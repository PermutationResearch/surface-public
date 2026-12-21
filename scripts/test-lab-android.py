"""Run against cached releases via Surface's isolated offline workers."""
from pathlib import Path
from runpy import run_path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
FOLDER = ROOT/'var/compat-lab/apks'
child = run_path(str(ROOT/'scripts/compat-lab.py'))['child']


class PublishedAndroid(unittest.TestCase):
    def check_release(self,filename,status):
        path = FOLDER/filename
        if not path.is_file():
            self.skipTest('Missing local APK '+filename)
        row = child(path)
        self.assertEqual(row['status'],status,row)
        self.assertGreater(row['nodes'],0)

    def test_libre_sms_backup(self):
        self.check_release('com.ashkanrafiee.libresmsbackup_11000.apk','changed')

    def test_libre_contacts_backup(self):
        self.check_release('com.ashkanrafiee.librecontactsbackup_35.apk','changed')

    def test_chess_clock(self):
        self.check_release('com.chessclock.android_31.apk','rendered')

    def test_bouncy(self):
        self.check_release('io.github.ebraminio.bouncy_1.apk','rendered')

    def test_ugaday_tap(self):
        self.check_release('ru.zxalexis.ugaday_15.apk','changed')

    def test_rkfread_tap(self):
        self.check_release('se.norenh.rkfread_4.apk','changed')

    def test_file_dialog(self):
        # Its posted startup Runnables close the menu before the first frame, as on a phone. With no
        # external storage in the session the path is empty, so the first button, '<-', has nowhere to go.
        self.check_release('com.martinmimigames.simplefileexplorer_20.apk','tap-accepted')

    def test_ethic_compass(self):
        self.check_release('org.jpi59.ethiccompass_4.apk','rendered')

    def test_app_shelf(self):
        # Integer.valueOf(0) in a list must not read as null in Kotlin's null check; Map.Entry.setValue
        # writes through to its map.
        self.check_release('io.github.xtratter.appshelf_90.apk','changed')

    def test_k4android(self):
        # An obfuscated support-library fragment, built through the activity's onCreateView hook, with its
        # ListFragment's instanceof ListView check, main-thread Looper check and a platform CursorAdapter.
        self.check_release('de.k4ever.k4android_10.apk','tap-accepted')

    def test_timescale(self):
        # A DOM-parsed XML data file, and bulkInsert reaching the app's own ContentProvider.
        self.check_release('org.tengel.timescale_14.apk','changed')

    def test_nemi(self):
        # ICU DateIntervalFormat, java.time formatting, DayOfWeek names and LocalDate.MAX; the tap reaches
        # Compose focus handling (hasFocus, isLaidOut, OnBackInvokedDispatcher) and changes the screen.
        self.check_release('dev.sjaramillo.nemi_2.apk','changed')

    def test_vitosha(self):
        # Object.wait in a background thread ends that thread's slice instead of the session.
        self.check_release('eu.veldsoft.vitosha.poker.odds_2.apk','rendered')

    def test_ringdroid(self):
        # Kotlin atomics through sun.misc.Unsafe, the dialog builder cast to AlertDialog, and Context.getText:
        # the app opens on its own error, as the session mounts no external storage.
        path = FOLDER/'org.thayyil.ringdroid_30201.apk'
        if not path.is_file():
            self.skipTest('Missing local APK '+path.name)
        from surface_app.builds import open_native
        labels = [n.get('label') for n in open_native(path.read_bytes()).nodes]
        self.assertIn('Error',labels)
        self.assertIn('have an SD Card inserted.',labels)

    def test_adnihilation(self):
        # It lists its ad images by reflecting over its resource class's fields, then queues them with addLast.
        self.check_release('com.trianguloy.adnihilation_3.apk','tap-accepted')

    def test_midnightbeam(self):
        # Its TV activity calls finish() in onCreate and opens PhoneActivity: the finishing activity gets no
        # onResume. PhoneActivity schedules its WebView load after startup.
        path = FOLDER/'dev.midnightbeam_40.apk'
        if not path.is_file():
            self.skipTest('Missing local APK '+path.name)
        from surface_app.builds import open_native
        vm = open_native(path.read_bytes()).program
        self.assertEqual(vm.activity.kind,'Ldev/midnightbeam/PhoneActivity;')
        self.assertEqual(vm.stack,[],'the finished activity is gone')

    def test_privdnsqt(self):
        # The first-run help dialog holds a VideoView of the app's own raw video: playback state, no frames.
        self.check_release('com.jpwolfso.privdnsqt_6.apk','changed')

    def test_minos(self):
        # EventBus finds @Subscribe methods by reflection; onPostCreate starts the game, sized by DisplayMetrics dpi;
        # the maze uses ArrayList(Set), Deque, Vibrator and logging Levels.
        # Only the title shows: the maze is drawn on a canvas, which the session does not draw.
        self.check_release('de.tcrass.minos_10004.apk','rendered')

    def test_firehose_remote(self):
        # kotlin.Unit's INSTANCE is one object; SharedPreferences.getAll; StateListDrawable.
        self.check_release('io.github.austriancanvassociety.firehoseremote_4.apk','changed')

    def test_microtimer(self):
        self.check_release('dubrowgn.microtimer_9.apk','changed')

    def test_atmosphere(self):
        # A theme attribute reference in a custom view's attributes reads as unset, not as its raw value.
        self.check_release('org.tamanegi.atmosphere_9.apk','rendered')

    def test_chmupocasi(self):
        # An animated-rotate drawable resource.
        self.check_release('cz.jirkovsky.lukas.chmupocasi_30013.apk','tap-accepted')


if __name__=='__main__':
    if len(sys.argv)>1 and Path(sys.argv[1]).is_dir():
        FOLDER = Path(sys.argv.pop(1))
    unittest.main()
