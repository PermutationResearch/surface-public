"""Session-local SQLite for guest SQLiteOpenHelper code. Databases live in memory only."""
import re
import sqlite3
import weakref

from .native import Widget

HELPER = 'Landroid/database/sqlite/SQLiteOpenHelper;'
DATABASE = 'Landroid/database/sqlite/SQLiteDatabase;'
VALUES = 'Landroid/content/ContentValues;'
CURSOR = 'Landroid/database/Cursor;'
CONFLICT = ('','OR ROLLBACK ','OR ABORT ','OR FAIL ','OR IGNORE ','OR REPLACE ')
ROW_LIMIT = 4096
WORK_LIMIT = 2_000_000


def sql_error(message):
    from .dalvik import GuestException
    return GuestException('Landroid/database/sqlite/SQLiteException;',str(message)[:200])


def authorize(action,*_):
    # A guest statement must never reach a host file.
    return sqlite3.SQLITE_DENY if action in (sqlite3.SQLITE_ATTACH,sqlite3.SQLITE_DETACH) else sqlite3.SQLITE_OK


def connect(vm=None):
    # Each HTTP request can arrive on a new thread. Session.lock serializes
    # actions, and each VM owns an independent in-memory connection.
    conn = sqlite3.connect(':memory:',isolation_level=None,check_same_thread=False)
    if vm is not None:
        vm.application.fields.setdefault('database_finalizers',[]).append(weakref.finalize(vm,conn.close))
    conn.set_authorizer(authorize)
    work = [0]

    def progress():
        work[0] += 1000
        return int(work[0]>WORK_LIMIT)
    conn.set_progress_handler(progress,1000)
    return conn,work


def run(db,sql,params=()):
    if not isinstance(sql,str) or len(sql)>16384 or re.search(r'\b(attach|vacuum)\b',sql,re.I):
        raise sql_error('Statement is unavailable in session storage')
    conn = db.fields.get('conn')
    if conn is None:
        raise sql_error('Database is closed')
    values = [value.text if isinstance(value,Widget) else bytes(b&255 for b in value) if isinstance(value,list)
              else value for value in (params or ())]
    db.fields['work'][0] = 0  # The instruction budget applies to each statement.
    try:
        return conn.execute(sql,values)
    except (sqlite3.Error,OverflowError) as error:
        raise sql_error(error) from None


def cursor(db,sql,params=()):
    result = run(db,sql,params)
    rows = result.fetchmany(ROW_LIMIT+1)
    if len(rows)>ROW_LIMIT:
        raise ValueError('Guest query exceeds row limit')
    columns = [item[0] for item in result.description or ()]
    return Widget('SqlCursor',fields={'rows':rows,'columns':columns,'pos':-1})


STORE_LIMIT = 16
CREATE_IF_NECESSARY = 0x10000000


def store_key(path):
    """Name a database by file: an app's databases/ directory and a bare name are the same file."""
    text = path.text if isinstance(path,Widget) else str(path)
    if '/databases/' in text:
        return text.rsplit('/databases/',1)[1]
    return text


def open_store(vm,path,create=True):
    """(database, created) from the session's per-app store. Opening a missing file without create fails."""
    stores = vm.application.fields.setdefault('databases',{})
    key = store_key(path)
    if key in stores:
        return stores[key],False
    if not create:
        from .dalvik import GuestException
        raise GuestException('Landroid/database/sqlite/SQLiteCantOpenDatabaseException;',
                             'unknown error (code 14 SQLITE_CANTOPEN): Could not open database')
    if len(stores)>=STORE_LIMIT:
        raise ValueError('Too many guest databases')
    conn,work = connect(vm)
    stores[key] = Widget(DATABASE,fields={'conn':conn,'work':work,'path':key})
    return stores[key],True


