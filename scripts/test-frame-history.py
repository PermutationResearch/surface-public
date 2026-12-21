"""Verify the simulator recording through the public application routes."""
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from surface_app.application import Application
from surface_app.httpd import Failure


class FrameHistory(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.app = Application(temp.name, 'off', None)
        row = self.app.route('POST', ['sessions'], {'agent':'tester','name':'Review'})
        self.path = ['sessions', row['id']]

    def test_batch_preserves_intermediate_screen(self):
        self.app.route('POST',self.path+['actions'], {'actions':[
            {'type':'tap','query':{'testID':'ticket-t1'}},
            {'type':'assert','nav':'ticket'},
            {'type':'back'}]})
        row = self.app.route('GET',self.path,{})
        self.assertEqual(row['frame_ids'],['0','1','2'])
        frame = self.app.route('GET',self.path+['frames','1'],{})
        self.assertIn('Water by the mailboxes',[n['label'] for n in frame['nodes']])
        self.assertEqual(row['screen']['title'],'Tickets')

    def test_history_is_bounded(self):
        self.app.route('POST',self.path+['actions'],{'actions':[
            {'type':'open','url':'condo://form'}, {'type':'back'}]*25})
        row = self.app.route('GET',self.path,{})
        self.assertEqual(len(row['frame_ids']),32)
        with self.assertRaises(Failure) as error:
            self.app.route('GET',self.path+['frames','0'],{})
        self.assertEqual(error.exception.code,404)

    def test_agent_label(self):
        row = self.app.route('GET',['sessions'],{})['sessions'][0]
        self.assertEqual((row['label'],row['agent']),('Review','tester'))


if __name__ == '__main__':
    unittest.main()
