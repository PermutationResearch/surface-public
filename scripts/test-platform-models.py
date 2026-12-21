"""Platform library models added for the compatibility corpus, through their public dispatchers."""
from pathlib import Path
from types import SimpleNamespace
import sys
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app import android_animation, android_icu, android_sqlite, java_dom, java_priority
from surface_app.android_more import local_date
from surface_app.dalvik import GuestException
from surface_app.java import invoke
from surface_app.java_dates import date_time_formatter
from surface_app.native import BoxedZero, Widget

LOCAL_DATE = 'Ljava/time/LocalDate;'
DAY = 'Ljava/time/DayOfWeek;'
DAY_MS = 86400000
DEC_21_2026 = 1797811200000  # 2026-12-21T00:00Z, a Monday.


def guest():
    """The interpreter state the models read: no guest classes, an empty job queue and the guest clock."""
    return SimpleNamespace(code={},parents={},pending=[],clock=0,read=None)


def new(kind,*args):
    item = Widget(kind)
    invoke(kind,'<init>',[item,*args])
    return item


class Boxing(unittest.TestCase):
    def test_boxed_zero_is_a_reference_equal_to_zero(self):
        boxed = invoke('Ljava/lang/Integer;','valueOf',[0])
        self.assertIsInstance(boxed,BoxedZero,'a boxed 0 must differ from the null register value')
        self.assertEqual(boxed,0)
        plain = invoke('Ljava/lang/Integer;','intValue',[boxed])
        self.assertIs(type(plain),int,'unboxing gives a plain int')

    def test_boxed_non_zero_stays_a_number(self):
        self.assertIs(type(invoke('Ljava/lang/Integer;','valueOf',[7])),int)


class Arithmetic(unittest.TestCase):
    def test_math_follows_ieee_where_python_raises(self):
        inf,math_ = float('inf'),'Ljava/lang/Math;'
        def call(name,*values):
            wide = [slot for value in values for slot in (value,0)]  # Doubles take two argument slots.
            return invoke(math_,name,wide)
        self.assertEqual(call('floor',inf),inf)
        self.assertEqual(str(call('ceil',-0.5)),'-0.0')
        self.assertEqual(call('log',0.0),-inf)
        self.assertNotEqual(call('sqrt',-4.0),call('sqrt',-4.0),'NaN')
        self.assertEqual(call('exp',1000.0),inf)
        self.assertEqual(call('pow',0.0,-1.0),inf)
        self.assertEqual(call('pow',-10.0,401.0),-inf)
        self.assertEqual(call('floor',2.7),2.0)


class Containers(unittest.TestCase):
    def test_array_list_copies_a_key_set(self):
        source = Widget('Ljava/util/HashMap;')
        invoke('Ljava/util/HashMap;','<init>',[source])
        for key in ('north','south'):
            invoke('Ljava/util/Map;','put',[source,key,1])
        keys = invoke('Ljava/util/Map;','keySet',[source])
        copy = Widget('Ljava/util/ArrayList;')
        invoke('Ljava/util/ArrayList;','<init>',[copy,keys])
        self.assertEqual(invoke('Ljava/util/List;','size',[copy]),2)
        self.assertEqual(invoke('Ljava/util/List;','get',[copy,1]),'south')

    def test_deque_interface_reaches_the_array_deque(self):
        stack = Widget('Ljava/util/ArrayDeque;')
        invoke('Ljava/util/ArrayDeque;','<init>',[stack])
        invoke('Ljava/util/Deque;','push',[stack,'a'])
        invoke('Ljava/util/Deque;','push',[stack,'b'])
        self.assertEqual(invoke('Ljava/util/Deque;','pop',[stack]),'b','last in, first out')

    def test_sequenced_list_calls(self):
        items = Widget('Ljava/util/ArrayList;')
        invoke('Ljava/util/ArrayList;','<init>',[items])
        invoke('Ljava/util/List;','addLast',[items,'b'])
        invoke('Ljava/util/List;','addFirst',[items,'a'])
        self.assertEqual(invoke('Ljava/util/List;','getLast',[items]),'b')
        self.assertEqual(invoke('Ljava/util/List;','removeFirst',[items]),'a')
        self.assertEqual(invoke('Ljava/util/List;','size',[items]),1)

    def test_logging_level_values(self):
        self.assertEqual(invoke('Ljava/util/logging/Level;','intValue',['FINE']),500)
        self.assertEqual(invoke('Ljava/util/logging/Logger;','isLoggable',[Widget('Ljava/util/logging/Logger;'),'FINE']),0)
        self.assertEqual(invoke('Ljava/util/logging/Logger;','isLoggable',[Widget('Ljava/util/logging/Logger;'),'WARNING']),1)


