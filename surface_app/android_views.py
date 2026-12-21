"""Additional Android widget, window and resource operations."""
from .native import Widget


EDITABLE = 'Landroid/text/Editable;'
EDITABLE_OWNERS = {EDITABLE,'Landroid/text/SpannableStringBuilder;','Ljava/lang/CharSequence;','Landroid/text/Spannable;',
                   'Ljava/lang/Object;','Ljava/lang/Appendable;'}


def edit_text(vm,view,name,args):
    text = view.text
    def chars(value):
        return value if isinstance(value,str) else vm.text(value)
    def bounds(start,end):
        if not 0<=start<=end<=len(text):
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/IndexOutOfBoundsException;',f'start {start}, end {end}, length {len(text)}')
    if name=='toString':
        return text
    if name=='length':
        return len(text)
    if name=='charAt':
        bounds(args[1],args[1]+1)
        return ord(text[args[1]])
    if name=='subSequence':
        bounds(args[1],args[2])
        return text[args[1]:args[2]]
    if name in ('clear','clearSpans'):
        if name=='clear':
            view.text = ''
        return
    if name=='append':
        piece = chars(args[1]) if not isinstance(args[1],int) else chr(args[1])
        if len(args)==4:
            piece = piece[args[2]:args[3]]
        view.text = text+piece
        return args[0]
    if name in ('insert','delete','replace'):
        start = args[1]
        end = start if name=='insert' else args[2]
        bounds(start,end)
        piece = '' if name=='delete' else chars(args[2] if name=='insert' else args[3])
        if name=='replace' and len(args)==6:
            piece = piece[args[4]:args[5]]
        view.text = text[:start]+piece+text[end:]
        return args[0]
    if name in ('setFilters','setSpan','removeSpan'):
        return
    if name=='getFilters':
        return []
    if name=='getSpans':
        return []
    if name in ('getSpanStart','getSpanEnd'):
        return -1  # Spans are not kept, so none is attached.
    if name=='getSpanFlags':
        return 0
    if name=='nextSpanTransition':
        return args[2]
    if name in ('equals','hashCode'):
        return int(args[1] is args[0]) if name=='equals' else id(view)&0x7fffffff
    raise ValueError('Unsupported Android method '+EDITABLE+'.'+name)


SPANNABLE = 'Landroid/text/SpannableString;'
SPANNABLE_OWNERS = {SPANNABLE,'Landroid/text/Spannable;','Landroid/text/Spanned;','Ljava/lang/CharSequence;',
                    'Ljava/lang/Object;','Landroid/text/SpannableStringInternal;'}
SPANNABLE_READS = {'toString','length','charAt','subSequence','setSpan','removeSpan','getSpans','equals','hashCode',
                   'getSpanStart','getSpanEnd','getSpanFlags','nextSpanTransition'}


def spannable(vm, owner, name, args):
    """SpannableString and the Spannable and Editable factories: text whose spans are not drawn."""
    obj = args[0] if args else None
    if owner in ('Landroid/text/Spannable$Factory;','Landroid/text/Editable$Factory;'):
        if name=='getInstance':
            return Widget(owner)
        if name=='newSpannable':
            return Widget(SPANNABLE,vm.text(args[1]))
        if name=='newEditable':
            return Widget(EDITABLE,fields={'view':Widget('EditText',vm.text(args[1]))})
    if owner==SPANNABLE and name=='<init>' and isinstance(obj,Widget):
        obj.text = vm.text(args[1])
        return None
    if owner==SPANNABLE and name=='valueOf':
        return Widget(SPANNABLE,vm.text(obj))
    if isinstance(obj,Widget) and obj.kind==SPANNABLE and owner in SPANNABLE_OWNERS and name in SPANNABLE_READS:
        return edit_text(vm,obj,name,args)
    return NotImplemented


ANIMATOR_CALLS = {'getDisplayedChild','setDisplayedChild','showNext','showPrevious','getCurrentView','getNextView',
                  'reset','setInAnimation','setOutAnimation','getInAnimation','getOutAnimation','setAnimateFirstView',
                  'startFlipping','stopFlipping','isFlipping','setFlipInterval','setAutoStart','isAutoStart'}


