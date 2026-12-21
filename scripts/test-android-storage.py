"""Session SQLite and org.json objects as guest code calls them."""
from pathlib import Path
import sys
import unittest
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app import android_json, android_sqlite
from surface_app.android_sqlite import DATABASE, VALUES
from surface_app.dalvik import GuestException
from surface_app.native import Widget


def database():
    conn,work = android_sqlite.connect()
    return Widget(DATABASE,fields={'conn':conn,'work':work})


def sql(db,name,*args):
    return android_sqlite.invoke(None,DATABASE,name,[db,*args],0)


def values(**row):
    item = Widget(VALUES)
    for key,value in row.items():
        android_sqlite.invoke(None,VALUES,'put',[item,key,value],0)
    return item


def cursor(item,name,*args):
    return android_sqlite.invoke(None,android_sqlite.CURSOR,name,[item,*args],0)


class SessionDatabase(unittest.TestCase):
    def setUp(self):
        self.db = database()
        self.addCleanup(self.db.fields["conn"].close)
        sql(self.db,'execSQL','CREATE TABLE notes(id INTEGER PRIMARY KEY, title TEXT, stars INTEGER)')

    def test_next_request_can_use_the_session_on_a_different_thread(self):
        sql(self.db,'insert','notes',0,values(title='saved',stars=1))
        with ThreadPoolExecutor(max_workers=1) as pool:
            result = pool.submit(sql,self.db,'rawQuery','SELECT title FROM notes',0).result()
        self.assertEqual(cursor(result,'moveToFirst'),1)
        self.assertEqual(cursor(result,'getString',0),'saved')

    def test_insert_then_query(self):
        self.assertEqual(sql(self.db,'insert','notes',0,values(title='first',stars=2)),1)
        self.assertEqual(sql(self.db,'insert','notes',0,values(title='second',stars=5)),2)
        rows = sql(self.db,'query','notes',['title','stars'],'stars>?',['3'],0,0,'title')
        self.assertEqual(cursor(rows,'getCount'),1)
        self.assertEqual(cursor(rows,'moveToFirst'),1)
        self.assertEqual(cursor(rows,'getString',cursor(rows,'getColumnIndex','title')),'second')
        self.assertEqual(cursor(rows,'getInt',1),5)
        self.assertEqual(cursor(rows,'moveToNext'),0,'cursor must stop after the last row')

    def test_update_and_delete_report_row_counts(self):
        sql(self.db,'insert','notes',0,values(title='a',stars=1))
        sql(self.db,'insert','notes',0,values(title='b',stars=1))
        self.assertEqual(sql(self.db,'update','notes',values(stars=9),'title=?',['a']),1)
        self.assertEqual(sql(self.db,'delete','notes','stars=?',['1']),1)
        rows = sql(self.db,'rawQuery','SELECT title FROM notes',0)
        cursor(rows,'moveToFirst')
        self.assertEqual(cursor(rows,'getString',0),'a')

    def test_transaction_without_success_rolls_back(self):
        sql(self.db,'beginTransaction')
        sql(self.db,'insert','notes',0,values(title='lost'))
        sql(self.db,'endTransaction')
        self.assertEqual(cursor(sql(self.db,'rawQuery','SELECT * FROM notes',0),'getCount'),0)

    def test_bad_statement_is_a_guest_sqlite_exception(self):
        with self.assertRaises(GuestException) as caught:
            sql(self.db,'execSQL','SELECT FROM nowhere')
        self.assertEqual(caught.exception.value.kind,'Landroid/database/sqlite/SQLiteException;')

    def test_host_files_stay_out_of_reach(self):
        for statement in ("ATTACH DATABASE '/etc/hosts' AS host","VACUUM INTO '/tmp/guest-copy'"):
            with self.subTest(statement=statement), self.assertRaises(GuestException):
                sql(self.db,'execSQL',statement)

    def test_runaway_statement_is_stopped(self):
        endless = 'WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n) SELECT count(*) FROM n'
        with self.assertRaises(GuestException):
            sql(self.db,'rawQuery',endless,0)
        # The budget is per statement: the database keeps working afterwards.
        self.assertEqual(sql(self.db,'insert','notes',0,values(title='after')),1)


def json_call(owner,name,*args):
    return android_json.invoke(owner,name,list(args))


class JsonObjects(unittest.TestCase):
    def parse(self,text,owner=android_json.OBJECT):
        item = Widget(owner)
        json_call(owner,'<init>',item,text)
        return item

    def test_typed_reads_from_parsed_text(self):
        item = self.parse('{"name":"Ada","age":36,"tags":["a","b"],"on":true,"nested":{"k":1.5}}')
        self.assertEqual(json_call(item.kind,'getString',item,'name'),'Ada')
        self.assertEqual(json_call(item.kind,'getInt',item,'age'),36)
        self.assertEqual(json_call(item.kind,'getBoolean',item,'on'),1)
        tags = json_call(item.kind,'getJSONArray',item,'tags')
        self.assertEqual(json_call(tags.kind,'length',tags),2)
        self.assertEqual(json_call(tags.kind,'getString',tags,1),'b')
        nested = json_call(item.kind,'getJSONObject',item,'nested')
        self.assertEqual(json_call(nested.kind,'getDouble',nested,'k'),1.5)

    def test_missing_key_raises_for_get_and_defaults_for_opt(self):
        item = self.parse('{}')
        with self.assertRaises(GuestException) as caught:
            json_call(item.kind,'getString',item,'absent')
        self.assertEqual(caught.exception.value.kind,'Lorg/json/JSONException;')
        self.assertEqual(json_call(item.kind,'optString',item,'absent'),'')
        self.assertEqual(json_call(item.kind,'optInt',item,'absent',7),7)
        self.assertEqual(json_call(item.kind,'has',item,'absent'),0)

    def test_built_object_round_trips_through_text(self):
        item = Widget(android_json.OBJECT)
        json_call(item.kind,'<init>',item)
        array = Widget(android_json.ARRAY)
        json_call(array.kind,'<init>',array)
        json_call(array.kind,'put',array,'x')
        json_call(item.kind,'put',item,'list',array)
        json_call(item.kind,'put',item,'n',3)
        again = self.parse(json_call(item.kind,'toString',item))
        self.assertEqual(json_call(again.kind,'getInt',again,'n'),3)
        copy = json_call(again.kind,'getJSONArray',again,'list')
        self.assertEqual(json_call(copy.kind,'getString',copy,0),'x')

    def test_malformed_text_is_a_json_exception(self):
        for owner,text in ((android_json.OBJECT,'{"open":'),(android_json.OBJECT,'[1]'),(android_json.ARRAY,'{}')):
            with self.subTest(text=text), self.assertRaises(GuestException):
                self.parse(text,owner)


if __name__=='__main__':
    unittest.main()