class Unsafe(unittest.TestCase):
    STATE = ('Lapp/Job;','_state','Ljava/lang/Object;')
    OBJECT,LONG = 'Ljava/lang/Object;','J'

    def call(self,name,params,*values):
        from surface_app.android_more import UNSAFE, unsafe
        return unsafe(self.vm,(UNSAFE,name,'V',params),[self.handle,*values])

    def setUp(self):
        from surface_app.android_more import UNSAFE, unsafe
        self.vm = SimpleNamespace(application=Widget('Application'))
        self.handle = unsafe(self.vm,(UNSAFE,'getUnsafe',UNSAFE,()),[])
        field = Widget('Ljava/lang/reflect/Field;','_state',fields={'cls':'Lapp/Job;','fname':'_state'})
        self.offset = self.call('objectFieldOffset',('Ljava/lang/reflect/Field;',),field)
        self.job = Widget('Lapp/Job;',fields={self.STATE:'idle'})

    def test_offsets_name_fields(self):
        field = Widget('Ljava/lang/reflect/Field;','_state',fields={'cls':'Lapp/Job;','fname':'_state'})
        self.assertEqual(self.call('objectFieldOffset',('Ljava/lang/reflect/Field;',),field),self.offset,'one field, one offset')
        self.assertEqual(self.call('getObjectVolatile',(self.OBJECT,self.LONG),self.job,self.offset,0),'idle')

    def test_compare_and_swap(self):
        cas = (self.OBJECT,self.LONG,self.OBJECT,self.OBJECT)
        self.assertEqual(self.call('compareAndSwapObject',cas,self.job,self.offset,0,'busy','done'),0)
        self.assertEqual(self.job.fields[self.STATE],'idle','a failed swap writes nothing')
        self.assertEqual(self.call('compareAndSwapObject',cas,self.job,self.offset,0,'idle','done'),1)
        self.assertEqual(self.job.fields[self.STATE],'done')

    def test_array_elements(self):
        base = self.call('arrayBaseOffset',('Ljava/lang/Class;',),'[Ljava/lang/Object;')
        scale = self.call('arrayIndexScale',('Ljava/lang/Class;',),'[Ljava/lang/Object;')
        cells = ['a','b','c']
        self.call('putObjectVolatile',(self.OBJECT,self.LONG,self.OBJECT),cells,base+2*scale,0,'z')
        self.assertEqual(cells,['a','b','z'])
        with self.assertRaises(GuestException):
            self.call('getObjectVolatile',(self.OBJECT,self.LONG),cells,base+3*scale,0)


class Strings(unittest.TestCase):
    def test_string_joiner(self):
        joiner = new('Ljava/util/StringJoiner;',', ','[',']')
        invoke('Ljava/util/StringJoiner;','setEmptyValue',[joiner,'EMPTY'])
        self.assertEqual(invoke('Ljava/util/StringJoiner;','toString',[joiner]),'EMPTY')
        for part in ('a',0,'c'):
            invoke('Ljava/util/StringJoiner;','add',[joiner,part])
        self.assertEqual(invoke('Ljava/util/StringJoiner;','toString',[joiner]),'[a, null, c]')

    def test_string_formatted(self):
        self.assertEqual(invoke('Ljava/lang/String;','formatted',['%s=%d',['n',3]]),'n=3')

    def test_object_hash_code_of_a_string_is_the_string_hash(self):
        self.assertEqual(invoke('Ljava/lang/Object;','hashCode',['abc']),96354)

    def test_identity_hash_is_stable_and_distinct(self):
        a,b = Widget('LA;'),Widget('LA;')
        first = invoke('Ljava/lang/System;','identityHashCode',[a])
        self.assertEqual(invoke('Ljava/lang/System;','identityHashCode',[a]),first)
        self.assertNotEqual(invoke('Ljava/lang/System;','identityHashCode',[b]),first)
        self.assertEqual(invoke('Ljava/lang/System;','identityHashCode',[0]),0)


