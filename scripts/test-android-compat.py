"""Compile small Android programs and exercise their DEX through the public loader."""
from io import BytesIO
import os
from pathlib import Path
from shutil import which
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from zipfile import ZipFile

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.builds import open_native


def apk(*images,library=None):
    buf = BytesIO()
    with ZipFile(buf,'w') as archive:
        for index,data in enumerate(images,1):
            archive.writestr(f'classes{index if index>1 else ""}.dex',data)
        if library is not None:
            archive.writestr('lib/arm64-v8a/libmath_guest.so',library)
    return buf.getvalue()


class Compatibility(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # The AndroidX declarations are compile-only API stubs. Only application
        # bytecode goes into the test APK, so the runtime supplies the bindings.
        jar = os.environ.get('ANDROID_JAR')
        if not jar and 'ANDROID_HOME' in os.environ:
            jar = os.path.join(os.environ['ANDROID_HOME'],'platforms/android-34/android.jar')
        if not jar or not which('javac') or not which('d8'):
            raise unittest.SkipTest('Requires javac, d8 and ANDROID_JAR or Android SDK 34')
        sources = {
            'AppCompatActivity': 'package androidx.appcompat.app; public class AppCompatActivity extends android.app.Activity {}',
            'Intrinsics': '''package kotlin.jvm.internal;
                public class Intrinsics {
                    public static void checkNotNullExpressionValue(Object o, String name) {}
                }''',
            'AppCompatButton': '''package androidx.appcompat.widget;
                public class AppCompatButton extends android.widget.Button {
                    public AppCompatButton(android.content.Context context) { super(context); }
                }''',
            'Counter': '''package demo;
                public class Counter implements android.view.View.OnClickListener {
                    public static int initial = 4;
                    public int count;
                    public static String label(int n) { return String.valueOf(n); }
                    public static String label(String s) { return s; }
                    public void onClick(String s) { count = 100; }
                    public void onClick(android.view.View view) {
                        kotlin.jvm.internal.Intrinsics.checkNotNullExpressionValue(view,"button");
                        ((android.widget.Button)view).setText(Main.describe(++count));
                    }
                }''',
            'Main': '''package demo;
                public class Main extends androidx.appcompat.app.AppCompatActivity {
                    public static String describe(int n) { return Counter.label(n); }
                    protected void onCreate(android.os.Bundle state) {
                        super.onCreate(state);
                        getIntent();
                        Counter counter = new Counter();
                        counter.count = Counter.initial;
                        androidx.appcompat.widget.AppCompatButton button =
                            new androidx.appcompat.widget.AppCompatButton(this);
                        button.setText(Counter.label(counter.count));
                        button.setContentDescription("Counter 🚀");
                        button.setOnClickListener(counter);
                        setContentView(button);
                    }
                }''',
            'Arithmetic': '''package demo;
                public class Arithmetic extends android.app.Activity {
                    static { System.loadLibrary("math_guest"); }
                    private static native int mix(int a, int b);
                    private static native String title(String label);
                    protected void onCreate(android.os.Bundle state) {
                        android.widget.TextView label = new android.widget.TextView(this);
                        label.setText(String.valueOf(mix(-11,7)));
                        label.setContentDescription(title("#Score 🚀"));
                        setContentView(label);
                    }
                }''',
            'ComponentActivity': '''package androidx.activity;
                public class ComponentActivity extends android.app.Activity {}''',
            'Composer': '''package androidx.compose.runtime;
                public interface Composer { boolean getSkipping(); }''',
            'CompositionContext': '''package androidx.compose.runtime;
                public abstract class CompositionContext {}''',
            'Function2': '''package kotlin.jvm.functions;
                public interface Function2 { Object invoke(Object composer,Object changed); }''',
            'ComponentActivityKt': '''package androidx.activity.compose;
                public class ComponentActivityKt {
                    public static void setContent$default(androidx.activity.ComponentActivity a,
                       androidx.compose.runtime.CompositionContext ctx,
                       kotlin.jvm.functions.Function2 content, int flags, Object marker) {}
                }''',
            'TextKt': '''package androidx.compose.material3;
                public class TextKt {
                    public static void Text(String s,androidx.compose.runtime.Composer c,int changed) {}
                }''',
            'LabelScreen': '''package demo;
                public class LabelScreen extends androidx.activity.ComponentActivity
                                         implements kotlin.jvm.functions.Function2 {
                    protected void onCreate(android.os.Bundle b) {
                        super.onCreate(b);
                        androidx.activity.compose.ComponentActivityKt.setContent$default(this,null,this,1,null);
                    }
                    public Object invoke(Object composer,Object changed) {
                        invoke((androidx.compose.runtime.Composer)composer,0);
                        return null;
                    }
                    public void invoke(androidx.compose.runtime.Composer c,int changed) {
                        if (!c.getSkipping()) {
                            androidx.compose.material3.TextKt.Text("Quantity",c,0);
                            androidx.compose.material3.TextKt.Text(String.valueOf(Counter.initial+7),c,0);
                        }
                    }
                }''',
            'BitOps': """package demo;
                public class BitOps extends android.app.Activity {
                    static int x=-48, n=35;
                    static long y=-48, m=67;
                    static int shift(int a,int b) { return a>>b; }
                    protected void onCreate(android.os.Bundle b) {
                        android.widget.TextView view = new android.widget.TextView(this);
                        view.setText(String.valueOf(shift(x,n)) + ":" + (x>>>n) + ":" +
                            ((x^n)&(x|n)) + ":" + ((int)(y>>m)) + ":" + ((int)((y>>>m)&255)));
                        setContentView(view);
                    }
                }""",
            'Native': '''package demo;
                public class Native extends android.app.Activity {
                    private static native int getNumber();
                    protected void onCreate(android.os.Bundle state) { getNumber(); }
                }''',
        }
        with TemporaryDirectory() as folder:
            root=Path(folder)
            for name,text in sources.items():
                (root/(name+'.java')).write_text(text)
            subprocess.run(['javac','-encoding','UTF-8','--release','8','-Xlint:-options','-classpath',jar,'-d',folder,
                            *[str(p) for p in root.glob('*.java')]],check=True)
            cls.images={}
            for name in ('Main','Counter','Native','Arithmetic','LabelScreen','BitOps'):
                subprocess.run(['d8','--min-api','24','--lib',jar,'--classpath',folder,
                                '--output',folder,str(root/'demo'/(name+'.class'))],check=True)
                cls.images[name]=(root/'classes.dex').read_bytes()

    def test_secondary_activity_and_primary_listener(self):
        program = open_native(apk(self.images['Counter'],self.images['Main'])).program
        self.assertEqual(program.entry_name,'demo.Main')
        self.assertEqual(program.root.identifier,'Counter 🚀')
        self.assertEqual((program.root.kind,program.root.text),('Button','4'))
        program.click(program.root)
        self.assertEqual(program.root.text,'5')

    def test_primary_activity_and_secondary_listener(self):
        program = open_native(apk(self.images['Main'],self.images['Counter'])).program
        program.click(program.root)
        program.click(program.root)
        self.assertEqual(program.root.text,'6')

    def test_multidex_intent_relaunch(self):
        sim = open_native(apk(self.images['Main'],self.images['Counter']))
        sim.program.click(sim.program.root)
        self.assertEqual(sim.program.root.text,'5')
        result = sim.run(dict(type='intent',extras={}))
        self.assertTrue(result['ok'],result)
        self.assertEqual(sim.program.root.text,'4')

    def test_bitwise_and_shift_distances(self):
        sim = open_native(apk(self.images['BitOps']))
        labels = [node['label'] for node in sim.observe()['tree']]
        self.assertIn('-6:536870906:-13:-6:250',labels)

    def test_duplicate_class(self):
        with self.assertRaisesRegex(ValueError,'Duplicate DEX class'):
            open_native(apk(self.images['Main'],self.images['Main']))

    def test_compose_body(self):
        sim = open_native(apk(self.images['LabelScreen'],self.images['Counter']))
        labels = [node['label'] for node in sim.observe()['tree'] if node['role']=='Text']
        self.assertEqual(labels,['LabelScreen','Quantity','11'])

    def test_arm64_jni_arithmetic_and_string_callbacks(self):
        if not which('clang'):
            self.skipTest('Requires clang')
        linker = [which('ld.lld')]
        if not linker[0] and which('rustc'):
            sysroot = subprocess.check_output(['rustc','--print','sysroot'],text=True).strip()
            tools = list(Path(sysroot).glob('lib/rustlib/*/bin/rust-lld'))
            if tools:
                linker = [str(tools[0]),'-flavor','gnu']
        if not linker[0]:
            self.skipTest('Requires ld.lld or rust-lld')
        with TemporaryDirectory() as folder:
            # JNI's four modified UTF-8 callbacks occupy JNIEnv slots 167 to 170.
            source = '''
            typedef const struct Functions *JNIEnv;
            typedef void *jstring;
            struct Functions {
                void *unused[167];
                jstring (*NewStringUTF)(JNIEnv *,const char *);
                int (*GetStringUTFLength)(JNIEnv *,jstring);
                const char *(*GetStringUTFChars)(JNIEnv *,jstring,unsigned char *);
                void (*ReleaseStringUTFChars)(JNIEnv *,jstring,const char *);
            };
            int Java_demo_Arithmetic_mix__II(JNIEnv *env,void *cls,int a,int b) { return a*b+7; }
            jstring Java_demo_Arithmetic_title(JNIEnv *env,void *cls,jstring s) {
                if ((*env)->GetStringUTFLength(env,s)!=13) return s;
                const char *p = (*env)->GetStringUTFChars(env,s,0);
                jstring label = (*env)->NewStringUTF(env,p+1);
                (*env)->ReleaseStringUTFChars(env,s,p);
                return label;
            }
            '''
            subprocess.run(['clang','--target=aarch64-linux-android24','-ffreestanding','-fPIC','-O2',
                            '-x','c','-c','-','-o','math.o'],cwd=folder,input=source,text=True,check=True)
            subprocess.run([*linker,'-shared','math.o','-o','math.so'],cwd=folder,check=True)
            library = (Path(folder)/'math.so').read_bytes()
        sim = open_native(apk(self.images['Arithmetic'],library=library))
        self.assertEqual(sim.program.root.text,'-70')
        self.assertEqual(sim.program.root.identifier,'Score 🚀')

    def test_missing_library_is_not_resolved_on_the_host(self):
        with self.assertRaisesRegex(ValueError,'Missing APK arm64-v8a library math_guest'):
            open_native(apk(self.images['Arithmetic']))

    def test_reject_non_elf_library(self):
        with self.assertRaisesRegex(ValueError,'JNI requires an Android AArch64'):
            open_native(apk(self.images['Arithmetic'],library=b'bad library'))

    def test_native_method_declined(self):
        with self.assertRaisesRegex(ValueError,'JNI.*getNumber'):
            open_native(apk(self.images['Native']))


if __name__=='__main__':
    unittest.main()
