"""Fragment lifecycle for android.app and support/androidx fragments in the single-activity guest."""
from .native import Widget
from .android_dispatch import override

FRAGMENTS = ('Landroid/app/Fragment;','Landroidx/fragment/app/Fragment;','Landroid/support/v4/app/Fragment;')
PARENTS = {
    'Landroid/app/ListFragment;':FRAGMENTS[0],'Landroid/app/DialogFragment;':FRAGMENTS[0],
    'Landroid/preference/PreferenceFragment;':FRAGMENTS[0],
    'Landroidx/fragment/app/DialogFragment;':FRAGMENTS[1],'Landroidx/fragment/app/ListFragment;':FRAGMENTS[1],
    'Landroid/support/v4/app/DialogFragment;':FRAGMENTS[2],'Landroid/support/v4/app/ListFragment;':FRAGMENTS[2],
}
MANAGERS = ('Landroid/app/FragmentManager;','Landroidx/fragment/app/FragmentManager;','Landroid/support/v4/app/FragmentManager;')
TRANSACTIONS = tuple(name.replace('Manager;','Transaction;') for name in MANAGERS)
LIFECYCLE = frozenset("""onAttach onCreate onViewCreated onActivityCreated onViewStateRestored onStart onResume
    onPause onStop onDestroyView onDestroy onDetach onSaveInstanceState onHiddenChanged onCreateOptionsMenu
    onPrepareOptionsMenu setHasOptionsMenu setRetainInstance setUserVisibleHint setMenuVisibility""".split())


def is_fragment(vm,obj):
    return isinstance(obj,Widget) and any(vm.is_kind(obj.kind,base) for base in FRAGMENTS)


def manager(vm):
    return vm.activity.fields.setdefault('fragmentManager',Widget('FragmentManager',fields={'added':[]}))


def call(vm,fragment,name,result,params,values,depth):
    return override(vm,fragment,name,result,params,values,depth,0 if result!='V' else None)


def attach(vm,fragment,container,depth,tag=0):
    """Run a fragment to the resumed state and place its view in the container."""
    state = manager(vm).fields.setdefault('added',[])
    if fragment in state:
        return
    if len(state)>=32:
        raise ValueError('Too many guest fragments')
    state.append(fragment)
    base = next(base for base in FRAGMENTS if vm.is_kind(fragment.kind,base))
    package = base.rsplit('/',1)[0]
    fragment.fields.update(added=True,container=container)
    if tag:
        fragment.fields['tag'] = tag
    call(vm,fragment,'onAttach','V',('Landroid/content/Context;',),[vm.activity],depth)
    # The platform's onAttach(Context) calls the older onAttach(Activity) when an activity hosts the fragment.
    call(vm,fragment,'onAttach','V',('Landroid/app/Activity;',),[vm.activity],depth)
    call(vm,fragment,'onCreate','V',('Landroid/os/Bundle;',),[0],depth)
    inflater = Widget('LayoutInflater')
    view = call(vm,fragment,'onCreateView','Landroid/view/View;',
                ('Landroid/view/LayoutInflater;','Landroid/view/ViewGroup;','Landroid/os/Bundle;'),
                [inflater,container or 0,0],depth)
    from . import android_lists
    if android_lists.is_list_fragment(vm,fragment.kind):
        view = android_lists.adopt(vm,fragment,view)
    if isinstance(view,Widget):
        fragment.fields['view'] = view
        if isinstance(container,Widget) and view is not container and view not in container.children:
            container.children.append(view)
        call(vm,fragment,'onViewCreated','V',('Landroid/view/View;','Landroid/os/Bundle;'),[view,0],depth)
    if package.startswith('Landroid/app'):
        call(vm,fragment,'onActivityCreated','V',('Landroid/os/Bundle;',),[0],depth)
    call(vm,fragment,'onStart','V',(),[],depth)
    call(vm,fragment,'onResume','V',(),[],depth)


def detach(vm,fragment,depth):
    state = manager(vm).fields.get('added',[])
    if fragment not in state:
        return
    state.remove(fragment)
    for name in ('onPause','onStop','onDestroyView'):
        call(vm,fragment,name,'V',(),[],depth)
    view,container = fragment.fields.pop('view',None),fragment.fields.get('container')
    if isinstance(container,Widget) and view in container.children:
        container.children.remove(view)
    fragment.fields['added'] = False