class Collections(unittest.TestCase):
    def test_map_entry_set_value_writes_through(self):
        table = new('Ljava/util/HashMap;')
        invoke('Ljava/util/Map;','put',[table,'k','old'])
        entry = invoke('Ljava/util/Map;','entrySet',[table]).children[0]
        self.assertEqual(invoke('Ljava/util/Map$Entry;','setValue',[entry,'new']),'old')
        self.assertEqual(invoke('Ljava/util/Map;','get',[table,'k']),'new')

    def test_priority_queue_polls_in_natural_order(self):
        vm = guest()
        queue = Widget('Ljava/util/PriorityQueue;')
        java_priority.invoke(vm,queue.kind,'<init>',[queue],0)
        for value in (5,1,4,2,3):
            java_priority.invoke(vm,queue.kind,'offer',[queue,value],0)
        java_priority.invoke(vm,queue.kind,'remove',[queue,4],0)
        polled = [java_priority.invoke(vm,queue.kind,'poll',[queue],0) for _ in range(4)]
        self.assertEqual(polled,[1,2,3,5])
        self.assertEqual(java_priority.invoke(vm,queue.kind,'poll',[queue],0),0,'an empty queue polls null')
        with self.assertRaises(GuestException) as caught:
            java_priority.invoke(vm,queue.kind,'element',[queue],0)
        self.assertEqual(caught.exception.value.kind,'Ljava/util/NoSuchElementException;')

    def test_priority_queue_refuses_null(self):
        vm = guest()
        queue = Widget('Ljava/util/PriorityQueue;')
        java_priority.invoke(vm,queue.kind,'<init>',[queue],0)
        with self.assertRaises(GuestException):
            java_priority.invoke(vm,queue.kind,'add',[queue,0],0)
        java_priority.invoke(vm,queue.kind,'add',[queue,invoke('Ljava/lang/Integer;','valueOf',[0])],0)
        self.assertEqual(java_priority.invoke(vm,queue.kind,'size',[queue],0),1,'a boxed 0 is an element')


