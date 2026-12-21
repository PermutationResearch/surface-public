"""Read static component literals only. No eval or execution of user programs."""
import json
import re
from html.parser import HTMLParser


def container(row=False):
    return {'type':'View', 'children':[], 'style':dict(flexDirection='row' if row else 'column', gap=8, padding=12)}


def styles(text):
    props = {}
    for key, value in re.findall(r'(\w+)\s*:\s*("[^"]*"|\'[^\']*\'|-?\d+(?:\.\d+)?)', text):
        props[key] = value[1:-1] if value[0] in "\"'" else float(value)
    return props


class JSX(HTMLParser):
    def __init__(self, source):
        super().__init__()
        self.root = container()
        self.stack = [self.root]
        named = {k: styles(v) for k, v in re.findall(r'(\w+)\s*:\s*\{([^{}]+)\}', source)}
        self.expressions = []

        def expression(m):
            text = m[1]
            obj = {}
            for key in re.findall(r'styles\.(\w+)', text):
                obj.update(named.get(key, {}))
            obj.update(styles(re.sub(r'pressed\s*\?\s*"[^"]*"\s*:\s*', '', text)))
            self.expressions.append(obj)
            return 'style="' + str(len(self.expressions)-1) + '"'

        start = re.search(r'<[A-Z]', source)
        if not start:
            raise ValueError('Expected JSX components')
        text = source[start.start():source.rfind('>')+1].replace('</>', '')
        text = re.sub(r'style=\{((?:[^{}]|\{[^{}]*\})*)\}', expression, text)
        self.feed(text)
        self.close()
        if len(self.stack) != 1:
            raise ValueError('Unclosed JSX component')

    def handle_starttag(self, tag, attrs):
        kind = re.match(r'<([\w.]+)', self.get_starttag_text())[1]
        attrs = dict(attrs)
        obj = dict(type=kind, testID=attrs.get('testid',''), children=[])
        for name in ('label', 'name', 'placeholder'):
            if name in attrs:
                obj[name] = attrs[name]
        if 'style' in attrs and str(attrs['style']).isdigit():
            obj['style'] = self.expressions[int(attrs['style'])]
        self.stack[-1]['children'].append(obj)
        self.stack.append(obj)

    def handle_endtag(self, tag):
        if len(self.stack) < 2 or self.stack.pop()['type'].lower() != tag:
            raise ValueError('Unbalanced JSX')

    def handle_data(self, data):
        if data.strip() and len(self.stack)>1:
            self.stack[-1]['text'] = data.strip()


def swiftui(text):
    root = container()
    stack = [root]
    tokens = re.compile(r'(VStack|HStack|ScrollView)\s*\{|(TextField|Text|Button)\("([^"]*)"(?:,\s*text:\s*"([^"]*)")?\)(?:\s*\{\s*go\("([^"]+)"\)\s*\})?|\}')
    for token in tokens.finditer(text):
        layout, kind, label, name, go = token.groups()
        if layout:
            child = container(layout == 'HStack')
            if layout == 'ScrollView':
                child['type'] = layout
            child['style']['flex'] = 1
            stack[-1]['children'].append(child)
            stack.append(child)
        elif kind:
            child = dict(type=kind, label=label)
            if kind == 'TextField':
                child = dict(type='TextInput', name=name, placeholder=label)
            if go:
                child['onPress'] = dict(go=go)
            stack[-1]['children'].append(child)
        elif len(stack) > 1:
            stack.pop()
    if len(stack) > 1 or not root['children']:
        raise ValueError('Incomplete SwiftUI fragment')
    return root


def read_spec(path):
    if path.suffix.lower() in ('.apk', '.ipa', '.dex', '.macho'):
        from .builds import preview, LIMIT
        with path.open('rb') as source:
            return preview(source.read(LIMIT+1))
    text = path.read_text()
    if path.suffix == '.json':
        return json.loads(text)
    if path.suffix in ('.jsx', '.tsx'):
        body = JSX(text).root
    elif path.suffix == '.swift':
        body = swiftui(text)
    elif path.suffix == '.kt':
        body = {'type':'Compose'}
    else:
        raise ValueError('Expected JSON, JSX, SwiftUI or Kotlin')
    return dict(name=path.stem, entry='main', screens=dict(main=dict(body=body)))
