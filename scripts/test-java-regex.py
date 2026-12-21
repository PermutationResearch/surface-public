#!/usr/bin/env python3
"""Java regex on the linear-time engine: matches Python's re where Java and Python agree, and never backtracks."""
import random
import re
import sys
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from surface_app import java_regex
from surface_app.java import invoke
from surface_app.native import Widget

# Patterns whose meaning is the same in Java and Python.
PATTERNS = [
    r'a', r'abc', r'a|b', r'ab|cd|e', r'a*', r'a+', r'a?', r'a*?b', r'a+?', r'(a|ab)(c|bcd)(d*)',
    r'[a-c]+', r'[^a-c]+', r'\d+', r'\D+', r'\w+', r'\W', r'\s+', r'\S+', r'^a', r'a$', r'^$', r'\bab\b',
    r'\Bb', r'(a)(b)?', r'(?:ab)+', r'a{2}', r'a{2,}', r'a{1,3}', r'a{1,3}?', r'(a*)*', r'(a*)+b', r'(a|b)*c',
    r'.*', r'.+?x', r'x.*y', r'[\d.]+', r'[a\-z]', r'[-a]', r'[a-]', r'(\w+)@(\w+)\.com', r'(?i)AbC',
    r'(a+)+$', r'([^,]*),', r'[\[\]]', r'\.', r'\$\d+', r'(?P<n>a)'.replace('?P','?'), r'^\s*(\w+)\s*=\s*(.*?)\s*$',
    r'(?s)a.b', r'(?m)^b', r'(?m)a$', r'(a)|(b)', r'((a)|b)+', r'(a?)*?b', r'\t', r'[\s,]+',
    r'a(?=b)', r'a(?!b)', r'(?<=a)b', r'(?<!a)b', r'\w+(?=,)', r'(?<=x|ab)\w', r'(a|ab)(?=c)', r'^(?!.*x).+$',
]
ALPHABET = 'ab cdx,y.=\n@AB1-'


def python_find(pattern, text):
    try:
        return [m.span() for m in re.finditer(pattern, text)]
    except re.error:
        return None


def engine_find(pattern, text):
    program = java_regex.Program(pattern)
    return [(c[0], c[1]) for c in java_regex.matches_iter(program, text)]


