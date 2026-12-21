from pathlib import Path
import os, sqlite3, sys, tempfile, time, unittest
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application

class Health(unittest.TestCase):
    def test_summary(self):
        with tempfile.TemporaryDirectory() as tmp:
            app=Application(tmp,'off',None)
            db=Path(tmp)/'accounts.db'
            with patch.dict(os.environ,SURFACE_HEALTH_DB=str(db)):
                self.assertEqual(app.route('GET',['health'],{}),dict(state='unavailable'))
                self.assertFalse(db.exists())
                conn=sqlite3.connect(db)
                conn.execute('CREATE TABLE accounts (account_id,health_score,last_checked,is_flagged)')
                now=time.time()
                conn.executemany('INSERT INTO accounts VALUES (?,?,?,?)',[
                    ('a',0,now,1),('b',40,now,0),('c',100,now-90000,0)])
                conn.commit()
                conn.close()
                self.assertEqual(app.route('GET',['health'],{}),
                                 dict(state='ready',total=3,flagged=1,recent=2,score=20))
if __name__=='__main__':
    unittest.main()