def open_helper(vm,helper,depth):
    db = helper.fields.get('db')
    if db is None:
        from .android_dispatch import override
        name = helper.fields.get('name')
        if isinstance(name,str):
            db,created = open_store(vm,name)
        else:
            conn,work = connect(vm)  # A null name is an in-memory database of the helper's own.
            db,created = Widget(DATABASE,fields={'conn':conn,'work':work}),True
        helper.fields['db'] = db
        version = int(helper.fields.get('version',1))
        old = int(run(db,'PRAGMA user_version').fetchone()[0]) if not created else 0
        override(vm,helper,'onConfigure','V',(DATABASE,),[db],depth)
        if created or old==0:
            override(vm,helper,'onCreate','V',(DATABASE,),[db],depth)
        elif old<version:
            override(vm,helper,'onUpgrade','V',(DATABASE,'I','I'),[db,old,version],depth)
        elif old>version:
            override(vm,helper,'onDowngrade','V',(DATABASE,'I','I'),[db,old,version],depth)
        run(db,f'PRAGMA user_version={version}')
        override(vm,helper,'onOpen','V',(DATABASE,),[db],depth)
    return db


def where(clause,table,prefix):
    return f'{prefix} "{table}"'+(f' WHERE {clause}' if clause else '')


def identifier(name):
    if not isinstance(name,str) or not re.fullmatch(r'[A-Za-z_][A-Za-z0-9_]*',name):
        raise sql_error('Invalid table or column name')
    return name


def database(vm,name,args,depth):
    db = args[0]
    if name=='compileStatement':
        return Widget(STATEMENT,fields={'db':db,'sql':args[1],'bindings':{}})
    if name=='rawQueryWithFactory':
        return factory_query(vm,db,args,depth)
    if name in ('execSQL','rawQuery'):
        params = args[2] if len(args)>2 and isinstance(args[2],list) else ()
        if name=='rawQuery':
            return cursor(db,args[1],params)
        run(db,args[1],params)
        return
    if name=='query':
        distinct = isinstance(args[1],int)
        table,columns,selection,selection_args,group,having,order,*rest = args[2 if distinct else 1:]
        fields = ', '.join(columns) if columns else '*'
        sql = f'SELECT {"DISTINCT " if distinct and args[1] else ""}{fields} FROM {table}'
        for keyword,value in ((' WHERE ',selection),(' GROUP BY ',group),(' HAVING ',having),
                              (' ORDER BY ',order),(' LIMIT ',rest[0] if rest else 0)):
            if value:
                sql += keyword+str(value)
        return cursor(db,sql,selection_args or ())
    if name in ('insert','insertOrThrow','replace','insertWithOnConflict'):
        table,values = args[1],args[3]
        row = values.fields if isinstance(values,Widget) else {}
        mode = 'OR REPLACE ' if name=='replace' else CONFLICT[args[4]] if name=='insertWithOnConflict' else ''
        if row:
            columns = ', '.join(identifier(key) for key in row)
            sql = f'INSERT {mode}INTO "{identifier(table)}" ({columns}) VALUES ({", ".join("?"*len(row))})'
        else:
            sql = f'INSERT {mode}INTO "{identifier(table)}" DEFAULT VALUES'
        try:
            return run(db,sql,list(row.values())).lastrowid
        except ValueError:
            if name=='insertOrThrow':
                raise
            return -1
    if name=='update':
        table,values,clause,params = args[1:5]
        row = values.fields
        assign = ', '.join(identifier(key)+'=?' for key in row)
        sql = f'UPDATE "{identifier(table)}" SET {assign}'+(f' WHERE {clause}' if clause else '')
        return run(db,sql,[*row.values(),*(params or ())]).rowcount
    if name=='delete':
        return run(db,where(args[2],identifier(args[1]),'DELETE FROM'),args[3] or ()).rowcount
    levels = db.fields.setdefault('transactions',[])
    if name in ('beginTransaction','beginTransactionNonExclusive','beginTransactionWithListener',
                'beginTransactionWithListenerNonExclusive'):
        if not levels:
            run(db,'SAVEPOINT guest')
            db.fields['failed'] = False
        levels.append(False)
        return
    if name in ('setTransactionSuccessful','endTransaction') and not levels:
        from .dalvik import GuestException
        raise GuestException('Ljava/lang/IllegalStateException;','no transaction pending')
    if name=='setTransactionSuccessful':
        levels[-1] = True
        return
    if name=='endTransaction':
        # As on Android, one unsuccessful level rolls back the whole outermost transaction.
        if not levels.pop():
            db.fields['failed'] = True
        if not levels:
            if db.fields.pop('failed'):
                run(db,'ROLLBACK TO guest')
            run(db,'RELEASE guest')
        return
    if name in ('inTransaction','isDbLockedByCurrentThread'):
        return int(bool(levels))
    if name in ('yieldIfContendedSafely','yieldIfContended'):
        return 0  # Nothing else holds the database.
    if name in ('getVersion','setVersion'):
        if name=='getVersion':
            return run(db,'PRAGMA user_version').fetchone()[0]
        run(db,f'PRAGMA user_version={int(args[1])}')
        return
    if name=='isOpen':
        return int(db.fields.get('conn') is not None)
    if name=='close':
        return  # The helper keeps the session database for later calls.
    if name=='isReadOnly':
        return 0
    if name in ('enableWriteAheadLogging','disableWriteAheadLogging','setLocale','setMaxSqlCacheSize',
                'setForeignKeyConstraintsEnabled','setPageSize','setLockingEnabled'):
        return 1 if name=='enableWriteAheadLogging' else None
    return NotImplemented