class JavaRegexTests(unittest.TestCase):
    def test_finds_agree_with_python(self):
        rng = random.Random(7)
        texts = ['', 'a', 'ab', 'abc', 'aab', 'abcd', 'ab ab', 'x yz', 'a@b.com x@y.com', 'k = v ', 'a\nb\n',
                 'aaab', 'acbbcd']
        texts += [''.join(rng.choice(ALPHABET) for _ in range(rng.randrange(12))) for _ in range(60)]
        for pattern in PATTERNS:
            for text in texts:
                expected = python_find(pattern, text)
                if expected is None:
                    continue
                self.assertEqual(engine_find(pattern, text), expected, f'{pattern!r} on {text!r}')

    def test_groups_agree_with_python(self):
        cases = [(r'(a|ab)(c|bcd)(d*)', 'abcd'), (r'(\w+)@(\w+)\.com', 'mail bob@site.com'),
                 (r'(a)|(b)', 'b'), (r'((a)|b)+', 'ab'), (r'^\s*(\w+)\s*=\s*(.*?)\s*$', ' key = some value ')]
        for pattern, text in cases:
            found = java_regex.Program(pattern).search(text)
            m = re.search(pattern, text)
            got = [text[found[2*i]:found[2*i+1]] if found[2*i] >= 0 else None for i in range(m.re.groups+1)]
            self.assertEqual(got, [m.group(i) for i in range(m.re.groups+1)], pattern)

    def test_hostile_pattern_runs_in_linear_time(self):
        p = invoke('Ljava/util/regex/Pattern;', 'compile', ['(a+)+$'])
        m = invoke(p.kind, 'matcher', [p, 'a'*4096+'b'])
        started = time.monotonic()
        self.assertEqual(invoke(m.kind, 'matches', [m]), 0)
        self.assertEqual(invoke(m.kind, 'find', [m]), 0)
        self.assertLess(time.monotonic()-started, 5)

    def test_backtracking_features_are_refused(self):
        for pattern in (r'(a)\1', r'(?>a)', r'a*+', r'(?<=a+)b'):
            # Java itself rejects unbounded lookbehind.
            with self.assertRaisesRegex(ValueError, 'backtracking|bounded length', msg=pattern):
                java_regex.Program(pattern)

    def test_string_methods(self):
        self.assertEqual(invoke('Ljava/lang/String;', 'split', ['a,b,,c,,', ',']), ['a', 'b', '', 'c'])
        self.assertEqual(invoke('Ljava/lang/String;', 'split', ['a,b,,', ',', -1]), ['a', 'b', '', ''])
        self.assertEqual(invoke('Ljava/lang/String;', 'split', ['a1b22c', r'\d+', 2]), ['a', 'b22c'])
        self.assertEqual(invoke('Ljava/lang/String;', 'split', ['abc', '']), ['a', 'b', 'c'])
        self.assertEqual(invoke('Ljava/lang/String;', 'split', [',', ',']), [])
        self.assertEqual(invoke('Ljava/lang/String;', 'split', ['', ',']), [''])
        self.assertEqual(invoke('Ljava/lang/String;', 'split', [' a  b ', r'\s+']), ['', 'a', 'b'])
        self.assertEqual(invoke('Ljava/lang/String;', 'replaceAll', ['2026-12-21', r'(\d+)-(\d+)-(\d+)', '$3/$2/$1']),
                         '21/12/2026')
        self.assertEqual(invoke('Ljava/lang/String;', 'replaceFirst', ['aXbXc', 'X', '-']), 'a-bXc')
        self.assertEqual(invoke('Ljava/lang/String;', 'replaceAll', ['a.b', r'\.', r'\$']), 'a$b')

    def test_matcher_iteration_and_append(self):
        p = invoke('Ljava/util/regex/Pattern;', 'compile', [r'(?<word>[a-z]+)(\d)', 2])
        m = invoke(p.kind, 'matcher', [p, 'Ab1 cd2 x'])
        found = []
        while invoke(m.kind, 'find', [m]):
            found.append((invoke(m.kind, 'group', [m, 'word']), invoke(m.kind, 'group', [m, 2]),
                          invoke(m.kind, 'start', [m]), invoke(m.kind, 'end', [m])))
        self.assertEqual(found, [('Ab', '1', 0, 3), ('cd', '2', 4, 7)])
        m = invoke(p.kind, 'matcher', [p, 'ab1;cd2'])
        out = Widget('Ljava/lang/StringBuilder;', '')
        while invoke(m.kind, 'find', [m]):
            invoke(m.kind, 'appendReplacement', [m, out, '<$2>'])
        invoke(m.kind, 'appendTail', [m, out])
        self.assertEqual(out.text, '<1>;<2>')

    def test_pattern_flags(self):
        p = invoke('Ljava/util/regex/Pattern;', 'compile', ['^b.c$', 8 | 32 | 2])
        m = invoke(p.kind, 'matcher', [p, 'a\nB\nC\nd'])
        self.assertEqual(invoke(m.kind, 'find', [m]), 1)
        self.assertEqual(invoke(m.kind, 'group', [m]), 'B\nC')
        quoted = invoke('Ljava/util/regex/Pattern;', 'quote', ['a.b'])
        self.assertEqual(invoke('Ljava/lang/String;', 'matches', ['a.b', quoted]), 1)
        self.assertEqual(invoke('Ljava/lang/String;', 'matches', ['axb', quoted]), 0)


if __name__ == '__main__':
    unittest.main()
