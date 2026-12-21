"""A single session-scoped Android document tree. No access to host files."""
from .native import Widget

TREE = 'content://surface.documents/tree/session'
ROOT = TREE+'/document/session'
LABEL = 'Surface (session only)'
OPEN_TREE = 'android.intent.action.OPEN_DOCUMENT_TREE'


def choose(vm,request):
    vm.dialog = Widget('FolderPicker',fields={
        'request':request, 'setTitle':LABEL,
        'setMessage':'This virtual folder lasts for this session. File backups are unavailable.',
    },children=[Widget('Button',label,handler=True,fields={'chooseFolder':accept})
                for label,accept in (('Use this folder',True),('Cancel',False))])
    vm.back = vm.back_stack


def complete(vm,accept):
    request = vm.dialog.fields['request']
    vm.dialog = None
    result = 0
    if accept:
        vm.application.fields['treeGrant'] = 3
        result = Widget('Intent',fields={'data':Widget('Uri',TREE),'flags':67})
    callback = (vm.activity.kind,'onActivityResult','V',('I','I','Landroid/content/Intent;'))
    vm.invoke(callback,[vm.activity,request,-1 if accept else 0,result],0,virtual=True)


def invoke(vm,owner,name,args):
    obj = args[0]
    if owner=='Landroid/provider/DocumentsContract;' and getattr(obj,'text',None)==TREE:
        if name=='getTreeDocumentId':
            return 'session'
        if name=='buildDocumentUriUsingTree' and args[1]=='session':
            return Widget('Uri',ROOT)
    if owner=='Landroid/content/ContentResolver;' and len(args)>1:
        uri = getattr(args[1],'text',None)
        grant = vm.application.fields.get('treeGrant',0)
        if name=='takePersistableUriPermission' and uri==TREE:
            if not grant or args[2]&~grant:
                raise ValueError('No matching folder permission')
            obj.fields[TREE] = obj.fields.get(TREE,0) | args[2]
            return
        if name=='query' and uri==ROOT and grant&1 and args[2]==['_display_name'] and not any(args[3:]):
            return Widget('DocumentCursor',fields={'row':-1})
    if owner=='Landroid/database/Cursor;' and getattr(obj,'kind',None)=='DocumentCursor':
        if name=='close':
            obj.fields.clear()
            return
        if 'row' not in obj.fields:
            raise ValueError('Closed Android document cursor')
        if name=='moveToFirst':
            obj.fields['row'] = 0
            return 1
        if name=='getString' and args[1]==0 and obj.fields['row']==0:
            return LABEL
    return NotImplemented
