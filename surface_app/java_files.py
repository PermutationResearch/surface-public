"""App-private files: an in-memory tree under the app's data directory that lasts for the session.

Nothing reaches the host disk. Writes outside /data/user/0/<package> are refused as Android refuses
them (EACCES), and external storage stays unmounted. The store is capped in entries and bytes.
"""
import time

from .native import Widget

FILE = 'Ljava/io/File;'
FILE_OUT = 'Ljava/io/FileOutputStream;'
FILE_IN = 'Ljava/io/FileInputStream;'
FILE_WRITER = 'Ljava/io/FileWriter;'
FILE_READER = 'Ljava/io/FileReader;'
STREAM_WRITERS = ('Ljava/io/OutputStreamWriter;','Ljava/io/PrintWriter;','Ljava/io/PrintStream;')
WRITERS = (FILE_WRITER,'Ljava/io/Writer;','Ljava/io/BufferedWriter;')+STREAM_WRITERS
OUTPUTS = (FILE_OUT,'Ljava/io/OutputStream;','Ljava/io/BufferedOutputStream;','Ljava/io/FilterOutputStream;')
BYTE_LIMIT = 8<<20
ENTRY_LIMIT = 4096
CONTEXT_CALLS = {'getFilesDir','getCacheDir','getNoBackupFilesDir','getCodeCacheDir','getDataDir','getDir',
                 'getFileStreamPath','openFileOutput','openFileInput','fileList','deleteFile'}
MODE_APPEND = 0x8000


def error(kind, message):
    from .dalvik import GuestException
    return GuestException('Ljava/io/'+kind+';',message)


def root(vm):
    from .android_services import data_dir
    return data_dir(vm)


def tree(vm):
    return vm.application.fields.setdefault('fileStore',{'files':{},'dirs':set(),'times':{}})


def normal(path):
    if not isinstance(path,str):
        return None
    parts = []
    for part in path.split('/'):  # Android's working directory is /, so a relative path starts there.
        if part=='..':
            if parts:
                parts.pop()
        elif part not in ('','.'):
            parts.append(part)
    return '/'+'/'.join(parts)


def path_of(value, child=None):
    base = value.text if isinstance(value,Widget) else value
    if not isinstance(base,str):
        return None
    return normal(base+'/'+child if isinstance(child,str) else base)


def writable(vm, path):
    home = root(vm)
    return path.startswith(home+'/')


def database(vm, path):
    """A database the app opened is a file in its databases/ directory."""
    prefix = root(vm)+'/databases/'
    return path.startswith(prefix) and path[len(prefix):] in vm.application.fields.get('databases',{})


def is_dir(vm, path):
    store = tree(vm)
    return (path in store['dirs'] or path=='/' or root(vm).startswith(path+'/') or path==root(vm)
            or path==root(vm)+'/databases' and bool(vm.application.fields.get('databases')))


def exists(vm, path):
    return path in tree(vm)['files'] or is_dir(vm,path) or database(vm,path)


def touch(store, path):
    store['times'][path] = time.time_ns()//1_000_000


def room(store, extra_entries=0, extra_bytes=0):
    if len(store['files'])+len(store['dirs'])+extra_entries>ENTRY_LIMIT or sum(
            len(data) for data in store['files'].values())+extra_bytes>BYTE_LIMIT:
        raise error('IOException','No space left on device')


def make_dir(vm, path, parents):
    store = tree(vm)
    if exists(vm,path) or not writable(vm,path):
        return 0
    parent = path.rpartition('/')[0] or '/'
    if not is_dir(vm,parent):
        if not parents or not make_dir(vm,parent,True):
            return 0
    room(store,1)
    store['dirs'].add(path)
    touch(store,path)
    return 1


def known_dir(vm, name):
    """A directory the platform creates when the app asks for it."""
    path = root(vm)+'/'+name
    tree(vm)['dirs'].add(path)
    return Widget(FILE,path)


