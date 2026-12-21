"""Java regular expressions without backtracking.

Patterns compile to a Thompson NFA and run on a Pike VM, as RE2 does, so time is
linear in text length times program size and a hostile pattern cannot stall the host.
Lookaround runs as a separate anchored match under the same work budget; Java
bounds lookbehind length, so each check is bounded. Backreferences, atomic groups
and possessive quantifiers need backtracking; they raise ValueError instead of running.
"""
UNIX_LINES, CASE_INSENSITIVE, COMMENTS, MULTILINE, LITERAL, DOTALL = 1, 2, 4, 8, 16, 32
UNICODE_CASE, UNICODE_CHARACTER_CLASS = 64, 256
SUPPORTED_FLAGS = UNIX_LINES|CASE_INSENSITIVE|COMMENTS|MULTILINE|LITERAL|DOTALL|UNICODE_CASE|UNICODE_CHARACTER_CLASS|128
SOURCE_LIMIT = 4096
PROGRAM_LIMIT = 20000
WORK_LIMIT = 4_000_000
TEXT_LIMIT = 1 << 20

LINE_BREAKS = '\n\r\u0085\u2028\u2029'
SPACE = ' \t\n\x0b\f\r'


def unsupported(message='Unsupported Java regular expression'):
    return ValueError(message)


def ascii_word(c):
    return c=='_' or 'a'<=c<='z' or 'A'<=c<='Z' or '0'<=c<='9'


def unicode_word(c):
    return c=='_' or c.isalnum()


def ascii_digit(c):
    return '0'<=c<='9'


def unicode_digit(c):
    return c.isdigit()


def ascii_space(c):
    return c in SPACE


def unicode_space(c):
    return c.isspace()


PUNCT = set('!"#$%&\'()*+,-./:;<=>?@[\\]^_`{|}~')
PROPERTIES = {
    'Lower':lambda c:'a'<=c<='z', 'Upper':lambda c:'A'<=c<='Z', 'ASCII':lambda c:ord(c)<128,
    'Alpha':lambda c:'a'<=c.lower()<='z', 'Digit':ascii_digit,
    'Alnum':lambda c:'a'<=c.lower()<='z' or ascii_digit(c), 'Punct':lambda c:c in PUNCT,
    'Graph':lambda c:'!'<=c<='~', 'Print':lambda c:' '<=c<='~', 'Blank':lambda c:c in ' \t',
    'Cntrl':lambda c:ord(c)<32 or ord(c)==127, 'XDigit':lambda c:c in '0123456789abcdefABCDEF',
    'Space':ascii_space,
    'L':str.isalpha, 'IsL':str.isalpha, 'IsAlphabetic':str.isalpha, 'IsLetter':str.isalpha, 'Alphabetic':str.isalpha,
    'Lu':str.isupper, 'IsLu':str.isupper, 'IsUppercase':str.isupper, 'javaUpperCase':str.isupper,
    'Ll':str.islower, 'IsLl':str.islower, 'IsLowercase':str.islower, 'javaLowerCase':str.islower,
    'N':str.isnumeric, 'IsN':str.isnumeric, 'Nd':str.isdecimal, 'IsDigit':str.isdecimal, 'javaDigit':str.isdecimal,
    'IsWhite_Space':str.isspace, 'IsWhiteSpace':str.isspace, 'javaWhitespace':str.isspace,
    'javaLetter':str.isalpha, 'javaLetterOrDigit':str.isalnum,
    'IsPunctuation':lambda c:__import__('unicodedata').category(c).startswith('P'),
    'P':lambda c:__import__('unicodedata').category(c).startswith('P'),
    'M':lambda c:__import__('unicodedata').category(c).startswith('M'),
    'IsM':lambda c:__import__('unicodedata').category(c).startswith('M'),
    'S':lambda c:__import__('unicodedata').category(c).startswith('S'),
    'Z':lambda c:__import__('unicodedata').category(c).startswith('Z'),
    'Zs':lambda c:__import__('unicodedata').category(c)=='Zs',
    'Sc':lambda c:__import__('unicodedata').category(c)=='Sc',
    'InBasicLatin':lambda c:ord(c)<128, 'IsLatin':lambda c:'LATIN' in __import__('unicodedata').name(c,''),
    'InCombiningDiacriticalMarks':lambda c:0x300<=ord(c)<=0x36f,
    'IsEmoji':lambda c:ord(c)>=0x1f000 or 0x2600<=ord(c)<=0x27bf,
}


