"""FutureTask and the Futures an ExecutorService hands back.

A task runs once, on the worker that picks it up. get() on a task that no worker has reached yet runs it
there and then: the caller would block until the worker finished it, and the outcome is the same.
"""
from .native import Widget

FUTURE_TASK = 'Ljava/util/concurrent/FutureTask;'
OWNERS = (FUTURE_TASK,'Ljava/util/concurrent/Future;','Ljava/util/concurrent/RunnableFuture;',
          'Ljava/util/concurrent/RunnableScheduledFuture;')
NEW,DONE,FAILED,CANCELLED = 'new','done','failed','cancelled'


def is_task(vm, obj):
    return isinstance(obj,Widget) and 'futureState' in obj.fields


def make(vm, job, value=None):
    """A FutureTask for a Callable, or for a Runnable with the result it reports."""
    task = Widget(FUTURE_TASK)
    start(task,job,value)
    return task


def start(task, job, value=None):
    task.fields.update({'futureState':NEW,'job':job,'value':value,'callable':value is None})


def finish(vm, task, state, outcome, depth):
    task.fields['futureState'] = state
    task.fields['outcome'] = outcome
    from .android_dispatch import override
    override(vm,task,'done','V',(),[],depth)  # The subclass hook every finished task gets.


def run(vm, task, depth=0):
    """FutureTask.run: call the job and keep its result or the exception it threw."""
    from .dalvik import GuestException
    if task.fields.get('futureState')!=NEW:
        return None
    job = task.fields['job']
    if not isinstance(job,Widget):
        raise ValueError('Unsupported FutureTask job')
    task.fields['futureState'] = 'running'
    try:
        if task.fields['callable']:
            value = vm.invoke((job.kind,'call','Ljava/lang/Object;',()),[job],depth,virtual=True)
        else:
            vm.invoke((job.kind,'run','V',()),[job],depth,virtual=True)
            value = task.fields['value']
    except GuestException as error:
        finish(vm,task,FAILED,error.value,depth)
        return None
    if task.fields['futureState']=='running':
        finish(vm,task,DONE,value,depth)
    return None


def get(vm, task, depth):
    from .dalvik import GuestException
    if task.fields['futureState'] in (NEW,'running'):
        if task.fields['futureState']=='running':
            raise ValueError('Guest Future waits on itself')
        run(vm,task,depth)
    state,outcome = task.fields['futureState'],task.fields.get('outcome')
    if state==CANCELLED:
        raise GuestException('Ljava/util/concurrent/CancellationException;','Task was cancelled.')
    if state==FAILED:
        kind = outcome.kind if isinstance(outcome,Widget) else 'Ljava/lang/Throwable;'
        text = outcome.text if isinstance(outcome,Widget) else ''
        error = GuestException('Ljava/util/concurrent/ExecutionException;',
                               kind[1:-1].replace('/','.')+(': '+text if text else ''))
        error.value.fields['cause'] = outcome
        raise error
    return outcome


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if name=='<init>' and owner==FUTURE_TASK and isinstance(obj,Widget):
        start(obj,args[1],args[2] if len(args)>2 else None)
        return None
    if not is_task(vm,obj):
        return NotImplemented
    state = obj.fields['futureState']
    if name=='run':
        return run(vm,obj,depth)
    if name=='get':
        return get(vm,obj,depth)
    if name=='isDone':
        return int(state not in (NEW,'running'))
    if name=='isCancelled':
        return int(state==CANCELLED)
    if name=='cancel':
        if state!=NEW:
            return 0
        finish(vm,obj,CANCELLED,None,depth)
        return 1
    if name in ('set','setException') and state in (NEW,'running'):
        finish(vm,obj,DONE if name=='set' else FAILED,args[1],depth)
        return None
    return NotImplemented


def submit(vm, job, value=None):
    """ExecutorService.submit: a Callable's task reports call(); a Runnable's reports the value given."""
    task = make(vm,job,value)
    if value is None and vm.find_method(job.kind,'call') is None:
        task.fields['callable'] = False
    return task