def open_out(vm, path, append):
    store = tree(vm)
    parent = path.rpartition('/')[0] or '/'
    if path is None or not writable(vm,path) or path in store['dirs'] or not is_dir(vm,parent):
        reason = 'Is a directory' if path in store['dirs'] else 'No such file or directory' if path and writable(
            vm,path) else 'Permission denied'
        raise error('FileNotFoundException',f'{path}: open failed: '+reason)
    if path not in store['files']:
        room(store,1)
        store['files'][path] = bytearray()
    elif not append:
        store['files'][path].clear()
    touch(store,path)
    return path


def output(vm, obj, path):
    """Fields of a byte stream that writes to a file. Wrapping streams copy them."""
    obj.fields.update(file=path,fileStore=tree(vm))
    return obj


def append_bytes(stream, chunk):
    store,path = stream.fields['fileStore'],stream.fields['file']
    if path not in store['files']:
        raise error('IOException','Stream closed')  # The file was deleted while open.
    room(store,0,len(chunk))
    store['files'][path].extend(chunk)
    touch(store,path)


def open_in(vm, path):
    store = tree(vm)
    if path not in store['files']:
        reason = 'Is a directory' if path and is_dir(vm,path) else 'No such file or directory'
        raise error('FileNotFoundException',f'{path}: open failed: '+reason)
    return bytes(store['files'][path])


def as_input(obj, data):
    """The session's InputStream model, which readers and asset streams share."""
    obj.kind = 'InputStream'
    obj.fields.clear()
    obj.fields.update(data=data,pos=0)
    return obj


def listing(vm, path):
    store = tree(vm)
    prefix = path.rstrip('/')+'/'
    databases = [root(vm)+'/databases/'+name for name in vm.application.fields.get('databases',{})]
    names = {entry[len(prefix):].split('/',1)[0] for entry in (*store['files'],*store['dirs'],*databases)
             if entry.startswith(prefix)}
    if root(vm).startswith(prefix):
        names.add(root(vm)[len(prefix):].split('/',1)[0])
    return sorted(names)


def file_call(vm, obj, name, args, depth=0):
    path = path_of(obj)
    if path is None:
        return NotImplemented
    store = tree(vm)
    if name=='exists':
        return int(exists(vm,path))
    if name=='isFile':
        return int(path in store['files'] or database(vm,path))
    if name=='isDirectory':
        return int(is_dir(vm,path))
    if name=='length':
        return len(store['files'].get(path,b''))
    if name=='lastModified':
        return store['times'].get(path,0)
    if name in ('canRead','canWrite'):
        return int(exists(vm,path) and (name=='canRead' or writable(vm,path)))
    if name=='createNewFile':
        if path in store['files'] or path in store['dirs']:
            return 0
        open_out(vm,path,False)
        return 1
    if name in ('mkdir','mkdirs'):
        return make_dir(vm,path,name=='mkdirs')
    if name=='delete':
        if path in store['files']:
            del store['files'][path]
        elif path in store['dirs'] and not listing(vm,path):
            store['dirs'].discard(path)
        else:
            return 0
        store['times'].pop(path,None)
        return 1
    if name in ('list','listFiles'):
        if not is_dir(vm,path):
            return 0  # Java returns null for a path that is not a directory.
        names = listing(vm,path)
        if len(args)>1 and args[1]:
            names = [child for child in names if accepts(vm,args[1],path,child,depth)]
        if name=='list':
            return names
        return [Widget(FILE,path.rstrip('/')+'/'+child) for child in names]
    if name=='renameTo':
        target = path_of(args[1])
        if not target or not writable(vm,target) or path not in store['files'] or not is_dir(
                vm,target.rpartition('/')[0] or '/') or target in store['dirs']:
            return 0
        store['files'][target] = store['files'].pop(path)
        store['times'][target] = store['times'].pop(path,0)
        return 1
    if name=='getPath':
        return obj.text
    if name=='setLastModified':
        if not exists(vm,path):
            return 0
        store['times'][path] = args[1]
        return 1
    if name in ('getFreeSpace','getUsableSpace'):
        return BYTE_LIMIT-sum(len(data) for data in store['files'].values())
    if name=='getTotalSpace':
        return BYTE_LIMIT
    return NotImplemented


