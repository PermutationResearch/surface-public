"""javax.xml.parsers.DocumentBuilder and the read side of org.w3c.dom, over Python's expat parser.

Documents come from the app's own streams, files and strings. Parsing refuses DTDs, so no entity is expanded
and nothing outside the document is fetched; a malformed document raises SAXException as on a phone.
"""
from xml.dom import minidom
from xml.parsers.expat import ExpatError

from .native import Widget

FACTORY = 'Ljavax/xml/parsers/DocumentBuilderFactory;'
BUILDER = 'Ljavax/xml/parsers/DocumentBuilder;'
NODE_KINDS = {1:'Lorg/w3c/dom/Element;',2:'Lorg/w3c/dom/Attr;',3:'Lorg/w3c/dom/Text;',4:'Lorg/w3c/dom/CDATASection;',
              7:'Lorg/w3c/dom/ProcessingInstruction;',8:'Lorg/w3c/dom/Comment;',9:'Lorg/w3c/dom/Document;'}
NODE_LIST = 'Lorg/w3c/dom/NodeList;'
OWNERS = {FACTORY,BUILDER,NODE_LIST,'Lorg/w3c/dom/Node;','Lorg/w3c/dom/NamedNodeMap;','Lorg/w3c/dom/CharacterData;',
          *NODE_KINDS.values()}
LIMIT = 1<<22  # The largest document a session parses.
FACTORY_SETTERS = ('setNamespaceAware','setValidating','setIgnoringComments','setIgnoringElementContentWhitespace',
                   'setCoalescing','setExpandEntityReferences','setFeature','setXIncludeAware')


def wrap(node, cache):
    """One guest Widget per DOM node, so identity comparisons in the app hold."""
    if node is None:
        return 0
    key = id(node)
    if key not in cache:
        cache[key] = Widget(NODE_KINDS.get(node.nodeType,'Lorg/w3c/dom/Node;'),fields={'node':node,'cache':cache})
    return cache[key]


def source_bytes(vm, value):
    if isinstance(value,Widget) and 'data' in value.fields:
        return bytes(value.fields['data'][value.fields.get('pos',0):])
    if isinstance(value,Widget) and value.kind=='Lorg/xml/sax/InputSource;':
        return source_bytes(vm,value.fields.get('source'))
    if isinstance(value,Widget) and 'text' in value.fields and isinstance(value.fields['text'],str):
        return value.fields['text'].encode()  # A StringReader.
    if isinstance(value,(bytes,bytearray)):
        return bytes(value)
    from .java_files import path_of, tree
    path = path_of(value)
    data = tree(vm)['files'].get(path) if path else None  # A File or a path string in the app's storage.
    if isinstance(data,(bytes,bytearray)):
        return bytes(data)
    raise ValueError('Unsupported XML document source')


def parse(data):
    from .dalvik import GuestException
    if len(data)>LIMIT:
        raise ValueError('XML document too large for the session')
    if b'<!DOCTYPE' in data or b'<!ENTITY' in data:
        raise ValueError('Unsupported XML document with a DTD')
    try:
        return minidom.parseString(data)
    except ExpatError as error:
        raise GuestException('Lorg/xml/sax/SAXParseException;',str(error)) from None


def text_content(node):
    if node.nodeType in (3,4,8,7):
        return node.data
    return ''.join(text_content(child) for child in node.childNodes if child.nodeType not in (7,8))


def node_call(obj, name, args):
    node,cache = obj.fields['node'],obj.fields['cache']
    if name=='getNodeType':
        return node.nodeType
    if name in ('getNodeName','getTagName'):
        return {3:'#text',4:'#cdata-section',8:'#comment',9:'#document'}.get(node.nodeType,node.nodeName)
    if name in ('getLocalName',):
        return node.localName or 0
    if name in ('getNodeValue','getData','getValue'):
        return node.nodeValue if node.nodeValue is not None else 0
    if name=='getTextContent':
        return text_content(node) if node.nodeType!=9 else 0
    if name in ('getFirstChild','getLastChild','getNextSibling','getPreviousSibling','getParentNode'):
        attr = {'getFirstChild':'firstChild','getLastChild':'lastChild','getNextSibling':'nextSibling',
                'getPreviousSibling':'previousSibling','getParentNode':'parentNode'}[name]
        return wrap(getattr(node,attr,None),cache)
    if name=='getChildNodes':
        return Widget(NODE_LIST,fields={'nodes':list(node.childNodes),'cache':cache})
    if name=='hasChildNodes':
        return int(bool(node.childNodes))
    if name=='getDocumentElement':
        return wrap(node.documentElement,cache)
    if name=='getOwnerDocument':
        return wrap(node.ownerDocument,cache)
    if name=='getElementsByTagName':
        tag = args[1]
        nodes = node.getElementsByTagName(tag) if tag!='*' else [
            n for n in node.getElementsByTagName('*')]
        return Widget(NODE_LIST,fields={'nodes':list(nodes),'cache':cache})
    if name=='getAttribute':
        return node.getAttribute(args[1]) if node.nodeType==1 else ''
    if name=='hasAttribute':
        return int(node.nodeType==1 and node.hasAttribute(args[1]))
    if name=='hasAttributes':
        return int(node.nodeType==1 and node.attributes.length>0)
    if name=='getAttributeNode':
        return wrap(node.getAttributeNode(args[1]),cache)
    if name=='getAttributes':
        if node.nodeType!=1:
            return 0
        return Widget('Lorg/w3c/dom/NamedNodeMap;',fields={'nodes':[node.attributes.item(i) for i in range(
            node.attributes.length)],'cache':cache})
    if name=='normalize' or name=='normalizeDocument':
        node.normalize()
        return None
    if name=='getName':
        return node.name
    return NotImplemented


def invoke(vm, owner, name, args):
    obj = args[0] if args else None
    if owner==FACTORY:
        if name=='newInstance':
            return Widget(FACTORY)
        if name in FACTORY_SETTERS:
            return None
        if name=='newDocumentBuilder':
            return Widget(BUILDER)
    if owner==BUILDER and name=='parse' and isinstance(obj,Widget):
        document = parse(source_bytes(vm,args[1]))
        return wrap(document,{})
    if owner==BUILDER and name in ('setErrorHandler','setEntityResolver'):
        return None
    if isinstance(obj,Widget) and obj.kind in (NODE_LIST,'Lorg/w3c/dom/NamedNodeMap;'):
        nodes = obj.fields['nodes']
        if name=='getLength':
            return len(nodes)
        if name=='item':
            return wrap(nodes[args[1]],obj.fields['cache']) if 0<=args[1]<len(nodes) else 0
        if name=='getNamedItem':
            return wrap(next((n for n in nodes if n.name==args[1]),None),obj.fields['cache'])
    if isinstance(obj,Widget) and 'node' in obj.fields:
        return node_call(obj,name,args)
    return NotImplemented
