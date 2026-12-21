"""Bounded static text from an APK's WebView. No JS, external loads or DOM."""
from base64 import b64decode
from html.parser import HTMLParser
from urllib.parse import unquote, urlsplit

from .native import Widget

LIMIT = 512 * 1024
BLOCKS = set('p div br li tr section article header footer h1 h2 h3 h4 h5 h6 hr pre'.split())
VOID = set('area base br col embed hr img input link meta param source track wbr'.split())


class _Reader(HTMLParser):
    def __init__(self):
        super().__init__()
        self.hidden = []
        self.parts = []

    def handle_starttag(self,tag,attrs):
        if tag in VOID:
            if tag in BLOCKS and not self.hidden:
                self.parts.append('\n')
            return
        attrs = dict(attrs)
        style = ''.join((attrs.get('style') or '').lower().split())
        if self.hidden or tag in ('head','title','script','style','template','iframe','svg','canvas','noscript') or (
                'hidden' in attrs or 'display:none' in style or 'visibility:hidden' in style):
            self.hidden.append(tag)
        elif tag in BLOCKS:
            self.parts.append('\n')

    def handle_endtag(self,tag):
        if self.hidden:
            if tag==self.hidden[-1]:
                self.hidden.pop()
        elif tag in BLOCKS:
            self.parts.append('\n')

    def handle_data(self,data):
        if not self.hidden:
            self.parts.append(data.replace('\n',' '))


def _text(data,mime):
    if len(data)>LIMIT:
        raise ValueError('WebView document exceeds static text limit')
    if isinstance(data,bytes):
        data = data.decode('utf-8-sig')
    if mime=='text/html':
        parser = _Reader()
        parser.feed(data)
        parser.close()
        data = ''.join(parser.parts)
    elif mime!='text/plain':
        raise ValueError('Unsupported WebView media type')
    lines = [' '.join(line.split()) for line in data.splitlines() if line.strip()]
    text = '\n'.join(lines)  # A page with no static text shows blank, as a phone shows an empty document.
    if len(text)>32768 or len(lines)>400:
        raise ValueError('WebView text exceeds layout limit')
    return text


HISTORY_LIMIT = 64
OFFLINE = ('Webpage not available\nThe webpage at {url} could not be loaded because:\n'
           'net::ERR_INTERNET_DISCONNECTED\nThis session has no network.')


def _asset(guest,url):
    parts = urlsplit(url)
    path = unquote(parts.path)
    if (parts.scheme!='file' or parts.netloc or not path.startswith('/android_asset/') or
            any(item in ('','.','..') for item in path.split('/')[2:]) or '\\' in path):
        raise ValueError('WebView supports only APK-local assets')
    return guest.read('assets/'+path[len('/android_asset/'):])


def bridge(guest,owner,name,args):
    view = args[0] if args else None
    if owner in (REQUEST,RESPONSE):
        return resource_call(guest,owner,name,args)
    if owner=='Landroid/webkit/ServiceWorkerController;' and name=='setServiceWorkerClient':
        obj = view
        obj.fields['client'] = args[1]
        return
    if owner=='Landroid/webkit/ServiceWorkerController;' and name=='getInstance':
        return guest.application.fields.setdefault('workerController',Widget(owner))
    if owner=='Landroid/webkit/WebSettings;':
        if name in ('getUserAgentString','getDefaultUserAgent'):
            default = 'Surface/1.0 (Android; static HTML)'
            return default if name=='getDefaultUserAgent' else view.fields.get('setUserAgentString') or default
        if name in ('setJavaScriptEnabled','setDomStorageEnabled','setAllowFileAccess',
                    'setBuiltInZoomControls','setDisplayZoomControls','setSupportZoom',
                    'setTextZoom','setAllowContentAccess','setBlockNetworkLoads',
                    'setBlockNetworkImage','setMediaPlaybackRequiresUserGesture',
                    'setAllowFileAccessFromFileURLs','setAllowUniversalAccessFromFileURLs',
                    'setUserAgentString','setDatabaseEnabled','setLoadWithOverviewMode','setUseWideViewPort','setCacheMode'):
            # Remember the request only. Surface never runs an active web context.
            view.fields[name] = args[1]
            return
        if name=='getJavaScriptEnabled':
            return 0
    if owner!='Landroid/webkit/WebView;':
        return NotImplemented
    if name in ('setLayerType','setScrollBarStyle','setVerticalScrollBarEnabled',
                'setHorizontalScrollBarEnabled','setOverScrollMode'):
        view.fields[name] = args[1]
        return
    if name in ('onPause','onResume'):
        view.fields['paused'] = name=='onPause'
        return
    if name=='getSettings':
        return view.fields.setdefault('settings',Widget('WebSettings'))
    if name in ('setWebViewClient','setWebChromeClient'):
        view.fields[name] = args[1]
        return
    if name=='addJavascriptInterface':
        # No bridge to guest methods is exposed by the static reader.
        view.fields.setdefault('interfaceNames',set()).add(args[2])
        return
    if not isinstance(view,Widget):
        return NotImplemented  # Static WebView methods are handled with the platform's other calls.
    history = view.fields.setdefault('history',[])
    position = view.fields.get('position',-1)
    if name in ('canGoBack','canGoForward','canGoBackOrForward'):
        step = -1 if name=='canGoBack' else 1 if name=='canGoForward' else args[1]
        return int(0<=position+step<len(history))
    if name in ('goBack','goForward','goBackOrForward'):
        step = -1 if name=='goBack' else 1 if name=='goForward' else args[1]
        if 0<=position+step<len(history):
            show(view,position+step)
        return
    if name=='getUrl':
        return history[position]['url'] if history else 0
    if name=='getTitle':
        return history[position]['url'] if history else 0  # Static pages expose no parsed title.
    if name=='clearHistory':
        if history:
            view.fields['history'] = [history[position]]
            view.fields['position'] = 0
        return
    if name in ('reload','stopLoading'):
        return  # A static page is already complete.
    if name=='loadUrl' and isinstance(args[1],str) and urlsplit(args[1]).scheme in ('http','https'):
        # The app's own WebViewClient may answer first (WebViewAssetLoader serves APK assets this way).
        # Otherwise nothing is fetched, and a phone without network shows the error page.
        answer = intercept(guest,view,args[1])
        if answer is None:
            visit(view,args[1],OFFLINE.format(url=args[1][:200]),True)
        else:
            visit(view,args[1],_text(*answer),False)
        guest.custom_ui = True
        return
    if name=='loadUrl':
        data = _asset(guest,args[1])
        mime = 'text/html'
    elif name in ('loadData','loadDataWithBaseURL'):
        data,mime,encoding = args[1:4] if name=='loadData' else args[2:5]
        if len(data)>LIMIT:
            raise ValueError('WebView document exceeds static text limit')
        if name=='loadData':
            data = b64decode(data,validate=True) if encoding=='base64' else unquote(data)
        mime = (mime or 'text/html').split(';')[0].strip().lower()
    else:
        return NotImplemented
    url = args[1] if name=='loadUrl' else (args[1] or 'about:blank') if name=='loadDataWithBaseURL' else 'data:'+mime
    visit(view,url,_text(data,mime),False)
    guest.custom_ui = True


