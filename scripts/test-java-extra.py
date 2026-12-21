"""Public dispatch tests for Java objects in the DEX guest."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.java import invoke
from surface_app.native import Widget


class JavaDispatch(unittest.TestCase):
    def test_tree_map_order(self):
        tree = Widget('Ljava/util/TreeMap;')
        invoke(tree.kind,'<init>',[tree])
        for key in ('z','a'):
            invoke('Ljava/util/Map;','put',[tree,key,key.upper()])
        keys = invoke('Ljava/util/Map;','keySet',[tree])
        self.assertEqual(invoke('Ljava/util/Set;','toArray',[keys]),['a','z'])

    def test_class_package(self):
        p = invoke('Ljava/lang/Class;','getPackage',['La/b/Owner$Nested;'])
        self.assertEqual(invoke('Ljava/lang/Package;','getName',[p]),'a.b')

    def test_enum(self):
        x = Widget('LX;')
        invoke('Ljava/lang/Enum;','<init>',[x,'TEST',2])
        self.assertEqual(invoke('Ljava/lang/Enum;','name',[x]),'TEST')

    def test_float(self):
        self.assertEqual(invoke('Ljava/lang/Float;','parseFloat',['0.5']),0.5)

    def test_calendar_leap(self):
        owner = 'Ljava/util/Calendar;'
        c = invoke(owner,'getInstance',[])
        invoke(owner,'setTimeInMillis',[c,1706659200000])
        invoke(owner,'add',[c,2,1])
        d = invoke(owner,'getTime',[c])
        fmt = Widget('Ljava/text/SimpleDateFormat;')
        invoke(fmt.kind,'<init>',[fmt,'dd/MM/yyyy','US'])
        self.assertEqual(invoke(fmt.kind,'format',[fmt,d]),'29/02/2024')

    def test_tree_set_copy(self):
        s = Widget('Ljava/util/TreeSet;')
        source = Widget('Ljava/util/LinkedHashSet;')
        invoke(source.kind,'add',[source,'c'])
        invoke(source.kind,'add',[source,'a'])
        invoke(s.kind,'<init>',[s,source])
        self.assertEqual(invoke(s.kind,'toArray',[s]),['a','c'])

    def test_arrays_sort(self):
        seq = [2,1]
        invoke('Ljava/util/Arrays;','sort',[seq])
        self.assertEqual(seq,[1,2])

    def test_file_list(self):
        f = Widget('Ljava/io/File;')
        invoke(f.kind,'<init>',[f,'/'])
        self.assertEqual(invoke(f.kind,'listFiles',[f]),[])

    def test_disconnected_guest(self):
        from surface_app.dalvik import GuestException
        with self.assertRaisesRegex(GuestException,'IOException'):
            invoke('Ljava/net/Socket;','<init>',[Widget('Socket'),'example.invalid',123])

    def test_sdk_reflection(self):
        owner = 'Ljava/lang/Class;'
        cls = invoke(owner,'forName',['android.os.Build$VERSION'])
        field = invoke(owner,'getField',[cls,'SDK_INT'])
        self.assertEqual(invoke('Ljava/lang/reflect/Field;','get',[field,0]),28)

    def test_ordinal_difference(self):
        first,second = Widget('LType;'),Widget('LType;')
        for i,item in enumerate((first,second)):
            invoke('Ljava/lang/Enum;','<init>',[item,str(i),i])
        self.assertEqual(invoke('Ljava/lang/Enum;','compareTo',[first,second]),-1)

    def test_overlap(self):
        a = [1,2,3,4]
        invoke('Ljava/lang/System;','arraycopy',[a,0,a,1,3])
        self.assertEqual(a,[1,1,2,3])
        with self.assertRaises(ValueError):
            invoke('Ljava/lang/System;','arraycopy',[a,1,a,-1,1])
        self.assertEqual(a,[1,1,2,3])

    def test_set_add_all(self):
        s = Widget('Ljava/util/LinkedHashSet;')
        items = invoke('Ljava/util/Arrays;','asList',[[5,4,4]])
        for changed in (1,0):
            self.assertEqual(invoke('Ljava/util/Set;','addAll',[s,items]),changed)
        self.assertEqual(invoke('Ljava/util/Collection;','toArray',[s]),[5,4])

    def test_tree_iterates_in_order(self):
        s = Widget('Ljava/util/TreeSet;')
        invoke(s.kind,'<init>',[s])
        for i in [4,2,4]:
            invoke(s.kind,'add',[s,i])
        self.assertEqual(invoke('Ljava/util/Set;','toArray',[s]),[2,4])

    def test_reference_base_class(self):
        ref = Widget('Ljava/lang/ref/WeakReference;')
        invoke(ref.kind,'<init>',[ref,'target'])
        self.assertEqual(invoke('Ljava/lang/ref/Reference;','get',[ref]),'target')
        invoke('Ljava/lang/ref/Reference;','clear',[ref])
        self.assertEqual(invoke(ref.kind,'get',[ref]),0)

    def test_literal_suffix(self):
        def strip(s):
            return invoke('Ljava/lang/String;','replaceAll',[s,'/a/?$',''])
        self.assertEqual([strip(s) for s in ('x/a','x/a/','x/ab')],['x','x','x/ab'])

    def test_pattern_never_backtracks(self):
        # Hostile patterns run on the linear-time engine (scripts/test-java-regex.py); backreferences are refused.
        p = invoke('Ljava/util/regex/Pattern;','compile',['(a+)+$'])
        self.assertEqual(invoke(p.kind,'pattern',[p]),'(a+)+$')
        m = invoke(p.kind,'matcher',[p,'a'*1024+'b'])
        self.assertEqual(invoke(m.kind,'matches',[m]),0)
        # Java accepts a backreference at compile time; only matching it is refused.
        p = invoke('Ljava/util/regex/Pattern;','compile',[r'(a)\1'])
        m = invoke(p.kind,'matcher',[p,'aa'])
        with self.assertRaisesRegex(ValueError,'backtracking'):
            invoke(m.kind,'find',[m])

    def test_lock_depth(self):
        lock = Widget('Ljava/util/concurrent/locks/ReentrantLock;')
        invoke(lock.kind,'<init>',[lock])
        invoke(lock.kind,'lock',[lock])
        self.assertEqual(invoke(lock.kind,'tryLock',[lock]),1)
        invoke(lock.kind,'unlock',[lock])
        self.assertEqual(invoke(lock.kind,'getHoldCount',[lock]),1)

    def test_guest_processors(self):
        runtime = invoke('Ljava/lang/Runtime;','getRuntime',[])
        self.assertEqual(invoke(runtime.kind,'availableProcessors',[runtime]),1)
        with self.assertRaises(ValueError):
            invoke(runtime.kind,'exec',[runtime,'unavailable'])

    def test_timer_cancellation(self):
        timer = Widget('Ljava/util/Timer;')
        invoke(timer.kind,'<init>',[timer])
        invoke(timer.kind,'cancel',[timer])
        with self.assertRaisesRegex(ValueError,'cancelled'):
            invoke(timer.kind,'schedule',[timer,Widget('Task'),0])

    def test_java_character(self):
        c = invoke('Ljava/lang/Character;','valueOf',[46])
        self.assertEqual(invoke('Ljava/lang/Character;','charValue',[c]),46)
        self.assertEqual(invoke('Ljava/lang/Character;','digit',[ord('c'),16]),12)

    def test_close_reader(self):
        reader = Widget('Ljava/io/BufferedReader;')
        source = Widget('Reader',fields={'text':'first\nsecond'})
        invoke(reader.kind,'<init>',[reader,source])
        invoke('Ljava/io/Closeable;','close',[reader])
        with self.assertRaisesRegex(ValueError,'Closed'):
            invoke(reader.kind,'readLine',[reader])

    def test_single_item_sort(self):
        l = invoke('Ljava/util/List;','of',[2])
        invoke('Ljava/util/Collections;','sort',[l,Widget('Comparator')])
        self.assertEqual(invoke(l.kind,'indexOf',[l,2]),0)


if __name__=='__main__':
    unittest.main()