class Dates(unittest.TestCase):
    def test_localized_date_styles(self):
        day = local_date(LOCAL_DATE,None,'of',[2026,12,21])
        for style,text in (('SHORT','12/21/26'),('MEDIUM','Dec 21, 2026'),('FULL','Monday, December 21, 2026')):
            formatter = date_time_formatter('ofLocalizedDate',[style])
            self.assertEqual(local_date(LOCAL_DATE,day,'format',[day,formatter]),text)

    def test_local_date_max_compares_by_epoch_day(self):
        self.assertEqual(local_date(LOCAL_DATE,'MAX','toEpochDay',['MAX']),365241780471)
        day = local_date(LOCAL_DATE,None,'of',[2026,12,21])
        self.assertEqual(local_date(LOCAL_DATE,'MAX','isAfter',['MAX',day]),1)
        self.assertEqual(local_date(LOCAL_DATE,day,'isBefore',[day,'MAX']),1)

    def test_day_of_week_names_and_arithmetic(self):
        monday = invoke(DAY,'of',[1])
        self.assertEqual(invoke(DAY,'getDisplayName',[monday,'FULL','US']),'Monday')
        self.assertEqual(invoke(DAY,'getDisplayName',[monday,'SHORT_STANDALONE','US']),'Mon')
        self.assertEqual(invoke(DAY,'getValue',[invoke(DAY,'minus',[monday,1])]),7)
        with self.assertRaises(GuestException):
            invoke(DAY,'of',[8])

    def test_week_fields_follow_the_locale(self):
        weeks = 'Ljava/time/temporal/WeekFields;'
        us,germany = invoke(weeks,'of',['US']),invoke(weeks,'of',['GERMANY'])
        self.assertEqual(invoke(weeks,'getFirstDayOfWeek',[us]).text,'SUNDAY')
        self.assertEqual(invoke(weeks,'getMinimalDaysInFirstWeek',[us]),1)
        self.assertEqual(invoke(weeks,'getFirstDayOfWeek',[germany]).text,'MONDAY')
        self.assertEqual(invoke(weeks,'getMinimalDaysInFirstWeek',[germany]),4)

    def test_date_interval_format(self):
        cases = (('MMMd',DEC_21_2026,DEC_21_2026,'Dec 21'),
                 ('MMMd',DEC_21_2026,DEC_21_2026+4*DAY_MS,'Dec 21 \u2013 25'),
                 ('MMMd',DEC_21_2026,DEC_21_2026+13*DAY_MS,'Dec 21, 2026 \u2013 Jan 3, 2027'),
                 ('yMMMd',DEC_21_2026,DEC_21_2026+4*DAY_MS,'Dec 21 \u2013 25, 2026'),
                 ('hm',DEC_21_2026+9*3600000,DEC_21_2026+15*3600000,'9:00 AM \u2013 3:00 PM'))
        for skeleton,start,end,text in cases:
            self.assertEqual(android_icu.format_interval(skeleton,start,end),text,skeleton)

    def test_date_interval_uses_the_formatters_zone(self):
        zone = android_icu.invoke(None,android_icu.ZONE,'getTimeZone',['America/New_York'])
        formatter = android_icu.invoke(None,android_icu.FORMAT,'getInstance',['MMMd',zone])
        interval = Widget(android_icu.INTERVAL)
        android_icu.invoke(None,android_icu.INTERVAL,'<init>',[interval,DEC_21_2026,0,DEC_21_2026,0])
        self.assertEqual(android_icu.invoke(None,android_icu.FORMAT,'format',[formatter,interval]),'Dec 20',
                         'midnight UTC is the evening before in New York')

    def test_unknown_interval_skeleton_is_refused(self):
        with self.assertRaises(ValueError):
            android_icu.invoke(None,android_icu.FORMAT,'getInstance',['GGGGG'])


class Documents(unittest.TestCase):
    def parse(self,data):
        builder = java_dom.invoke(None,java_dom.FACTORY,'newDocumentBuilder',[java_dom.invoke(None,java_dom.FACTORY,'newInstance',[])])
        stream = Widget('InputStream',fields={'data':data})
        return java_dom.invoke(None,java_dom.BUILDER,'parse',[builder,stream])

    def test_dom_navigation(self):
        document = self.parse(b'<root><row id="1">a</row><!-- note --><row id="2">b</row></root>')
        root = java_dom.invoke(None,'Lorg/w3c/dom/Document;','getDocumentElement',[document])
        rows = java_dom.invoke(None,'Lorg/w3c/dom/Element;','getElementsByTagName',[root,'row'])
        self.assertEqual(java_dom.invoke(None,java_dom.NODE_LIST,'getLength',[rows]),2)
        second = java_dom.invoke(None,java_dom.NODE_LIST,'item',[rows,1])
        self.assertEqual(java_dom.invoke(None,'Lorg/w3c/dom/Element;','getAttribute',[second,'id']),'2')
        self.assertEqual(java_dom.invoke(None,'Lorg/w3c/dom/Node;','getTextContent',[root]),'ab',
                         'comments are not text content')
        first = java_dom.invoke(None,'Lorg/w3c/dom/Node;','getFirstChild',[root])
        self.assertIs(java_dom.invoke(None,java_dom.NODE_LIST,'item',[rows,0]),first,'one guest object per node')
        comment = java_dom.invoke(None,'Lorg/w3c/dom/Node;','getNextSibling',[first])
        self.assertEqual(java_dom.invoke(None,'Lorg/w3c/dom/Node;','getNodeType',[comment]),8)

    def test_malformed_document_raises_sax_exception(self):
        with self.assertRaises(GuestException) as caught:
            self.parse(b'<root><unclosed></root>')
        self.assertEqual(caught.exception.value.kind,'Lorg/xml/sax/SAXParseException;')

    def test_document_type_declarations_are_refused(self):
        with self.assertRaises(ValueError):
            self.parse(b'<!DOCTYPE r [<!ENTITY e "x">]><r>&e;</r>')