WEBVIEW = 'Landroid/webkit/WebView;'
REQUEST = 'Landroid/webkit/WebResourceRequest;'
RESPONSE = 'Landroid/webkit/WebResourceResponse;'


def intercept(guest, view, url):
    """Offer the main-frame request to the app's shouldInterceptRequest. Returns (data, mime) or None."""
    client = view.fields.get('setWebViewClient')
    if not isinstance(client,Widget):
        return None
    request = Widget(REQUEST,fields={'url':url})
    from .android_dispatch import override
    missing = object()
    response = None
    for params,argument in (((WEBVIEW,REQUEST),request),((WEBVIEW,'Ljava/lang/String;'),url)):
        response = override(guest,client,'shouldInterceptRequest',RESPONSE,params,[view,argument],0,default=missing)
        if response is not missing:
            break
    else:
        return None
    if not isinstance(response,Widget) or response.kind!=RESPONSE:
        return None
    stream = response.fields.get('data')
    if not isinstance(stream,Widget) or not isinstance(stream.fields.get('data'),(bytes,bytearray)):
        return None  # No body, or a stream the static reader cannot drain.
    mime = (response.fields.get('mime') or 'text/html').split(';')[0].strip().lower()
    return bytes(stream.fields['data'][stream.fields.get('pos',0):]),mime


def resource_call(guest, owner, name, args):
    """WebResourceRequest as the platform builds it, and WebResourceResponse as the app builds it."""
    obj = args[0] if args else None
    if owner==REQUEST and isinstance(obj,Widget) and 'url' in obj.fields:
        if name=='getUrl':
            return Widget('Uri',obj.fields['url'])
        return {'isForMainFrame':1,'isRedirect':0,'hasGesture':0,'getMethod':'GET',
                'getRequestHeaders':Widget('Ljava/util/HashMap;')}.get(name,NotImplemented)
    if owner==RESPONSE and isinstance(obj,Widget):
        if name=='<init>':
            # (mimeType, encoding, data) or (mimeType, encoding, status, reason, headers, data)
            obj.fields.update(mime=args[1],encoding=args[2],data=args[-1],
                              status=args[3] if len(args)==7 else 200)
            return None
        fields = {'getMimeType':'mime','getEncoding':'encoding','getData':'data','getStatusCode':'status'}
        if name in fields:
            return obj.fields.get(fields[name],0)
        if name.startswith('set') and len(args)==2:
            obj.fields[{'setMimeType':'mime','setEncoding':'encoding','setData':'data'}.get(name,name)] = args[1]
            return None
    return NotImplemented


def visit(view, url, text, offline):
    """A load adds a history entry after the current one and drops any forward entries."""
    history = view.fields.setdefault('history',[])
    position = view.fields.get('position',-1)
    del history[position+1:]
    history.append(dict(url=url,text=text,offline=offline))
    if len(history)>HISTORY_LIMIT:
        del history[0]
    show(view,len(history)-1)


def show(view, index):
    entry = view.fields['history'][index]
    view.fields['position'] = index
    view.text = entry['text']
    view.fields['static_html'] = True
    view.fields['offline'] = entry['offline']