def contents(obj,name,args):
    row = obj.fields
    if name=='<init>':
        if len(args)>1 and isinstance(args[1],Widget):
            row.update(args[1].fields)
        return
    if name in ('put','putNull'):
        if len(row)>=256 and args[1] not in row:
            raise ValueError('Too many guest column values')
        row[args[1]] = None if name=='putNull' else args[2]
        return
    if name=='size':
        return len(row)
    if name=='containsKey':
        return int(args[1] in row)
    if name=='remove':
        row.pop(args[1],None)
        return
    if name=='clear':
        row.clear()
        return
    if name.startswith('get'):
        value = row.get(args[1])
        return 0 if value is None else str(value) if name=='getAsString' else value
    return NotImplemented


def rows(obj,name,args):
    state = obj.fields
    data,pos = state.get('rows',[]),state.get('pos',-1)
    moves = {'moveToFirst':0,'moveToNext':pos+1,'moveToPrevious':pos-1,'moveToLast':len(data)-1}
    if name in moves or name in ('moveToPosition','move'):
        target = moves[name] if name in moves else args[1] if name=='moveToPosition' else pos+args[1]
        state['pos'] = max(-1,min(len(data),target))
        return int(0<=target<len(data))
    if name=='getCount':
        return len(data)
    if name=='getPosition':
        return pos
    if name in ('isAfterLast','isBeforeFirst','isFirst','isLast'):
        if not data:
            return int(name in ('isAfterLast','isBeforeFirst'))
        return int({'isAfterLast':pos>=len(data),'isBeforeFirst':pos<0,'isFirst':pos==0,'isLast':pos==len(data)-1}[name])
    if name in ('close','deactivate'):
        state.update(rows=[],closed=True)
        return
    if name=='isClosed':
        return int(state.get('closed',False))
    if name in ('getColumnIndex','getColumnIndexOrThrow'):
        if args[1] in state['columns']:
            return state['columns'].index(args[1])
        if name=='getColumnIndex':
            return -1
        from .dalvik import GuestException
        raise GuestException('Ljava/lang/IllegalArgumentException;','No such column')
    if name=='getColumnCount':
        return len(state['columns'])
    if name=='getColumnNames':
        return list(state['columns'])
    if name=='getColumnName':
        return state['columns'][args[1]]
    if name in ('getString','getInt','getLong','getShort','getDouble','getFloat','getBlob','isNull','getType'):
        if not 0<=pos<len(data) or not 0<=args[1]<len(data[pos]):
            from .dalvik import GuestException
            raise GuestException('Landroid/database/CursorIndexOutOfBoundsException;','Cursor position outside rows')
        value = data[pos][args[1]]
        if name=='isNull':
            return int(value is None)
        if name=='getType':
            return 0 if value is None else 1 if isinstance(value,int) else 2 if isinstance(value,float) else 4 if isinstance(value,bytes) else 3
        if name=='getString':
            return 0 if value is None else str(value)
        if name=='getBlob':
            return 0 if value is None else [b if b<128 else b-256 for b in bytes(value)]
        try:
            number = float(value or 0)
        except (TypeError,ValueError):
            number = 0.0
        return number if name in ('getDouble','getFloat') else int(number)
    return NotImplemented