class QueryBuilder(unittest.TestCase):
    def builder(self):
        query = Widget(android_sqlite.BUILDER)
        android_sqlite.query_builder(query,'setTables',[query,'items'])
        return query

    def test_base_where_and_selection(self):
        query = self.builder()
        android_sqlite.query_builder(query,'appendWhere',[query,'kind=1'])
        sql = android_sqlite.query_builder(query,'buildQuery',[query,['_id','name'],'price>?',0,0,'name',0])
        self.assertEqual(sql,'SELECT _id, name FROM items WHERE (kind=1) AND (price>?) ORDER BY name')

    def test_projection_map_and_strict_columns(self):
        query = self.builder()
        android_sqlite.query_builder(query,'setProjectionMap',[query,Widget('Ljava/util/HashMap;',fields={'title':'name AS title'})])
        sql = android_sqlite.query_builder(query,'buildQuery',[query,['title'],0,0,0,0,0])
        self.assertEqual(sql,'SELECT name AS title FROM items')
        android_sqlite.query_builder(query,'setStrict',[query,1])
        with self.assertRaises(GuestException):
            android_sqlite.query_builder(query,'buildQuery',[query,['secret'],0,0,0,0,0])


class MatrixCursors(unittest.TestCase):
    def test_rows_added_by_hand_read_as_a_cursor(self):
        matrix = Widget(android_sqlite.MATRIX)
        android_sqlite.invoke(None,android_sqlite.MATRIX,'<init>',[matrix,['_id','name']],0)
        android_sqlite.invoke(None,android_sqlite.MATRIX,'addRow',[matrix,[invoke('Ljava/lang/Integer;','valueOf',[0]),'zero']],0)
        builder = android_sqlite.invoke(None,android_sqlite.MATRIX,'newRow',[matrix],0)
        android_sqlite.invoke(None,android_sqlite.ROW_BUILDER,'add',[builder,1],0)
        android_sqlite.invoke(None,android_sqlite.ROW_BUILDER,'add',[builder,0],0)
        self.assertEqual(matrix.fields['rows'],[[0,'zero'],[1,None]],'a boxed 0 is a number; a plain 0 is null')
        android_sqlite.invoke(None,'Landroid/database/Cursor;','moveToFirst',[matrix],0)
        number = android_sqlite.invoke(None,'Landroid/database/Cursor;','getInt',[matrix,0],0)
        self.assertIs(type(number),int,'getInt returns a primitive, which a null test must read as 0')
        with self.assertRaises(GuestException):
            android_sqlite.invoke(None,android_sqlite.MATRIX,'addRow',[matrix,['too few']],0)


class Animations(unittest.TestCase):
    def test_animation_ends_after_its_duration(self):
        vm = guest()
        fade = android_animation.load(vm,0x010a0001)  # android.R.anim.fade_out
        view = Widget('TextView')
        android_animation.start(vm,view,fade,0)
        self.assertEqual(android_animation.invoke(vm,fade.kind,'hasStarted',[fade],0),1)
        (time,job,_), = vm.pending
        self.assertEqual(time,400)
        android_animation.finish(vm,job,0)
        self.assertEqual(android_animation.invoke(vm,fade.kind,'hasEnded',[fade],0),1)

    def test_restart_drops_the_earlier_end(self):
        vm = guest()
        fade = android_animation.load(vm,0x010a0000)
        view = Widget('TextView')
        android_animation.start(vm,view,fade,0)
        android_animation.start(vm,view,fade,0)
        first,second = (entry[1] for entry in vm.pending)
        android_animation.finish(vm,first,0)
        self.assertEqual(android_animation.invoke(vm,fade.kind,'hasEnded',[fade],0),0,'the first run was replaced')
        android_animation.finish(vm,second,0)
        self.assertEqual(android_animation.invoke(vm,fade.kind,'hasEnded',[fade],0),1)


if __name__=='__main__':
    unittest.main()