class Parser:
    def __init__(self, source, flags):
        self.source, self.at, self.flags = source, 0, flags
        self.groups, self.names = 0, {}

    def peek(self, size=1):
        return self.source[self.at:self.at+size]

    def take(self):
        if self.at>=len(self.source):
            raise unsupported('Unexpected end of Java regular expression')
        c = self.source[self.at]
        self.at += 1
        return c

    def skip_comments(self, flags):
        if not flags & COMMENTS:
            return
        while self.at<len(self.source):
            c = self.source[self.at]
            if c in SPACE:
                self.at += 1
            elif c=='#':
                while self.at<len(self.source) and self.source[self.at] not in '\n\r':
                    self.at += 1
            else:
                return

    def parse(self):
        node = self.alternation(self.flags)
        if self.at<len(self.source):
            raise unsupported('Unbalanced parenthesis in Java regular expression')
        return node

    def alternation(self, flags):
        branches = []
        state = [flags]
        branches.append(self.sequence(state))
        while self.peek()=='|':
            self.at += 1
            branches.append(self.sequence(state))
        return branches[0] if len(branches)==1 else ('alt',branches)

    def sequence(self, state):
        items = []
        while True:
            self.skip_comments(state[0])
            c = self.peek()
            if c in ('','|',')'):
                break
            atom = self.atom(state)
            if atom is None:
                continue
            self.skip_comments(state[0])
            atom = self.quantifier(atom)
            items.append(atom)
        return ('cat',items)

    def quantifier(self, atom):
        c = self.peek()
        if c in ('*','+','?'):
            self.at += 1
            low, high = {'*':(0,None),'+':(1,None),'?':(0,1)}[c]
        elif c=='{' and self.counted():
            low, high = self.counted(consume=True)
        else:
            return atom
        greedy = True
        if self.peek()=='?':
            self.at += 1
            greedy = False
        elif self.peek()=='+':
            raise unsupported('Possessive quantifiers need backtracking')
        if atom[0] in ('bol','eol','assert'):
            return atom if low else ('cat',[])
        return ('repeat',atom,low,high,greedy)

    def counted(self, consume=False):
        end = self.source.find('}',self.at)
        if end<0:
            return None
        body = self.source[self.at+1:end]
        parts = body.split(',')
        if len(parts)>2 or not parts[0].isdigit() or (len(parts)==2 and parts[1] and not parts[1].isdigit()):
            return None
        low = int(parts[0])
        high = low if len(parts)==1 else (int(parts[1]) if parts[1] else None)
        if high is not None and high<low or low>1000 or (high or 0)>1000:
            raise unsupported('Java regex repetition exceeds limit')
        if consume:
            self.at = end+1
        return low, high

    def atom(self, state):
        flags = state[0]
        c = self.take()
        if c=='(':
            return self.group(state)
        if c=='[':
            return ('char',self.char_class(flags))
        if c=='.':
            if flags & DOTALL:
                return ('char',lambda ch:True)
            if flags & UNIX_LINES:
                return ('char',lambda ch:ch!='\n')
            return ('char',lambda ch:ch not in LINE_BREAKS)
        if c=='^':
            return ('bol',bool(flags & MULTILINE))
        if c=='$':
            return ('eol',bool(flags & MULTILINE))
        if c=='\\':
            return self.escape(flags,in_class=False)
        if c in ('*','+','?'):
            raise unsupported('Dangling Java regex quantifier')
        return ('char',self.literal_char(c,flags))

    def literal_char(self, c, flags):
        if flags & CASE_INSENSITIVE and c.lower()!=c.upper():
            folded = c.lower()
            return lambda ch:ch.lower()==folded
        return lambda ch:ch==c

    def group(self, state):
        flags = state[0]
        index = None
        if self.peek()=='?':
            self.at += 1
            c = self.take()
            if c==':':
                pass
            elif c=='<' and self.peek() not in ('=','!'):
                end = self.source.find('>',self.at)
                if end<0:
                    raise unsupported('Unterminated Java regex group name')
                name = self.source[self.at:end]
                self.at = end+1
                self.groups += 1
                index = self.groups
                self.names[name] = index
            elif c in ('=','!') or c=='<' and self.peek() in ('=','!'):
                behind = c=='<'
                negate = (self.take() if behind else c)=='!'
                node = self.alternation(flags)
                if self.take()!=')':
                    raise unsupported('Unbalanced parenthesis in Java regular expression')
                return ('look',not behind,negate,node)
            elif c=='>':
                raise unsupported('Java regex atomic groups need backtracking')
            else:
                self.at -= 1
                on, off, scoped = self.inline_flags()
                if not scoped:
                    state[0] = (state[0]|on)&~off
                    return None
                flags = (flags|on)&~off
        else:
            self.groups += 1
            index = self.groups
        node = self.alternation(flags)
        if self.take()!=')':
            raise unsupported('Unbalanced parenthesis in Java regular expression')
        return ('group',index,node)

    def inline_flags(self):
        table = {'i':CASE_INSENSITIVE,'m':MULTILINE,'s':DOTALL,'x':COMMENTS,'d':UNIX_LINES,'u':UNICODE_CASE,
                 'U':UNICODE_CHARACTER_CLASS}
        on = off = 0
        negative = False
        while True:
            c = self.take()
            if c==')':
                return on, off, False
            if c==':':
                return on, off, True
            if c=='-':
                negative = True
            elif c in table:
                if negative:
                    off |= table[c]
                else:
                    on |= table[c]
            else:
                raise unsupported('Unknown Java regex flag')

    def class_escape(self, flags):
        """An escape inside or outside a class: a predicate, or a single character."""
        c = self.take()
        unicode = flags & UNICODE_CHARACTER_CLASS
        named = {'d':unicode_digit if unicode else ascii_digit, 'w':unicode_word if unicode else ascii_word,
                 's':unicode_space if unicode else ascii_space, 'h':lambda ch:ch in ' \t\xa0\u1680\u180e\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u202f\u205f\u3000',
                 'v':lambda ch:ch in '\n\x0b\f\r\x85\u2028\u2029', 'R':None}
        if c.lower() in named and c!='R' and named[c.lower()] is not None:
            test = named[c.lower()]
            return (lambda ch:not test(ch)) if c.isupper() else test
        if c in 'pP':
            if self.peek()=='{':
                end = self.source.find('}',self.at)
                if end<0:
                    raise unsupported('Unterminated Java regex property')
                name = self.source[self.at+1:end]
                self.at = end+1
            else:
                name = self.take()
            name = name.removeprefix('Is') if name.removeprefix('Is') in PROPERTIES and name not in PROPERTIES else name
            if name.startswith('In') and name not in PROPERTIES:
                raise unsupported('Unsupported Java regex block '+name)
            test = PROPERTIES.get(name)
            if test is None:
                raise unsupported('Unsupported Java regex property '+name)
            return (lambda ch:not test(ch)) if c=='P' else test
        simple = {'t':'\t','n':'\n','r':'\r','f':'\f','a':'\a','e':'\x1b'}
        if c in simple:
            return simple[c]
        if c=='0':
            digits = ''
            while len(digits)<3 and self.peek() in tuple('01234567') and self.peek():
                digits += self.take()
            return chr(int(digits or '0',8))
        if c=='x':
            if self.peek()=='{':
                end = self.source.find('}',self.at)
                value = self.source[self.at+1:end]
                self.at = end+1
            else:
                value = self.source[self.at:self.at+2]
                self.at += 2
            return chr(int(value,16))
        if c=='u':
            value = self.source[self.at:self.at+4]
            self.at += 4
            return chr(int(value,16))
        if c=='c':
            return chr(ord(self.take())^64)
        if c.isalnum():
            return ('special',c)
        return c

    def escape(self, flags, in_class):
        c = self.peek()
        if c=='Q':
            self.at += 1
            end = self.source.find('\\E',self.at)
            end = len(self.source) if end<0 else end
            text = self.source[self.at:end]
            self.at = min(len(self.source),end+2)
            return ('cat',[('char',self.literal_char(ch,flags)) for ch in text])
        if c.isdigit() and c!='0' or c=='k':
            raise unsupported('Java regex backreferences need backtracking')
        if c in 'bBAzZG':
            self.at += 1
            return ('assert',c,bool(flags & UNICODE_CHARACTER_CLASS))
        if c=='R':
            self.at += 1
            line = ('alt',[('cat',[('char',lambda ch:ch=='\r'),('char',lambda ch:ch=='\n')]),
                           ('char',lambda ch:ch in '\n\x0b\f\r\x85\u2028\u2029')])
            return ('group',None,line)
        value = self.class_escape(flags)
        if isinstance(value,tuple):
            raise unsupported('Unsupported Java regex escape \\'+value[1])
        if isinstance(value,str):
            return ('char',self.literal_char(value,flags))
        return ('char',value)

    def char_class(self, flags):
        negate = False
        if self.peek()=='^':
            self.at += 1
            negate = True
        tests = []
        first = True
        while True:
            c = self.take()
            if c==']' and not first:
                break
            first = False
            if c=='[':
                tests.append(self.char_class(flags))
                continue
            if c=='&' and self.peek()=='&':
                raise unsupported('Java regex class intersection is not supported')
            if c=='\\':
                value = self.class_escape(flags)
                if isinstance(value,tuple):
                    raise unsupported('Unsupported Java regex escape \\'+value[1])
                if not isinstance(value,str):
                    tests.append(value)
                    continue
                c = value
            if self.peek()=='-' and self.source[self.at+1:self.at+2] not in (']',''):
                self.at += 1
                high = self.take()
                if high=='\\':
                    high = self.class_escape(flags)
                    if not isinstance(high,str):
                        raise unsupported('Invalid Java regex class range')
                elif high=='[':
                    raise unsupported('Invalid Java regex class range')
                if high<c:
                    raise unsupported('Illegal Java regex character range')
                low = c
                if flags & CASE_INSENSITIVE:
                    tests.append(lambda ch,low=low,high=high: low<=ch<=high or low<=ch.lower()<=high or low<=ch.upper()<=high)
                else:
                    tests.append(lambda ch,low=low,high=high: low<=ch<=high)
                continue
            tests.append(self.literal_char(c,flags))
        if negate:
            return lambda ch:not any(test(ch) for test in tests)
        return lambda ch:any(test(ch) for test in tests)