def accepts(vm, rule, folder, child, depth):
    """FilenameFilter.accept(dir, name) or FileFilter.accept(file), run in the guest."""
    from .android_dispatch import override
    if vm.is_kind(rule.kind,'Ljava/io/FilenameFilter;'):
        return override(vm,rule,'accept','Z',('Ljava/io/File;','Ljava/lang/String;'),
                        [Widget(FILE,folder),child],depth,1)
    return override(vm,rule,'accept','Z',('Ljava/io/File;',),[Widget(FILE,folder.rstrip('/')+'/'+child)],depth,1)


def context_call(vm, name, args):
    if name in ('getFilesDir','getCacheDir','getNoBackupFilesDir','getCodeCacheDir'):
        return known_dir(vm,{'getFilesDir':'files','getCacheDir':'cache','getNoBackupFilesDir':'no_backup',
                             'getCodeCacheDir':'code_cache'}[name])
    if name=='getDataDir':
        return Widget(FILE,root(vm))
    if name=='getDir':
        if not isinstance(args[1],str) or '/' in args[1]:
            raise ValueError('Invalid Android directory name')
        return known_dir(vm,'app_'+args[1])
    if name in ('getFileStreamPath','openFileOutput','openFileInput','deleteFile'):
        if not isinstance(args[1],str) or '/' in args[1]:
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/IllegalArgumentException;',f'File {args[1]} contains a path separator')
        path = known_dir(vm,'files').text+'/'+args[1]
        if name=='getFileStreamPath':
            return Widget(FILE,path)
        if name=='deleteFile':
            return file_call(vm,Widget(FILE,path),'delete',[0])
        if name=='openFileOutput':
            return output(vm,Widget(FILE_OUT),open_out(vm,path,bool(args[2]&MODE_APPEND)))
        return as_input(Widget(FILE_IN),open_in(vm,path))
    if name=='fileList':
        return listing(vm,known_dir(vm,'files').text)
    return NotImplemented


def write_out(vm, obj, args):
    value = args[1]
    if isinstance(value,int) and len(args)==2:
        chunk = bytes([value&255])
    elif isinstance(value,(list,bytes,bytearray)):
        if len(args)>=4:
            start,count = args[2],args[3]
            if not 0<=start<=start+count<=len(value):
                from .dalvik import GuestException
                raise GuestException('Ljava/lang/IndexOutOfBoundsException;','Invalid byte range')
            value = value[start:start+count]
        chunk = bytes(item&255 for item in value)
    else:
        return NotImplemented
    append_bytes(obj,chunk)


def target_of(writer):
    while isinstance(writer,Widget) and 'sink' in writer.fields:
        writer = writer.fields['sink']
    return writer


def sync(vm, writer):
    """Mirror a file writer's text into its file after every write."""
    target = target_of(writer)
    if isinstance(target,Widget) and 'file' in target.fields and 'buffer' in target.fields:
        data = target.fields['base']+target.fields['buffer'].encode(target.fields.get('charset','utf-8'),'replace')
        store = tree(vm)
        if target.fields['file'] not in store['files']:
            raise error('IOException','Stream closed')
        room(store,0,len(data)-len(store['files'][target.fields['file']]))
        store['files'][target.fields['file']][:] = data
        touch(store,target.fields['file'])


def file_writer(vm, obj, owner, args):
    """FileWriter, or a PrintWriter/OutputStreamWriter over a file or a file stream: a text buffer mirrored into the file."""
    source = args[1] if len(args)>1 else None
    append = len(args)>2 and args[2] is not None and isinstance(args[2],int) and owner==FILE_WRITER and bool(args[2])
    if isinstance(source,Widget) and 'file' in source.fields:
        path = source.fields['file']  # A file stream already opened (and truncated or not) its file.
    elif isinstance(source,str) or isinstance(source,Widget) and source.kind==FILE:
        path = open_out(vm,path_of(source),append)
    else:
        return NotImplemented
    store = tree(vm)
    charset = args[2] if owner!=FILE_WRITER and len(args)>2 and isinstance(args[2],str) else 'utf-8'
    obj.fields.update(buffer='',file=path,base=bytes(store['files'][path]),charset=charset)
    return None


