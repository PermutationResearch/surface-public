"""Content on a phone: ContentResolver calls reach the app's own ContentProvider, and cursor adapters list rows."""
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.android_lists import item_id, rows
from surface_app.builds import open_native
from surface_app.native import Widget

TIMESCALE = ROOT/'var/compat-lab/apks/org.tengel.timescale_14.apk'
QUERY = ('Landroid/content/ContentResolver;','query','Landroid/database/Cursor;',
         ('Landroid/net/Uri;','[Ljava/lang/String;','Ljava/lang/String;','[Ljava/lang/String;','Ljava/lang/String;'))
COUNT = ('Landroid/database/Cursor;','getCount','I',())
SIMPLE = 'Landroid/widget/SimpleCursorAdapter;'
SIMPLE_INIT = (SIMPLE,'<init>','V',('Landroid/content/Context;','I','Landroid/database/Cursor;','[Ljava/lang/String;','[I','I'))
SIMPLE_LIST_ITEM_1,TEXT1 = 0x01090003,0x01020014


class OwnProvider(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not TIMESCALE.is_file():
            raise unittest.SkipTest('Missing local APK '+TIMESCALE.name)
        cls.vm = open_native(TIMESCALE.read_bytes()).program

    def suggestions(self,term):
        uri = Widget('Uri','content://org.tengel.timescale.search/search_suggest_query/'+term)
        cursor = self.vm.invoke(QUERY,[Widget('ContentResolver'),uri,0,0,0,0],0,virtual=True)
        return cursor,self.vm.invoke(COUNT,[cursor],0,virtual=True)

    def test_search_suggestions_come_from_the_apps_provider(self):
        # The app fills its provider with bulkInsert at startup; its query answers from that data.
        cursor,count = self.suggestions('jura')
        self.assertEqual(count,4)
        self.assertEqual(cursor.fields['columns'],['_id','suggest_text_1','suggest_intent_data'])
        self.assertIn('Jurassic',[row[1] for row in cursor.fields['rows']])

    def test_no_match_is_an_empty_cursor(self):
        self.assertEqual(self.suggestions('zzzz')[1],0)

    def test_other_authorities_have_no_provider(self):
        uri = Widget('Uri','content://com.example.elsewhere/items')
        cursor = self.vm.invoke(QUERY,[Widget('ContentResolver'),uri,0,0,0,0],0,virtual=True)
        self.assertEqual(self.vm.invoke(COUNT,[cursor],0,virtual=True),0)


class CursorAdapters(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not TIMESCALE.is_file():
            raise unittest.SkipTest('Missing local APK '+TIMESCALE.name)
        cls.vm = open_native(TIMESCALE.read_bytes()).program  # Any app: the adapter is the platform's own.

    def test_simple_cursor_adapter_lists_a_column(self):
        cursor = Widget('SqlCursor',fields={'rows':[(7,'Jurassic'),(9,'Triassic')],'columns':['_id','name'],'pos':-1})
        adapter = Widget(SIMPLE)
        self.vm.invoke(SIMPLE_INIT,[adapter,self.vm.activity,SIMPLE_LIST_ITEM_1,cursor,['name'],[TEXT1],0],0)
        listed = rows(self.vm,Widget('ListView',fields={'adapter':adapter}))
        self.assertEqual([row.text for row in listed],['Jurassic','Triassic'])
        self.assertEqual(item_id(self.vm,adapter,1,0),9,'row ids come from the _id column')

    def test_swapped_out_cursor_lists_nothing(self):
        cursor = Widget('SqlCursor',fields={'rows':[(1,'x')],'columns':['_id','name'],'pos':-1})
        adapter = Widget(SIMPLE)
        self.vm.invoke(SIMPLE_INIT,[adapter,self.vm.activity,SIMPLE_LIST_ITEM_1,cursor,['name'],[TEXT1],0],0)
        old = self.vm.invoke((SIMPLE,'swapCursor','Landroid/database/Cursor;',('Landroid/database/Cursor;',)),[adapter,0],0)
        self.assertIs(old,cursor)
        self.assertEqual(rows(self.vm,Widget('ListView',fields={'adapter':adapter})),[])


if __name__=='__main__':
    unittest.main()