def is_animator(vm,view):
    from .android_compat import widget_is
    kind = view.kind
    return (widget_is(kind,'ViewAnimator') or widget_is(kind.rsplit('/',1)[-1].rstrip(';'),'ViewAnimator')
            and kind.startswith('Landroid/widget/')
            or any(vm.is_kind(kind,'Landroid/widget/'+base+';') for base in ('ViewAnimator','ViewSwitcher','ViewFlipper')))


def show_only(view,index):
    """ViewAnimator.showOnly: the displayed child is VISIBLE and the others GONE."""
    view.fields['displayed'] = index
    for i,child in enumerate(view.children):
        child.visible = i==index


def settle_views(vm,root):
    """After inflation each ViewAnimator shows its first child only, and SearchViews hold their parts."""
    pending = [root]
    for _ in range(4096):
        if not pending:
            return
        view = pending.pop()
        if is_animator(vm,view) and 'displayed' not in view.fields:
            show_only(view,0)
        if view.kind=='SearchView':
            from .android_search import build
            build(view)
            continue  # Its parts are the platform's own.
        pending.extend(view.children)
    raise ValueError('Invalid Android view tree')


def animator(view,name,args):
    count = len(view.children)
    index = view.fields.get('displayed',0)
    if name=='getDisplayedChild':
        return index
    if name in ('setDisplayedChild','showNext','showPrevious'):
        wanted = args[1] if name=='setDisplayedChild' else index+(1 if name=='showNext' else -1)
        if count:
            # Out-of-range indexes wrap around, as setDisplayedChild does.
            show_only(view,0 if wanted>=count else count-1 if wanted<0 else wanted)
        return
    if name=='getCurrentView':
        return view.children[index] if 0<=index<count else 0
    if name=='getNextView':
        return view.children[(index+1)%count] if count==2 else 0
    if name=='reset':
        show_only(view,0)
        return
    if name in ('isFlipping','isAutoStart'):
        return int(bool(view.fields.get(name)))
    if name in ('startFlipping','stopFlipping'):
        view.fields['isFlipping'] = name=='startFlipping'  # Flips need frame time; none pass between steps.
        return
    if name=='setAutoStart':
        view.fields['isAutoStart'] = bool(args[1])
        return
    if name.startswith('get'):
        return view.fields.get(name,0)
    view.fields['get'+name[3:]] = args[1] if len(args)>1 else None
    return


ADAPTER_CALLS = {'add','insert','remove','getCount','getItem','getItemId','getPosition','isEmpty','sort',
                 'notifyDataSetChanged','notifyDataSetInvalidated','setNotifyOnChange','hasStableIds',
                 'getViewTypeCount','getItemViewType','areAllItemsEnabled','isEnabled','getContext'}


def array_adapter(vm, adapter, name, args, depth):
    from .java import array_item, array_value
    items = adapter.fields.setdefault('items',Widget('ListView')).children
    def bound(index, size):
        if not isinstance(index,int) or not 0<=index<size:
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/IndexOutOfBoundsException;',f'Index: {index}, Size: {len(items)}')
    if name=='add':
        items.append(array_item(args[1]))
        return None
    if name=='insert':
        bound(args[2],len(items)+1)
        items.insert(args[2],array_item(args[1]))
        return None
    if name=='remove':
        for i,item in enumerate(items):
            value = array_value(item)
            if value is args[1] or value==args[1] and isinstance(value,(str,int,float)):
                del items[i]
                break
        return None
    if name=='getCount':
        return len(items)
    if name=='isEmpty':
        return int(not items)
    if name=='getItem':
        bound(args[1],len(items))
        return array_value(items[args[1]])
    if name=='getItemId':
        return args[1]
    if name=='getPosition':
        return next((i for i,item in enumerate(items) if array_value(item) is args[1]
                     or isinstance(args[1],(str,int,float)) and array_value(item)==args[1]),-1)
    if name=='sort':
        from .android_more import comparator_sort
        comparator_sort(vm,items,args[1],depth)  # A stable sort, as List.sort is.
        return None
    if name in ('notifyDataSetChanged','notifyDataSetInvalidated','setNotifyOnChange'):
        return None
    if name in ('hasStableIds','getItemViewType'):
        return 0
    if name=='getViewTypeCount':
        return 1
    if name in ('areAllItemsEnabled','isEnabled'):
        return 1
    if name=='getContext':
        return adapter.fields.get('context',0)
    return NotImplemented