def invoke(vm,owner,name,args,depth):
    obj = args[0] if args else None
    if not isinstance(obj,Widget):
        return NotImplemented
    if name in ('getReadableDatabase','getWritableDatabase') and vm.is_kind(obj.kind,HELPER):
        return open_helper(vm,obj,depth)
    if owner==BUILDER:
        return query_builder(obj,name,args)
    if owner==HELPER:
        if name=='<init>':
            # (Context, name, CursorFactory, version, ...) or (Context, name, version, OpenParams).
            version = args[4] if len(args)>4 and isinstance(args[4],int) else args[3] if len(args)>3 else 1
            obj.fields.update(name=args[2],version=version)
            return
        if name=='close':
            return
        if name=='getDatabaseName':
            return obj.fields.get('name',0)
        if name in ('setWriteAheadLoggingEnabled','setLookasideConfig','setIdleConnectionTimeout','setOpenParams'):
            obj.fields[name] = args[1:]  # Tuning for the on-disk engine; the session database is in memory.
            return
    if obj.kind==DATABASE:
        return database(vm,name,args,depth)
    if obj.kind==VALUES:
        return contents(obj,name,args)
    if owner in (MATRIX,ROW_BUILDER) and (obj.kind in (MATRIX,ROW_BUILDER) or obj.fields.get('matrix')):
        value = matrix(obj,name,args)
        if value is not NotImplemented:
            return value
    if obj.kind=='SqlCursor':
        return rows(obj,name,args)
    if obj.kind in (QUERY,STATEMENT):
        value = bind(obj,name,args)
        if value is NotImplemented and obj.kind==STATEMENT:
            return statement(obj,name)
        return value
    if owner==SQL_CURSOR and name=='<init>':
        query = next((v for v in args[1:] if isinstance(v,Widget) and v.kind==QUERY),None)
        if query is None:
            raise ValueError('Unsupported SQLiteCursor without a query')
        found = cursor(query.fields['db'],query.fields['sql'],bound(query))
        obj.kind = 'SqlCursor'  # The app's own Cursor subclass is not modelled; it reads as a plain cursor.
        obj.fields.update(found.fields)
        return None
    return NotImplemented


QUERY = 'Landroid/database/sqlite/SQLiteQuery;'
STATEMENT = 'Landroid/database/sqlite/SQLiteStatement;'


def statement(obj,name):
    """SQLiteStatement: run the compiled SQL with its current bindings."""
    db,sql = obj.fields['db'],obj.fields['sql']
    if name=='execute':
        run(db,sql,bound(obj))
        return None
    if name=='executeInsert':
        result = run(db,sql,bound(obj))
        return result.lastrowid if result.rowcount>0 and result.lastrowid else -1
    if name=='executeUpdateDelete':
        return run(db,sql,bound(obj)).rowcount
    if name in ('simpleQueryForLong','simpleQueryForString'):
        row = run(db,sql,bound(obj)).fetchone()
        if row is None:
            from .dalvik import GuestException
            raise GuestException('Landroid/database/sqlite/SQLiteDoneException;','')
        value = row[0]
        if name=='simpleQueryForString':
            return 0 if value is None else str(value)
        return int(value or 0)
    return NotImplemented
