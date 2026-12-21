"""LoaderManager and Loader: a loader starts when initLoader creates it, and its result reaches onLoadFinished.

An AsyncTaskLoader's loadInBackground runs as AsyncTask work does in the session: after onCreate
returns during launch, otherwise at once. A CursorLoader queries the session's content resolver.
"""
from .native import Widget
from .android_dispatch import override

MANAGERS = ('Landroid/app/LoaderManager;','Landroidx/loader/app/LoaderManager;',
            'Landroid/support/v4/app/LoaderManager;')
LOADERS = ('Landroid/content/Loader;','Landroid/content/AsyncTaskLoader;','Landroid/content/CursorLoader;',
           'Landroidx/loader/content/Loader;','Landroidx/loader/content/AsyncTaskLoader;',
           'Landroidx/loader/content/CursorLoader;','Landroid/support/v4/content/Loader;',
           'Landroid/support/v4/content/AsyncTaskLoader;','Landroid/support/v4/content/CursorLoader;')
LOADER_LIMIT = 32
ENTRY = {'getLoaderManager','getSupportLoaderManager'}


def manager(vm, owner):
    return owner.fields.setdefault('loaders',Widget('LoaderManager',fields={'entries':{}}))


def package(loader_kind, vm):
    """The Loader class family (platform, androidx or support) a loader belongs to."""
    for base in LOADERS:
        if vm.is_kind(loader_kind,base):
            return base.rsplit('/',1)[0]
    return 'Landroid/content'


def start(vm, loader, depth):
    loader.fields.update(started=True,reset=False)
    override(vm,loader,'onStartLoading','V',(),[],depth)


def force_load(vm, loader, depth):
    """Run loadInBackground as background work, then deliver its result."""
    loader.fields['loading'] = loader.fields.get('loading',0)+1
    serial = loader.fields['loading']

    def finish():
        if loader.fields.get('loading')!=serial or loader.fields.get('reset'):
            return  # A newer load or a reset replaced this one.
        base = package(loader.kind,vm)
        result = override(vm,loader,'loadInBackground','Ljava/lang/Object;',(),[],depth,None)
        if result is None and vm.is_kind(loader.kind,base+'/CursorLoader;'):
            result = cursor(vm,loader,depth)
        result = 0 if result is None else result
        if not deliver_override(vm,loader,result,depth):
            deliver(vm,loader,result,depth)
    if getattr(vm,'launching',0):
        vm.after_launch.append(finish)
    else:
        finish()


def deliver_override(vm, loader, result, depth):
    """A guest deliverResult runs first; it hands the result on with super.deliverResult."""
    owner = loader.kind
    for _ in range(32):
        if (owner,'deliverResult','V',('Ljava/lang/Object;',)) in vm.code:
            override(vm,loader,'deliverResult','V',('Ljava/lang/Object;',),[result],depth)
            return True
        if owner not in vm.parents:
            return False
        owner = vm.parents[owner]
    return False


def deliver(vm, loader, result, depth):
    loader.fields['data'] = result
    callbacks = loader.fields.get('callbacks')
    if loader.fields.get('started') and isinstance(callbacks,Widget):
        base = package(loader.kind,vm)
        override(vm,callbacks,'onLoadFinished','V',(base+'/Loader;','Ljava/lang/Object;'),[loader,result],depth)


def cursor(vm, loader, depth):
    resolver = vm.application.fields.setdefault('resolver',Widget('ContentResolver'))
    values = loader.fields.get('query',(0,0,0,0,0))
    try:
        return vm.bridge('Landroid/content/ContentResolver;','query',[resolver,*values],depth)
    except ValueError:
        return 0  # No provider answers this URI in the session.