ACCESSIBILITY = {'ImportantForAccessibility':0,'AccessibilityLiveRegion':0,'AccessibilityDelegate':0,
                 'AccessibilityPaneTitle':0,'AccessibilityTraversalBefore':-1,'AccessibilityTraversalAfter':-1,
                 'LabelFor':-1,'ScreenReaderFocusable':0,'AccessibilityHeading':0}


MARGINS = ('leftMargin','topMargin','rightMargin','bottomMargin')
MARGIN_CALLS = {'setMargins','getMarginStart','getMarginEnd','setMarginStart','setMarginEnd','isMarginRelative',
                'getLayoutDirection','setLayoutDirection','resolveLayoutDirection'}


class PublicFields(dict):
    """A platform object's public fields. App code reads them under its own subclass's name
    (DrawerLayout$LayoutParams.gravity), so a read that misses its exact key finds the field by name."""

    def get(self, key, default=None):
        if key in self:
            return self[key]
        if isinstance(key,tuple) and len(key)==3:
            for k,v in self.items():
                if isinstance(k,tuple) and len(k)==3 and k[1]==key[1]:
                    return v
        return default


def layout_params(view):
    """The LayoutParams a view inflated from XML carries, with its android:layout_gravity."""
    fields = PublicFields()
    if 'layoutGravity' in view.fields:
        fields[('Landroid/widget/FrameLayout$LayoutParams;','gravity','I')] = view.fields['layoutGravity']
    return Widget('LayoutParams',fields=fields)


def contains(view, target, limit=4096):
    """Whether target is view or one of its descendants."""
    pending = [view]
    while pending and limit:
        current = pending.pop()
        if current is target:
            return True
        pending.extend(child for child in current.children if isinstance(child,Widget))
        limit -= 1
    return False


def public_field(obj, name, value=None, store=False):
    """Read or write a public platform field however the app's code keys it (any declaring class)."""
    key = next((k for k in obj.fields if isinstance(k,tuple) and len(k)==3 and k[1]==name),None)
    if store:
        obj.fields[key or ('Landroid/view/ViewGroup$MarginLayoutParams;',name,'I')] = value
        return None
    return obj.fields.get(key,0) if key else 0


def margins(obj, name, args):
    # Left-to-right only: start is left and end is right unless set relative.
    if name=='setMargins':
        for field,value in zip(MARGINS,args[1:5]):
            public_field(obj,field,value,True)
        return None
    if name in ('setMarginStart','setMarginEnd'):
        obj.fields['relative'+name[9:]] = args[1]
        return None
    if name in ('getMarginStart','getMarginEnd'):
        relative = obj.fields.get('relative'+name[9:])
        if relative is not None:
            return relative
        return public_field(obj,'leftMargin' if name=='getMarginStart' else 'rightMargin')
    if name=='isMarginRelative':
        return int('relativeStart' in obj.fields or 'relativeEnd' in obj.fields)
    if name=='getLayoutDirection':
        return 0
    return None