SQL_CURSOR = 'Landroid/database/sqlite/SQLiteCursor;'
DRIVER = 'Landroid/database/sqlite/SQLiteCursorDriver;'
BIND_LIMIT = 999  # SQLite's own limit on host parameters.


def factory_query(vm,db,args,depth):
    """rawQueryWithFactory: the app's CursorFactory binds arguments into the query and builds the cursor."""
    factory,sql = args[1],args[2]
    selection = args[3] if len(args)>3 and isinstance(args[3],list) else []
    if not isinstance(factory,Widget):
        return cursor(db,sql,selection)
    query = Widget(QUERY,fields={'db':db,'sql':sql,'bindings':{i+1:v for i,v in enumerate(selection)}})
    table = args[4] if len(args)>4 else 0
    method = factory.kind,'newCursor','Landroid/database/Cursor;',(DATABASE,DRIVER,'Ljava/lang/String;',QUERY)
    return vm.invoke(method,[factory,db,Widget(DRIVER),table,query],depth+1,virtual=True)


def bound(query):
    bindings = query.fields['bindings']
    return [bindings.get(i) for i in range(1,max(bindings,default=0)+1)]


def bind(query,name,args):
    """SQLiteProgram binding: 1-based indexes, as the SQL's ? placeholders count them."""
    bindings = query.fields['bindings']
    if name=='clearBindings':
        bindings.clear()
        return None
    if name=='bindAllArgsAsStrings':
        bindings.clear()
        bindings.update({i+1:v for i,v in enumerate(args[1] or [])})
        return None
    if name in ('bindLong','bindDouble','bindString','bindBlob','bindNull'):
        index = args[1]
        if not 1<=index<=BIND_LIMIT:
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/IllegalArgumentException;',f'Cannot bind argument at index {index}')
        bindings[index] = None if name=='bindNull' else args[2]
        return None
    if name=='close':
        return None
    return NotImplemented


BUILDER = 'Landroid/database/sqlite/SQLiteQueryBuilder;'


def escape(text):
    return "'"+str(text).replace("'","''")+"'"  # DatabaseUtils.sqlEscapeString


def projection(state, columns):
    """SQLiteQueryBuilder.computeProjection: the projection map renames columns; strict mode refuses the rest."""
    mapping = state.get('map')
    if columns:
        if mapping is None:
            return list(columns)
        found = []
        for column in columns:
            value = mapping.get(column)
            if value not in (None,0):
                found.append(value)
            elif not state.get('strict') and (' AS ' in column or ' as ' in column):
                found.append(column)  # An expression with its own alias passes through.
            else:
                from .dalvik import GuestException
                raise GuestException('Ljava/lang/IllegalArgumentException;','Invalid column '+str(column))
        return found
    if mapping is not None:
        return [value for key,value in mapping.items() if key!='_count' and value not in (None,0)]
    return None


def build(state, columns, selection, group, having, order, limit):
    """SQLiteQueryBuilder.buildQuery and buildQueryString."""
    base = state.get('where','')
    where = base+')' if base else ''
    if selection:
        where += (' AND ' if base else '')+'('+selection+')'
    chosen = projection(state,columns)
    sql = 'SELECT '+('DISTINCT ' if state.get('distinct') else '')+(', '.join(chosen)+' ' if chosen else '* ')
    sql += 'FROM '+str(state.get('tables'))
    for keyword,value in ((' WHERE ',where),(' GROUP BY ',group),(' HAVING ',having),(' ORDER BY ',order),
                          (' LIMIT ',limit)):
        if value not in (None,0,''):
            sql += keyword+str(value)
    return sql


