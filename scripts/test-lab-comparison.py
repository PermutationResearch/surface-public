"""Run real display checks only when the reviewed Red Screen release is cached."""
import hashlib
from pathlib import Path
from runpy import run_path
import unittest

ROOT=Path(__file__).resolve().parents[1]
LAB=run_path(str(ROOT/'scripts/compat-lab.py'))


class Comparison(unittest.TestCase):
    def test_solid_frame(self):
        path=ROOT/'var/native-releases/org.vi_server.red_screen_3.apk'
        if not path.is_file():
            self.skipTest('Red Screen release not cached')
        row=LAB['child'](path)
        self.assertEqual(row['status'],'rendered',row)
        self.assertEqual(row['rgba_sha256'],hashlib.sha256(bytes.fromhex('ff0000ff')*(390*844)).hexdigest())
        self.assertEqual(row['pixels'],390*844)

    def test_package_substitution(self):
        with self.assertRaises(ValueError):
            LAB['compare']({'results':[dict(sha256='original')]},[dict(sha256='changed')])

    def test_blocker_is_not_a_new_screen(self):
        row=dict(file='one.apk',sha256='same',status='launch-error')
        delta=LAB['compare']({'results':[dict(row,error='before')]},[dict(row,error='after')])
        self.assertEqual(delta['new_screens'],[])
        self.assertEqual(delta['next_blocker'],['one.apk'])


if __name__=='__main__':
    unittest.main()