# Instructions: (CHAR, test) (SPLIT, first, second) (JMP, target) (SAVE, slot) (ASSERT, kind, arg) (MATCH,)
CHAR, SPLIT, JMP, SAVE, ASSERT, MATCH = range(6)


def highest_group(node):
    kind = node[0]
    if kind=='group':
        return max(node[1] or 0,highest_group(node[2]))
    if kind in ('cat','alt'):
        return max((highest_group(item) for item in node[1]),default=0)
    if kind=='repeat':
        return highest_group(node[1])
    if kind=='look':
        return highest_group(node[3])
    return 0


def width(node):
    """The longest text a node can match, or None when unbounded."""
    kind = node[0]
    if kind=='char':
        return 1
    if kind=='cat':
        total = 0
        for item in node[1]:
            size = width(item)
            if size is None:
                return None
            total += size
        return total
    if kind=='alt':
        sizes = [width(item) for item in node[1]]
        return None if None in sizes else max(sizes)
    if kind=='group':
        return width(node[2])
    if kind=='repeat':
        size = width(node[1])
        return None if size is None or node[3] is None else size*node[3]
    return 0


class Compiler:
    def __init__(self, flags=0):
        self.code = []
        self.flags = flags

    def emit(self, *ins):
        if len(self.code)>=PROGRAM_LIMIT:
            raise unsupported('Java regular expression is too large')
        self.code.append(list(ins))
        return len(self.code)-1

    def node(self, node):
        kind = node[0]
        if kind=='char':
            self.emit(CHAR,node[1])
        elif kind=='cat':
            for item in node[1]:
                self.node(item)
        elif kind=='alt':
            jumps = []
            for branch in node[1][:-1]:
                split = self.emit(SPLIT,None,None)
                self.code[split][1] = len(self.code)
                self.node(branch)
                jumps.append(self.emit(JMP,None))
                self.code[split][2] = len(self.code)
            self.node(node[1][-1])
            for jump in jumps:
                self.code[jump][1] = len(self.code)
        elif kind=='group':
            if node[1] is None:
                self.node(node[2])
            else:
                self.emit(SAVE,2*node[1])
                self.node(node[2])
                self.emit(SAVE,2*node[1]+1)
        elif kind=='bol':
            self.emit(ASSERT,'^',node[1])
        elif kind=='eol':
            self.emit(ASSERT,'$',node[1])
        elif kind=='assert':
            self.emit(ASSERT,node[1],node[2])
        elif kind=='look':
            _, ahead, negate, tree = node
            sub = Program.from_tree(tree,self.flags)
            longest = None if ahead else width(tree)
            if not ahead and longest is None:
                raise unsupported('Java regex lookbehind needs a bounded length')
            self.emit(ASSERT,'look',(sub,ahead,negate,longest))
        elif kind=='repeat':
            _, item, low, high, greedy = node
            for _ in range(low):
                self.node(item)
            if high is None:
                split = self.emit(SPLIT,None,None)
                body = len(self.code)
                self.node(item)
                self.emit(JMP,split)
                self.branch(split,body,len(self.code),greedy)
            else:
                exits = []
                for _ in range(high-low):
                    split = self.emit(SPLIT,None,None)
                    exits.append(split)
                    body = len(self.code)
                    self.node(item)
                    self.code[split][1:] = [body,None] if greedy else [None,body]
                for split in exits:
                    self.code[split][2 if greedy else 1] = len(self.code)

    def branch(self, split, body, after, greedy):
        self.code[split][1:] = [body,after] if greedy else [after,body]