def init_loader(vm, manager_widget, name, args, depth):
    entries = manager_widget.fields.setdefault('entries',{})
    ident,bundle,callbacks = args[1:4]
    loader = entries.get(ident)
    if loader is not None and name=='initLoader':
        loader.fields['callbacks'] = callbacks
        if 'data' in loader.fields:
            deliver(vm,loader,loader.fields['data'],depth)  # An existing loader reports its last result again.
        return loader
    if len(entries)>=LOADER_LIMIT and ident not in entries:
        raise ValueError('Too many guest loaders')
    if loader is not None:
        reset(vm,loader,depth)
    loader = override(vm,callbacks,'onCreateLoader',package_hint(vm,callbacks)+'/Loader;',
                      ('I','Landroid/os/Bundle;'),[ident,bundle],depth,0)
    if not isinstance(loader,Widget):
        from .dalvik import GuestException
        raise GuestException('Ljava/lang/IllegalArgumentException;','Object returned from onCreateLoader must not be null')
    loader.fields.update(id=ident,callbacks=callbacks)
    entries[ident] = loader
    start(vm,loader,depth)
    return loader


def package_hint(vm, callbacks):
    """onCreateLoader returns the Loader of the callbacks' own family."""
    owner = callbacks.kind
    for _ in range(32):
        for base in ('Landroidx/loader/content','Landroid/support/v4/content','Landroid/content'):
            if (owner,'onCreateLoader',base+'/Loader;',('I','Landroid/os/Bundle;')) in vm.code:
                return base
        if owner not in vm.parents:
            break
        owner = vm.parents[owner]
    return 'Landroid/content'


def reset(vm, loader, depth):
    override(vm,loader,'onReset','V',(),[],depth)
    loader.fields.update(reset=True,started=False)
    loader.fields.pop('data',None)


def loader_call(vm, loader, name, args, depth):
    if name=='<init>':
        loader.fields['context'] = args[1] if len(args)>1 else 0
        if len(args)>=7:  # CursorLoader(context, uri, projection, selection, selectionArgs, sortOrder)
            loader.fields['query'] = tuple(args[2:7])
        return None
    if name in ('forceLoad','onForceLoad'):
        force_load(vm,loader,depth)
        return None
    if name=='startLoading':
        start(vm,loader,depth)
        return None
    if name=='deliverResult':
        deliver(vm,loader,args[1],depth)
        return None
    if name=='onContentChanged':
        if loader.fields.get('started'):
            force_load(vm,loader,depth)
        else:
            loader.fields['changed'] = True
        return None
    if name=='takeContentChanged':
        changed = loader.fields.pop('changed',False)
        return int(changed)
    if name in ('stopLoading','cancelLoad','abandon','commitContentChanged','rollbackContentChanged'):
        if name=='stopLoading':
            loader.fields['started'] = False
        return 0 if name=='cancelLoad' else None
    if name=='reset':
        reset(vm,loader,depth)
        return None
    if name in ('getId','getContext','isStarted','isReset','isAbandoned'):
        return {'getId':loader.fields.get('id',0),'getContext':loader.fields.get('context',0),
                'isStarted':int(loader.fields.get('started',False)),'isReset':int(loader.fields.get('reset',True)),
                'isAbandoned':0}[name]
    if name in ('onStartLoading','onStopLoading','onReset','onAbandon','onCanceled','setUpdateThrottle'):
        return None
    if name=='loadInBackground' and vm.is_kind(loader.kind,package(loader.kind,vm)+'/CursorLoader;'):
        return cursor(vm,loader,depth)
    return NotImplemented


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if name in ENTRY and isinstance(obj,Widget):
        return manager(vm,obj)
    if owner in MANAGERS and name=='getInstance' and isinstance(obj,Widget):
        return manager(vm,obj)  # LoaderManager.getInstance(owner)
    if isinstance(obj,Widget) and obj.kind=='LoaderManager':
        entries = obj.fields.setdefault('entries',{})
        if name in ('initLoader','restartLoader'):
            return init_loader(vm,obj,name,args,depth)
        if name=='getLoader':
            return entries.get(args[1],0)
        if name=='destroyLoader':
            loader = entries.pop(args[1],None)
            if isinstance(loader,Widget):
                callbacks = loader.fields.get('callbacks')
                if isinstance(callbacks,Widget):
                    override(vm,callbacks,'onLoaderReset','V',(package(loader.kind,vm)+'/Loader;',),[loader],depth)
                reset(vm,loader,depth)
            return None
        if name=='hasRunningLoaders':
            return 0
        return NotImplemented
    if isinstance(obj,Widget) and any(vm.is_kind(obj.kind,base) or owner==base for base in LOADERS):
        return loader_call(vm,obj,name,args,depth)
    return NotImplemented