CHANNEL = 'Ljava/nio/channels/FileChannel;'
FILE_LOCK = 'Ljava/nio/channels/FileLock;'


def channel(stream):
    return stream.fields.setdefault('channel',Widget(CHANNEL,fields={'file':stream.fields['file'],'open':True}))


def channel_call(vm, obj, name, args):
    """FileChannel locks. The session is one process, so a lock is always granted at once."""
    if obj.kind==FILE_LOCK:
        if name in ('release','close'):
            obj.fields['valid'] = False
            return None
        if name=='isValid':
            return int(obj.fields['valid'] and obj.fields['channel'].fields['open'])
        if name=='channel':
            return obj.fields['channel']
        if name=='isShared':
            return int(obj.fields['shared'])
        return NotImplemented
    if name in ('lock','tryLock'):
        if not obj.fields['open']:
            from .dalvik import GuestException
            raise GuestException('Ljava/nio/channels/ClosedChannelException;','')
        shared = bool(args[-1]) if len(args)>=6 else False  # (position, size, shared); long positions take two slots.
        return Widget(FILE_LOCK,fields={'channel':obj,'valid':True,'shared':shared})
    if name=='close':
        obj.fields['open'] = False
        return None
    if name=='isOpen':
        return int(obj.fields['open'])
    if name=='size':
        return len(tree(vm)['files'].get(obj.fields['file'],b''))
    return NotImplemented


def invoke(vm, owner, name, args, depth=0):
    obj = args[0] if args else None
    if isinstance(obj,Widget) and obj.kind in (CHANNEL,FILE_LOCK):
        return channel_call(vm,obj,name,args)
    if name in CONTEXT_CALLS and isinstance(obj,Widget) and obj.kind not in (FILE,FILE_OUT,FILE_IN):
        return context_call(vm,name,args)
    if owner==FILE and isinstance(obj,Widget) and name!='<init>':
        return file_call(vm,obj,name,args,depth)
    if owner==FILE_OUT and name=='<init>':
        append = len(args)>2 and bool(args[2])
        output(vm,obj,open_out(vm,path_of(args[1]),append))
        return None
    if owner in ('Ljava/io/BufferedOutputStream;','Ljava/io/FilterOutputStream;') and name=='<init>' and isinstance(
            args[1],Widget) and 'file' in args[1].fields:
        output(vm,obj,args[1].fields['file'])  # Unbuffered here: bytes reach the file at once.
        return None
    if owner in OUTPUTS and isinstance(obj,Widget) and 'file' in obj.fields and 'buffer' not in obj.fields:
        if name=='write':
            return write_out(vm,obj,args)
        if name in ('flush','close','getFD'):
            return None
        if name=='getChannel':
            return channel(obj)
    if owner==FILE_IN and name=='<init>' and isinstance(obj,Widget):
        as_input(obj,open_in(vm,path_of(args[1])))
        return None
    if owner==FILE_READER and name=='<init>' and isinstance(obj,Widget):
        data = open_in(vm,path_of(args[1]))
        obj.fields.update(text=data.decode('utf-8','replace'),pos=0)  # The model InputStreamReader also uses.
        return None
    if owner in (FILE_WRITER,)+STREAM_WRITERS and name=='<init>' and isinstance(obj,Widget):
        return file_writer(vm,obj,owner,args)
    if owner in WRITERS and isinstance(obj,Widget) and name!='<init>':
        target = target_of(obj)
        if isinstance(target,Widget) and 'file' in target.fields and 'buffer' in target.fields:
            from .java_more import writer
            value = writer(owner,obj,name,args)
            sync(vm,obj)
            return value
    return NotImplemented
