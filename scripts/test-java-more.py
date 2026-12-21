"""Java library calls added for the wider compatibility corpus, through the public dispatcher."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.dalvik import GuestException
from surface_app.java import invoke
from surface_app.native import Widget

FILE = 'Ljava/io/File;'
BUILDER = 'Ljava/lang/StringBuilder;'
LIST = 'Ljava/util/ArrayList;'
FORMAT = 'Ljava/text/SimpleDateFormat;'


def new(kind,*args):
    item = Widget(kind)
    invoke(kind,'<init>',[item,*args])
    return item


class JavaLibrary(unittest.TestCase):
    def test_file_keeps_its_path(self):
        parent = new(FILE,'/data/user/0/app/files')
        child = new(FILE,parent,'notes.txt')
        self.assertEqual(invoke(FILE,'getPath',[child]),'/data/user/0/app/files/notes.txt')
        self.assertEqual(invoke(FILE,'getName',[child]),'notes.txt')
        self.assertEqual(invoke(FILE,'getParent',[child]),'/data/user/0/app/files')
        self.assertEqual(invoke(FILE,'isAbsolute',[child]),1)
        self.assertEqual(invoke(FILE,'exists',[child]),0,'session storage holds no host files')

    def test_file_writes_fail_as_guest_io_errors(self):
        with self.assertRaises(GuestException) as caught:
            invoke(FILE,'createNewFile',[new(FILE,'/sdcard/x')])
        self.assertEqual(caught.exception.value.kind,'Ljava/io/IOException;')

    def test_string_builder_edits(self):
        text = Widget(BUILDER,'hello world')
        invoke(BUILDER,'setLength',[text,5])
        invoke(BUILDER,'insert',[text,0,'>> '])
        invoke(BUILDER,'deleteCharAt',[text,0])
        self.assertEqual(invoke(BUILDER,'substring',[text,0]),'> hello')
        invoke(BUILDER,'reverse',[text])
        self.assertEqual(invoke(BUILDER,'substring',[text,0]),'olleh >')

    def test_list_ends(self):
        items = new(LIST)
        for value in ('a','b','c'):
            invoke(LIST,'add',[items,value])
        self.assertEqual(invoke('Ljava/util/List;','removeFirst',[items]),'a')
        self.assertEqual(invoke('Ljava/util/List;','getLast',[items]),'c')
        self.assertEqual(invoke(LIST,'size',[items]),2)
        invoke(LIST,'clear',[items])
        with self.assertRaises(GuestException):
            invoke('Ljava/util/List;','removeLast',[items])

    def test_map_entries_survive_a_list_copy(self):
        # An entry carries a 'value' field of its own and must not be unwrapped to it.
        table = new('Ljava/util/HashMap;')
        invoke('Ljava/util/Map;','put',[table,'k','v'])
        entries = invoke('Ljava/util/Map;','entrySet',[table])
        copy = new(LIST,entries)
        entry = invoke(LIST,'get',[copy,0])
        self.assertEqual(invoke('Ljava/util/Map$Entry;','getKey',[entry]),'k')
        self.assertEqual(invoke('Ljava/util/Map$Entry;','getValue',[entry]),'v')

    def test_date_patterns(self):
        moment = new('Ljava/util/Date;',1706659200000)  # 2024-01-31 00:00 UTC
        for pattern,expected in (("yyyy-MM-dd'T'HH:mm:ss",'2024-01-31T00:00:00'),('EEE, MMM dd yyyy','Wed, Jan 31 2024'),
                                 ("HH 'o''clock' mm","00 o'clock 00"),("dd ''yy","31 '24")):
            with self.subTest(pattern=pattern):
                self.assertEqual(invoke(FORMAT,'format',[new(FORMAT,pattern),moment]),expected)

    def test_string_format(self):
        cases = (('%d items, %5.2f%%','  3',[3,12.345],'3 items, 12.35%'),('%-4s|%04d|%,d',None,['a',7,1234567],'a   |0007|1,234,567'),
                 ('%x %X %08.3f %2$s',None,[255,'b',3.14159],None),('%s%n',None,['line'],'line\n'))
        for fmt,_,values,expected in cases:
            with self.subTest(fmt=fmt):
                if expected is not None:
                    self.assertEqual(invoke('Ljava/lang/String;','format',[fmt,values]),expected)
        with self.assertRaises(GuestException) as caught:
            invoke('Ljava/lang/String;','format',['%s %s',['one']])
        self.assertEqual(caught.exception.value.kind,'Ljava/util/MissingFormatArgumentException;')

    def test_socket_is_a_guest_network_error(self):
        socket = new('Ljava/net/Socket;')  # An unconnected socket can be created.
        with self.assertRaises(GuestException) as caught:
            invoke(socket.kind,'connect',[socket,Widget('Ljava/net/InetSocketAddress;')])
        self.assertIn(caught.exception.value.kind,('Ljava/io/IOException;','Ljava/net/SocketException;'))
        with self.assertRaises(GuestException):
            new('Ljava/net/Socket;','example.org',80)

    def test_blocking_queue_behaves_as_a_queue(self):
        queue = new('Ljava/util/concurrent/LinkedBlockingQueue;')
        for value in ('a','b'):
            invoke(queue.kind,'put',[queue,value])
        self.assertEqual(invoke(queue.kind,'take',[queue]),'a')
        self.assertEqual(invoke(queue.kind,'size',[queue]),1)

    def test_unsupported_date_patterns_are_refused(self):
        for pattern in ('QQQ yyyy',"yyyy 'open"):
            with self.subTest(pattern=pattern), self.assertRaises(ValueError):
                new(FORMAT,pattern)


    def test_integer_parsing_follows_java(self):
        self.assertEqual(invoke('Ljava/lang/Integer;','parseInt',['cf',16]),207)
        self.assertEqual(invoke('Ljava/lang/Long;','parseLong',['-9223372036854775808']),-(1<<63))
        self.assertEqual(invoke('Ljava/lang/Integer;','valueOf',['+42']),42)
        self.assertEqual(invoke('Ljava/lang/Integer;','decode',['0x1F']),31)
        for text in (' 1','1_0','2147483648','','0x1f'):
            with self.subTest(text=text),self.assertRaisesRegex(GuestException,'NumberFormatException'):
                invoke('Ljava/lang/Integer;','parseInt',[text])

    def test_list_remove_out_of_range_is_a_guest_exception(self):
        items = new(LIST)
        with self.assertRaisesRegex(GuestException,'IndexOutOfBounds'):
            invoke(LIST,'remove',[items,0])


    def test_seeded_random_matches_java(self):
        # Reference values from java.util.Random on the JVM.
        self.assertEqual(invoke('Ljava/util/Random;','nextInt',[new('Ljava/util/Random;',42)]),-1170105035)
        self.assertEqual(invoke('Ljava/util/Random;','nextLong',[new('Ljava/util/Random;',42)]),-5025562857975149833)
        self.assertEqual(invoke('Ljava/util/Random;','nextDouble',[new('Ljava/util/Random;',0)]),0.730967787376657)
        with self.assertRaisesRegex(GuestException,'IllegalArgumentException'):
            invoke('Ljava/util/Random;','nextInt',[new('Ljava/util/Random;',1),0])

    def test_secure_random_ignores_seed(self):
        first,second = new('Ljava/security/SecureRandom;'),new('Ljava/security/SecureRandom;')
        for item in (first,second):
            invoke('Ljava/security/SecureRandom;','setSeed',[item,7])
        draws = [[invoke('Ljava/security/SecureRandom;','nextLong',[item]) for _ in range(4)] for item in (first,second)]
        self.assertNotEqual(draws[0],draws[1])

    def test_message_format(self):
        fmt = lambda pattern,*values: invoke('Ljava/text/MessageFormat;','format',[pattern,list(values)])
        self.assertEqual(fmt("{0} of {1}",3,'x'),'3 of x')
        self.assertEqual(fmt("It''s '{0}' {0}",1234567),"It's {0} 1,234,567")
        self.assertEqual(fmt('{0}',1234.56789),'1,234.568')
        self.assertEqual(fmt('{0,number,integer}',2.5),'2')
        self.assertEqual(fmt('{2}',1),'{2}')
        with self.assertRaises(ValueError):
            fmt('{0,date}',1)

    def test_inet_address_is_offline(self):
        address = invoke('Ljava/net/InetAddress;','getByName',['10.1.2.3'])
        self.assertEqual(invoke('Ljava/net/InetAddress;','getHostAddress',[address]),'10.1.2.3')
        self.assertEqual(invoke('Ljava/net/InetAddress;','getAddress',[address]),[10,1,2,3])
        with self.assertRaisesRegex(GuestException,'UnknownHostException'):
            invoke('Ljava/net/InetAddress;','getByName',['example.com'])


    def test_calendar_set_is_lenient(self):
        calendar = new('Ljava/util/Calendar;',2026,0,31)
        invoke('Ljava/util/Calendar;','set',[calendar,2,1])            # February 31st
        self.assertEqual(invoke('Ljava/util/Calendar;','get',[calendar,5]),3)
        self.assertEqual(invoke('Ljava/util/Calendar;','get',[calendar,2]),2)  # March
        invoke('Ljava/util/Calendar;','set',[calendar,2026,11,21,13,5])
        invoke('Ljava/util/Calendar;','set',[calendar,5,0])             # day 0 is the previous month's last
        self.assertEqual([invoke('Ljava/util/Calendar;','get',[calendar,f]) for f in (2,5,11,12)],[10,30,13,5])

    def test_week_numbers_follow_calendar_rules(self):
        def week(year,month,day,first=None,minimal=None):
            calendar = new('Ljava/util/Calendar;',year,month-1,day)
            if first:
                invoke('Ljava/util/Calendar;','setFirstDayOfWeek',[calendar,first])
                invoke('Ljava/util/Calendar;','setMinimalDaysInFirstWeek',[calendar,minimal])
            return invoke('Ljava/util/Calendar;','get',[calendar,3])
        # US weeks start on Sunday; ISO weeks on Monday with four days in week 1.
        self.assertEqual([week(2023,1,1),week(2023,12,31),week(2026,12,21)],[1,1,52])
        self.assertEqual([week(2023,1,1,2,4),week(2027,1,1,2,4),week(2021,1,1,2,4)],[52,53,53])
        calendar = new('Ljava/util/Calendar;',2024,1,10)
        self.assertEqual(invoke('Ljava/util/Calendar;','getActualMaximum',[calendar,5]),29)
        self.assertEqual(invoke('Ljava/util/Calendar;','getActualMaximum',[calendar,6]),366)

    def test_date_format_symbols(self):
        symbols = invoke('Ljava/text/DateFormatSymbols;','getInstance',[])
        self.assertEqual(invoke('Ljava/text/DateFormatSymbols;','getWeekdays',[symbols])[1],'Sunday')
        self.assertEqual(invoke('Ljava/text/DateFormatSymbols;','getShortMonths',[symbols])[11],'Dec')

    def test_seeded_shuffle_is_repeatable(self):
        def shuffled(seed):
            items = new(LIST)
            for i in range(10):
                invoke(LIST,'add',[items,i])
            invoke('Ljava/util/Collections;','shuffle',[items,new('Ljava/util/Random;',seed)])
            return [invoke(LIST,'get',[items,i]) for i in range(10)]
        self.assertEqual(shuffled(7),shuffled(7))
        self.assertEqual(sorted(shuffled(7)),list(range(10)))
        self.assertNotEqual(shuffled(7),list(range(10)))


if __name__=='__main__':
    unittest.main()