def query_builder(obj, name, args):
    state = obj.fields
    if name=='<init>':
        return None
    if name=='setTables':
        state['tables'] = args[1] if args[1] not in (None,0) else None
        return None
    if name=='getTables':
        return state.get('tables') or 0
    if name=='setDistinct':
        state['distinct'] = bool(args[1])
        return None
    if name in ('setStrict','setStrictColumns','setStrictGrammar'):
        state['strict'] = bool(args[1])
        return None
    if name=='setProjectionMap':
        source = args[1]
        state['map'] = dict(source.fields) if isinstance(source,Widget) else None
        return None
    if name in ('appendWhere','appendWhereEscapeString'):
        text = args[1].text if isinstance(args[1],Widget) else str(args[1])
        state['where'] = (state.get('where') or '(')+(escape(text) if name=='appendWhereEscapeString' else text)
        return None
    if name in ('setCursorFactory','setProjectionGreylist'):
        return None
    if name=='buildQuery':
        columns,selection = args[1],args[2]
        rest = args[3:]
        if len(rest)==5:
            rest = rest[1:]  # The deprecated overload's selectionArgs, unused when building.
        group,having,order,limit = (list(rest)+[0]*4)[:4]
        return build(state,columns if isinstance(columns,list) else None,selection,group,having,order,limit)
    if name=='query':
        db,columns,selection,params,group,having,order = args[1:8]
        limit = args[8] if len(args)>8 and isinstance(args[8],str) else None
        if state.get('tables') is None:
            return 0
        sql = build(state,columns if isinstance(columns,list) else None,selection,group,having,order,limit)
        return cursor(db,sql,params if isinstance(params,list) else ())
    return NotImplemented


MATRIX = 'Landroid/database/MatrixCursor;'
ROW_BUILDER = 'Landroid/database/MatrixCursor$RowBuilder;'


def cell(value):
    """A MatrixCursor value: Objects, so a plain 0 is null and a boxed 0 (BoxedZero) is the number."""
    if type(value) is int and value==0:
        return None
    return value.text if isinstance(value,Widget) and isinstance(value.text,str) else value


def matrix(obj, name, args):
    """MatrixCursor: rows the app adds by hand, read through the same cursor model as query results."""
    from .dalvik import GuestException
    state = obj.fields
    if name=='<init>' and obj.kind==MATRIX:
        columns = list(args[1]) if isinstance(args[1],list) else []
        obj.kind = 'SqlCursor'
        state.update(rows=[],columns=columns,pos=-1,matrix=True)
        return None
    if name=='addRow':
        from .java import items
        values = args[1] if isinstance(args[1],list) else items(args[1])  # Object[] or Iterable
        if len(values)!=len(state['columns']):
            raise GuestException('Ljava/lang/IllegalArgumentException;',
                                 f"columnNames.length = {len(state['columns'])}, columnValues.length = {len(values)}")
        if len(state['rows'])>=ROW_LIMIT:
            raise ValueError('Guest query exceeds row limit')
        state['rows'].append([cell(v) for v in values])
        return None
    if name=='newRow':
        if len(state['rows'])>=ROW_LIMIT:
            raise ValueError('Guest query exceeds row limit')
        row = [None]*len(state['columns'])
        state['rows'].append(row)
        return Widget(ROW_BUILDER,fields={'row':row,'columns':state['columns'],'next':0})
    if obj.kind==ROW_BUILDER and name=='add':
        row = state['row']
        if len(args)==3:  # add(String columnName, Object value)
            if args[1] in state['columns']:
                row[state['columns'].index(args[1])] = cell(args[2])
            return obj
        if state['next']>=len(row):
            raise GuestException('Landroid/database/CursorIndexOutOfBoundsException;','No more columns left.')
        row[state['next']] = cell(args[1])
        state['next'] += 1
        return obj
    return NotImplemented