BACK_STACK_LIMIT = 32


def find_view(root,ident):
    pending = [root] if isinstance(root,Widget) else []
    for _ in range(4096):
        if not pending:
            break
        view = pending.pop()
        if view.tag==ident:
            return view
        pending.extend(view.children)
    return 0


def commit(vm,transaction,depth):
    undo = []  # (added fragment or None, removed fragment or None, container) in the order applied
    for action,container_id,fragment,tag in transaction.fields.pop('ops',[]):
        container = vm.ids.get(container_id,0) if container_id else 0
        if container_id and not container and container_id==0x01020002:
            container = vm.root
        if container_id and not container:
            container = find_view(vm.root,container_id)  # A container the app built in code and gave an ID.
        if action=='remove':
            undo.append((None,fragment,fragment.fields.get('container')))
            detach(vm,fragment,depth)
            continue
        if action=='replace':
            for old in [f for f in manager(vm).fields.get('added',[]) if f.fields.get('container') is container]:
                undo.append((None,old,container))
                detach(vm,old,depth)
        undo.append((fragment,None,container))
        attach(vm,fragment,container,depth,tag)
    vm.custom_ui = True
    if 'backStack' in transaction.fields:
        stack = manager(vm).fields.setdefault('backStack',[])
        if len(stack)>=BACK_STACK_LIMIT:
            raise ValueError('Android fragment back stack exceeds limit')
        stack.append((transaction.fields['backStack'],undo))
        return len(stack)-1
    return -1


def pop(vm,depth,name=None,inclusive=False):
    """Reverse back-stack transactions: the top one, or down to the named entry."""
    stack = manager(vm).fields.get('backStack',[])
    if not stack:
        return 0
    count = 1
    if name is not None:
        names = [entry[0] for entry in stack]
        if name not in names:
            return 0
        index = len(names)-1-names[::-1].index(name)
        count = len(stack)-index-(0 if inclusive else 1)
        if count<=0:
            return 0
    for _ in range(count):
        _,undo = stack.pop()
        for added,removed,container in reversed(undo):
            if added is not None:
                detach(vm,added,depth)
            else:
                attach(vm,removed,container,depth,removed.fields.get('tag',0))
    return 1


FACTORY = ('Landroid/view/View;','Ljava/lang/String;','Landroid/content/Context;','Landroid/util/AttributeSet;')


def factory_fragment(vm,view,depth):
    """A fragment of a support library bundled into the app (often obfuscated) is built the way the
    platform's LayoutInflater builds it: through the activity's onCreateView(parent, name, context, attrs)
    hook, which that library's FragmentActivity overrides. The returned view fills the placeholder."""
    owner = vm.activity.kind if isinstance(getattr(vm,'activity',None),Widget) else None
    for _ in range(32):
        if owner is None:
            return False
        key = owner,'onCreateView','Landroid/view/View;',FACTORY
        if key in vm.code:
            break
        owner = vm.parents.get(owner)
    else:
        return False
    attributes = Widget('AttributeSet',fields={'attrs':view.fields.pop('attributes',{}),
                                               'values':view.fields.pop('xmlValues',{})})
    created = vm.execute(key,[vm.activity,0,'fragment',vm.activity,attributes],depth+1)
    if not isinstance(created,Widget):
        return False
    view.kind = 'FrameLayout'
    view.children.append(created)
    return True


def inline(vm,view,depth):
    """A <fragment> element creates its fragment while the layout inflates."""
    owner = view.fields.pop('fragmentClass')
    if (owner,'<init>','V',()) not in vm.code or not any(vm.is_kind(owner,base) for base in FRAGMENTS):
        if factory_fragment(vm,view,depth):
            return
        raise ValueError('Unsupported Android layout fragment '+owner)
    vm.initialize(owner,depth)
    fragment = Widget(owner)
    vm.execute((owner,'<init>','V',()),[fragment],depth+1)
    fragment.fields['id'] = view.tag
    view.kind = 'FrameLayout'
    attach(vm,fragment,view,depth)