def invoke(vm,owner,name,args,depth):
    obj = args[0] if args else None
    if name=='getWindowVisibleDisplayFrame' and isinstance(args[1],Widget):
        # The whole 390x844 window: no soft keyboard or system bar covers it in the session.
        for side,value in zip(('left','top','right','bottom'),(0,0,390,844)):
            args[1].fields['Landroid/graphics/Rect;',side,'I'] = value
        return None
    if name in MARGIN_CALLS and isinstance(obj,Widget) and owner.endswith('LayoutParams;'):
        return margins(obj,name,args)
    if isinstance(obj,Widget) and name[3:] in ACCESSIBILITY and name[:3] in ('get','set') or (
            isinstance(obj,Widget) and name[:2]=='is' and name[2:] in ACCESSIBILITY):
        # Stored for the app to read back; no screen reader runs in the session.
        prop = name[2:] if name.startswith('is') else name[3:]
        if name.startswith('set') and len(args)==2:
            obj.fields['a11y'+prop] = args[1]
            return None
        if len(args)==1 and not name.startswith('set'):
            return obj.fields.get('a11y'+prop,ACCESSIBILITY[prop])
    if name in ANIMATOR_CALLS and isinstance(obj,Widget) and is_animator(vm,obj):
        return animator(obj,name,args)
    if owner=='Landroid/graphics/Color;' and name=='HSVToColor':
        from colorsys import hsv_to_rgb
        from .dalvik import as_float
        from .native import signed
        h,s,v = map(as_float,args[-1])
        r,g,b = (round(255*c) for c in hsv_to_rgb((h%360)/360,min(1,max(s,0)),min(1,max(v,0))))
        return signed(((args[0] if len(args)==2 else 255)<<24)|(r<<16)|(g<<8)|b)
    if name=='setItemChecked':
        checked = obj.fields.setdefault('checkedItems',set())
        if args[2]:
            if obj.fields.get('setChoiceMode')==1:
                checked.clear()
            checked.add(args[1])
        else:
            checked.discard(args[1])
        return
    if name=='getCheckedItemPosition':
        return next(iter(obj.fields.get('checkedItems',())),-1)
    if name=='addOnLayoutChangeListener':
        obj.fields.setdefault('onLayoutChange',[]).append(args[1])
        return
    if name=='setEmptyView':
        obj.fields['emptyView'] = args[1]
        args[1].visible = not obj.children
        return
    if owner=='Landroid/view/View$MeasureSpec;':
        if name=='makeMeasureSpec':
            spec = (args[0]&0x3fffffff)|(args[1]&0xc0000000)
            return spec-(1<<32) if spec>=1<<31 else spec
        if name in ('getSize','getMode'):
            value = args[0]&0x3fffffff if name=='getSize' else args[0]&0xc0000000
            return value-(1<<32) if value>=1<<31 else value
    if name=='measure' and len(args)==3 and isinstance(obj,Widget):
        # No content measurement: a guest onMeasure decides, otherwise the spec's size (0 when unspecified).
        from .android_dispatch import override
        obj.fields.pop('measured',None)
        override(vm,obj,'onMeasure','V',('I','I'),[args[1],args[2]],depth)
        if 'measured' not in obj.fields:
            obj.fields['measured'] = tuple(0 if spec&0xc0000000==0 else spec&0x3fffffff for spec in args[1:3])
        return
    if name=='setMeasuredDimension' and isinstance(obj,Widget):
        obj.fields['measured'] = (args[1],args[2])
        return
    if name in ('getMeasuredWidth','getMeasuredHeight') and 'measured' in obj.fields:
        return obj.fields['measured'][name.endswith('Height')]
    if name in ('getWidth','getHeight','getMeasuredWidth','getMeasuredHeight') and owner!='Landroid/view/Display;':
        return obj.fields.get('width' if name.endswith('Width') else 'height',0)
    if name=='indexOfChild':
        return obj.children.index(args[1]) if args[1] in obj.children else -1
    if name=='setPadding':
        obj.fields['padding'] = args[1:5]
        return
    if name in ('getPaddingLeft','getPaddingTop','getPaddingRight','getPaddingBottom'):
        return obj.fields.get('padding',[0]*4)[('Left','Top','Right','Bottom').index(name[10:])]
    if name=='setTextSize':
        obj.fields['textSize'] = args[-1]
        return
    if name=='getTextSize':
        from .dalvik import as_float
        return as_float(obj.fields['textSize']) if 'textSize' in obj.fields else 16.0
    if name=='clear' and vm.is_kind(owner,'Landroid/widget/ArrayAdapter;'):
        obj.fields['items'].children.clear()
        return
    if owner=='Landroid/graphics/Path;':
        if name in ('moveTo','lineTo','quadTo','cubicTo','close','arcTo','addCircle','addRect'):
            obj.fields.setdefault('path',[]).append((name,args[1:]))
            return
        if name in ('reset','rewind'):
            obj.fields['path'] = []
            return
    if name in ('isAttachedToWindow','isShown','isLaidOut') and isinstance(obj,Widget):
        # Attached: in the window's view tree. Shown: attached, and it and every ancestor visible.
        # Laid out: attached, since the first frame lays the window out before any input arrives.
        stack = [(vm.root,vm.root.visible)]
        for _ in range(4096):
            if not stack:
                return 0
            view,shown = stack.pop()
            if view is obj:
                return int(shown) if name=='isShown' else 1
            stack.extend((child,shown and child.visible) for child in view.children)
        raise ValueError('Invalid Android view tree')
    if name=='getEditableText' and isinstance(obj,Widget):
        from .android_compat import TEXT_ENTRY
        editable = (obj.fields.get('editable') or obj.kind in TEXT_ENTRY
                    or any(vm.is_kind(obj.kind,'Landroid/widget/'+kind+';') for kind in TEXT_ENTRY))
        # A plain TextView holds no Editable. An EditText's Editable edits the view's own text.
        return Widget(EDITABLE,fields={'view':obj}) if editable else 0
    if owner in EDITABLE_OWNERS and isinstance(obj,Widget) and 'view' in obj.fields:
        return edit_text(vm,obj.fields['view'],name,args)
    if owner.startswith('Landroid/text/') or isinstance(obj,Widget) and obj.kind==SPANNABLE:
        value = spannable(vm,owner,name,args)
        if value is not NotImplemented:
            return value
    if name=='getParent':
        stack = [vm.root]
        for _ in range(512):
            if not stack:
                return 0
            view = stack.pop()
            if obj in view.children:
                return view
            stack.extend(view.children)
        raise ValueError('Invalid Android view tree')
    if name=='registerForContextMenu':
        args[1].fields['contextMenu'] = obj
        return
    if name=='showSoftInput' and owner=='Landroid/view/inputmethod/InputMethodManager;':
        vm.window.fields['focus'] = args[1]
        return 0
    if name=='spec' and owner=='Landroid/widget/GridLayout;':
        return Widget('Spec',fields={'args':args})
    if name in ADAPTER_CALLS and isinstance(obj,Widget) and (owner=='Landroid/widget/ArrayAdapter;'
                                                         or vm.is_kind(owner,'Landroid/widget/ArrayAdapter;')):
        return array_adapter(vm,obj,name,args,depth)
    if owner=='Landroid/text/Html;' and name=='fromHtml':
        from .android_webview import _text
        return _text(obj,'text/html')
    if name=='getViewTreeObserver':
        return obj.fields.setdefault('observer',Widget('ViewTreeObserver'))
    if owner=='Landroid/view/ViewTreeObserver;':
        if name=='addOnGlobalLayoutListener':
            obj.fields.setdefault('layout',[]).append(args[1])
            vm.layout_observers.add(obj)
            return
        if name in ('removeGlobalOnLayoutListener','removeOnGlobalLayoutListener'):
            if args[1] in obj.fields.get('layout',[]):
                obj.fields['layout'].remove(args[1])
            return
    if name=='requestFocus':
        if not obj.visible or not obj.fields.get('enabled',True):
            return 0
        vm.window.fields['focus'] = obj
        return 1
    if name in ('offsetDescendantRectToMyCoords','offsetRectIntoDescendantCoords') and len(args)==3:
        return None  # Views have no layout positions in the session, so every offset is zero.
    if name=='isLayoutRequested' and len(args)==1:
        return 0  # Each frame finishes its layout before the next input.
    if name=='isInTouchMode' and len(args)==1:
        return 1  # Every session input is a touch.
    if name in ('hasFocus','isFocused','findFocus') and isinstance(obj,Widget) and len(args)==1:
        focus = vm.window.fields.get('focus')
        inside = isinstance(focus,Widget) and contains(obj,focus)
        if name=='findFocus':
            return focus if inside else 0
        return int(focus is obj if name=='isFocused' else inside)
    if name=='performClick':
        if not obj.handler:
            return 0
        vm.dispatch(obj,obj.handler)
        return 1
    if name=='getRootView':
        return vm.root
    if name=='getLayoutParams':
        if 'params' not in obj.fields:
            obj.fields['params'] = layout_params(obj)
        return obj.fields['params']
    if name in ('setFakeBoldText','setThumbTintList','setLayerGravity','setPathEffect','setLayerInset','setLayerSize','setProgressTintList','setThumbOffset','setIndeterminateTintList','setLayerType','setShadowLayer','setColumnCount','setRowCount','setScaleX','setScaleY','setDropDownViewResource',
                'setFontFeatureSettings','setSubtitle'):
        obj.fields[name] = args[1]
        return
    if name=='getBackground':
        return obj.fields.setdefault('background',Widget('ColorDrawable',background=obj.background))
    if name=='getFont' and owner=='Landroid/content/res/Resources;':
        return Widget('Typeface',fields={'resource':args[1]})
    if name=='show' and owner in ('Landroid/app/Dialog;','Landroid/app/AlertDialog;'):
        vm.dialog = obj
        vm.back = vm.back_stack
        return
    if owner=='Landroid/graphics/Bitmap;' and name=='eraseColor':
        obj.background = f'#{args[1]&0xffffff:06x}'
        return
    return NotImplemented