class Program:
    def __init__(self, source, flags=0):
        if not isinstance(source,str) or len(source)>SOURCE_LIMIT:
            raise unsupported('Invalid Java regular expression length')
        if flags & ~SUPPORTED_FLAGS:
            raise unsupported('Unsupported Java pattern flags')
        self.source, self.flags = source, flags
        if flags & LITERAL:
            parser = Parser('',flags)
            tree = ('cat',[('char',parser.literal_char(c,flags)) for c in source])
        else:
            parser = Parser(source,flags)
            tree = parser.parse()
        self.groups, self.names = parser.groups, parser.names
        self.build(tree)

    def build(self, tree):
        compiler = Compiler(self.flags)
        compiler.node(('group',0,tree))
        compiler.emit(MATCH)
        self.code = compiler.code

    @classmethod
    def from_tree(cls, tree, flags):
        sub = cls.__new__(cls)
        sub.source, sub.flags, sub.groups, sub.names = '', flags, 0, {}
        sub.groups = highest_group(tree)  # Inner groups keep their outer numbers; their captures are not reported.
        sub.build(tree)
        return sub

    def assertion(self, kind, arg, text, at, start, budget):
        size = len(text)
        if kind=='look':
            sub, ahead, negate, longest = arg
            if ahead:
                found = sub.run(text,at,anchored=True,budget=budget) is not None
            else:
                found = any(sub.run(text,begin,anchored=True,full=True,end=at,budget=budget) is not None
                            for begin in range(max(0,at-longest),at+1))
            return found!=negate
        if kind=='^':
            return at==0 or arg and text[at-1] in LINE_BREAKS and at<size
        if kind=='$':
            if arg:
                return at==size or text[at] in LINE_BREAKS
            return at==size or at==size-1 and text[at] in LINE_BREAKS
        if kind in 'bB':
            word = unicode_word if arg else ascii_word
            edge = (at>0 and word(text[at-1]))!=(at<size and word(text[at]))
            return edge if kind=='b' else not edge
        if kind=='A':
            return at==0
        if kind=='z':
            return at==size
        if kind=='Z':
            return at==size or at==size-1 and text[at] in LINE_BREAKS
        if kind=='G':
            return at==start
        raise unsupported()

    def run(self, text, start=0, anchored=False, full=False, end=None, budget=None):
        """Leftmost-first match from start. Returns a list of group offsets, or None."""
        if len(text)>TEXT_LIMIT:
            raise unsupported('Java regex input exceeds size limit')
        code = self.code
        end = len(text) if end is None else end
        slots = 2*(self.groups+1)
        matched = None
        budget = [WORK_LIMIT] if budget is None else budget
        current = []

        def add(threads, seen, pc, caps, at):
            stack = [(pc,caps)]
            while stack:
                pc, caps = stack.pop()
                if pc in seen:
                    continue
                seen.add(pc)
                budget[0] -= 1
                ins = code[pc]
                op = ins[0]
                if op==JMP:
                    stack.append((ins[1],caps))
                elif op==SPLIT:
                    stack.append((ins[2],caps))
                    stack.append((ins[1],caps))
                elif op==SAVE:
                    caps = caps[:ins[1]]+(at,)+caps[ins[1]+1:]
                    stack.append((pc+1,caps))
                elif op==ASSERT:
                    if self.assertion(ins[1],ins[2],text,at,start,budget):
                        stack.append((pc+1,caps))
                else:
                    threads.append((pc,caps))

        empty = (-1,)*slots
        seen = set()
        add(current,seen,0,empty,start)
        at = start
        while True:
            following, seen = [], set()
            for pc, caps in current:
                ins = code[pc]
                if ins[0]==MATCH:
                    if full and at!=end:
                        continue
                    matched = caps
                    break  # Lower-priority threads lose to this match.
                if at<end and ins[1](text[at]):
                    add(following,seen,pc+1,caps,at+1)
            if budget[0]<0:
                raise unsupported('Java regex exceeds work limit')
            if at>=end:
                break
            at += 1
            if matched is None and not anchored and not full:
                add(following,seen,0,empty,at)
            current = following
            if not current and (matched is not None or anchored or full):
                break
        return list(matched) if matched is not None else None

    def search(self, text, start=0):
        return self.run(text,start)

    def match_all(self, text):
        return self.run(text,0,anchored=True,full=True)

    def match_prefix(self, text):
        return self.run(text,0,anchored=True)