def invoke(vm,owner,name,args,depth):
    obj = args[0] if args else None
    if name in ('getFragmentManager','getSupportFragmentManager','getChildFragmentManager','getParentFragmentManager'):
        return manager(vm)
    kind = getattr(obj,'kind',None)
    if kind=='FragmentManager' or owner in MANAGERS:
        if name=='beginTransaction':
            return Widget('FragmentTransaction',fields={'ops':[]})
        if name in ('findFragmentById','findFragmentByTag'):
            key = 'id' if name=='findFragmentById' else 'tag'
            return next((f for f in obj.fields.get('added',[]) if f.fields.get(key)==args[1]
                         or (key=='id' and getattr(f.fields.get('container'),'tag',None)==args[1])),0)
        if name=='executePendingTransactions':
            return 0
        if name=='getBackStackEntryCount':
            return len(obj.fields.get('backStack',[]))
        if name in ('popBackStack','popBackStackImmediate'):
            label = args[1] if len(args)>1 and isinstance(args[1],str) else None
            inclusive = len(args)>2 and bool(args[2]&1)
            done = pop(vm,depth,label,inclusive)
            return done if name=='popBackStackImmediate' else None
        if name=='getBackStackEntryAt':
            stack = obj.fields.get('backStack',[])
            return Widget('BackStackEntry',fields={'name':stack[args[1]][0],'index':args[1]})
        if name in ('addOnBackStackChangedListener','removeOnBackStackChangedListener'):
            return None
        if name=='getFragments':
            return Widget('Ljava/util/List;',children=list(obj.fields.get('added',[])))
    if kind=='FragmentTransaction' or owner in TRANSACTIONS:
        ops = obj.fields.setdefault('ops',[])
        if name in ('add','replace'):
            fragments = [value for value in args[1:] if isinstance(value,Widget)]
            container = args[1] if isinstance(args[1],int) else 0
            tag = args[-1] if isinstance(args[-1],str) else 0
            if len(fragments)!=1 or not is_fragment(vm,fragments[0]):
                raise ValueError('Unsupported Android fragment transaction')
            ops.append((name,container,fragments[0],tag))
            return obj
        if name=='remove':
            ops.append(('remove',0,args[1],0))
            return obj
        if name=='addToBackStack':
            obj.fields['backStack'] = args[1] if isinstance(args[1],str) else None
            return obj
        if name in ('setTransition','setCustomAnimations','setReorderingAllowed','disallowAddToBackStack','show','hide'):
            return obj
        if name in ('commit','commitAllowingStateLoss','commitNow','commitNowAllowingStateLoss'):
            value = commit(vm,obj,depth)
            return None if name.startswith('commitNow') else value
    if kind=='BackStackEntry':
        return {'getName':obj.fields['name'] or 0,'getId':obj.fields['index']}.get(name,NotImplemented)
    if not is_fragment(vm,obj):
        return NotImplemented
    if owner in FRAGMENTS or owner in PARENTS:
        if name=='<init>':
            return
        if name=='onCreateView':
            from . import android_lists
            if android_lists.is_list_fragment(vm,obj.kind):
                android_lists.list_view(vm,obj)  # super.onCreateView of a ListFragment: its list and empty text
                return obj.fields['listRoot']
            return 0
        if name in LIFECYCLE:
            return
    if name in ('getActivity','getContext','requireActivity','requireContext','getHost'):
        return vm.activity
    if name in ('getView','requireView'):
        return obj.fields.get('view',0)
    if name in ('getArguments','requireArguments'):
        return obj.fields.get('arguments',0)
    if name=='setArguments':
        obj.fields['arguments'] = args[1]
        return
    if name=='isAdded':
        return int(obj.fields.get('added',False))
    if name in ('isDetached','isHidden','isRemoving'):
        return 0
    if name=='getTag':
        return obj.fields.get('tag',0)
    if name=='getId':
        return obj.fields.get('id',getattr(obj.fields.get('container'),'tag',0))
    if name=='getLayoutInflater':
        return Widget('LayoutInflater')
    if name=='show' and len(args)==3 and isinstance(args[2],str):
        attach(vm,obj,0,depth,args[2])  # DialogFragment.show(manager, tag)
        return
    if name in ('dismiss','dismissAllowingStateLoss'):
        detach(vm,obj,depth)
        return
    return NotImplemented