def expand(program, caps, text, replacement):
    """Java Matcher replacement: $n, ${name} and backslash escapes."""
    out = []
    at = 0
    while at<len(replacement):
        c = replacement[at]
        if c=='\\':
            if at+1>=len(replacement):
                raise unsupported('Character to be escaped is missing')
            out.append(replacement[at+1])
            at += 2
            continue
        if c=='$':
            at += 1
            if at<len(replacement) and replacement[at]=='{':
                close = replacement.find('}',at)
                name = replacement[at+1:close]
                if name not in program.names:
                    raise unsupported('No group with name {'+name+'}')
                group = program.names[name]
                at = close+1
            else:
                digits = ''
                while at<len(replacement) and replacement[at].isdigit():
                    if digits and int(digits+replacement[at])>program.groups:
                        break
                    digits += replacement[at]
                    at += 1
                if not digits:
                    raise unsupported('Illegal group reference')
                group = int(digits)
                if group>program.groups:
                    raise unsupported('No group '+digits)
            lo, hi = caps[2*group], caps[2*group+1]
            if lo>=0:
                out.append(text[lo:hi])
            continue
        out.append(c)
        at += 1
    return ''.join(out)


def matches_iter(program, text, limit=4096):
    at = 0
    count = 0
    while at<=len(text):
        caps = program.search(text,at)
        if caps is None:
            return
        yield caps
        count += 1
        if count>limit:
            raise unsupported('Java regex match count exceeds limit')
        at = caps[1]+(caps[0]==caps[1])


def replace(program, text, replacement, first=False):
    out, last = [], 0
    for caps in matches_iter(program,text):
        out.append(text[last:caps[0]])
        out.append(expand(program,caps,text,replacement))
        last = caps[1]
        if sum(map(len,out))>TEXT_LIMIT:
            raise unsupported('Java replacement exceeds size limit')
        if first:
            break
    out.append(text[last:])
    return ''.join(out)


def split(program, text, limit=0):
    """String.split and Pattern.split, with Java's handling of empty pieces."""
    parts, last, found = [], 0, False
    for caps in matches_iter(program,text):
        if limit>0 and len(parts)>=limit-1:
            break
        if caps[1]==0:
            continue  # A zero-width match at the start never makes a leading empty piece.
        found = True
        parts.append(text[last:caps[0]])
        last = caps[1]
    if not found:
        return [text]
    parts.append(text[last:])
    if limit==0:
        while parts and parts[-1]=='':
            parts.pop()
    return parts
