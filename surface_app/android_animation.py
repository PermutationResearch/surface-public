"""View animations (android.view.animation): loaded from anim resources and run on the guest clock.

A screen is drawn in the state a view rests in, so an animation's frames are not drawn. What the app can
observe is kept: hasStarted/hasEnded, getDuration, and an AnimationListener that hears onAnimationStart when
the animation starts and onAnimationEnd once its duration has passed on the guest clock.
"""
from .native import Widget

ANIMATION = 'Landroid/view/animation/Animation;'
KINDS = {'alpha':'Landroid/view/animation/AlphaAnimation;','translate':'Landroid/view/animation/TranslateAnimation;',
         'scale':'Landroid/view/animation/ScaleAnimation;','rotate':'Landroid/view/animation/RotateAnimation;',
         'set':'Landroid/view/animation/AnimationSet;'}
OWNERS = {ANIMATION,'Landroid/view/animation/AnimationUtils;',*KINDS.values()}
# android.R.anim, with the durations their XML gives (config_longAnimTime 500, config_mediumAnimTime 400).
PLATFORM = {0x010a0000:('alpha',500),0x010a0001:('alpha',400),0x010a0002:('translate',400),0x010a0003:('translate',400)}
# android.R.integer.config_shortAnimTime, config_mediumAnimTime, config_longAnimTime.
ANIM_TIMES = {0x010e0000:200,0x010e0001:400,0x010e0002:500}
END_JOB = 'AnimationEnd'


def millis(dtype, value):
    if dtype==1:
        return ANIM_TIMES.get(value,0)  # A reference: the platform's animation times.
    return value if 16<=dtype<=31 else 0


def load(vm, key):
    """AnimationUtils.loadAnimation: the root element's kind and the time the last child animation ends."""
    if key in PLATFORM:
        tag,duration = PLATFORM[key]
        return Widget(KINDS[tag],fields={'duration':duration,'resource':key})
    from .android_xml import START_TAG, events
    from .resources import resource
    from .dalvik import GuestException
    path = resource(vm.read('resources.arsc'),key) if vm.read else None
    if not isinstance(path,str) or not path.endswith('.xml'):
        raise GuestException('Landroid/content/res/Resources$NotFoundException;',f'Resource ID #0x{key:x}')
    root,longest = None,0
    for event,tag,attributes,_ in events(vm.read(path)):
        if event!=START_TAG:
            continue
        root = root or tag
        values = {name:(dtype,value) for name,dtype,value,_ in attributes}
        start = millis(*values.get('startOffset',(16,0)))
        longest = max(longest,start+millis(*values.get('duration',(16,0))))
    if root not in KINDS:
        raise ValueError('Unsupported Android animation '+str(root))
    return Widget(KINDS[root],fields={'duration':longest,'resource':key})


def start(vm, view, animation, depth):
    """View.startAnimation: the listener hears the start now and the end after the duration."""
    from .android_dispatch import override
    previous = view.fields.get('animation')
    if isinstance(previous,Widget) and previous is not animation and previous.fields.get('running'):
        cancel(vm,previous,depth)
    view.fields['animation'] = animation
    state = animation.fields
    state.update(running=True,started=True,ended=False)
    state['run'] = state.get('run',0)+1
    listener = state.get('listener')
    if isinstance(listener,Widget):
        override(vm,listener,'onAnimationStart','V',(ANIMATION,),[animation],depth)
    vm.pending.append((vm.clock+state.get('startOffset',0)+state.get('duration',0),
                       Widget(END_JOB,fields={'animation':animation,'run':state['run']}),False))


def finish(vm, job, depth):
    """The queued end of a run: ignored when the animation was cancelled or restarted since."""
    from .android_dispatch import override
    animation = job.fields['animation']
    state = animation.fields
    if not state.get('running') or state.get('run')!=job.fields['run']:
        return
    state.update(running=False,ended=True)
    listener = state.get('listener')
    if isinstance(listener,Widget):
        override(vm,listener,'onAnimationEnd','V',(ANIMATION,),[animation],depth)


def cancel(vm, animation, depth):
    """Animation.cancel and View.clearAnimation: the platform ends the run and tells the listener."""
    from .android_dispatch import override
    state = animation.fields
    if not state.get('running'):
        return
    state.update(running=False,ended=True)
    listener = state.get('listener')
    if isinstance(listener,Widget):
        override(vm,listener,'onAnimationEnd','V',(ANIMATION,),[animation],depth)


def invoke(vm, owner, name, args, depth):
    obj = args[0] if args else None
    if owner=='Landroid/view/animation/AnimationUtils;':
        if name in ('loadAnimation',):
            return load(vm,args[1])
        if name=='currentAnimationTimeMillis':
            return vm.clock
        return NotImplemented
    if name=='<init>' and isinstance(obj,Widget) and obj.kind in KINDS.values():
        obj.fields.setdefault('duration',0)
        return None
    if not isinstance(obj,Widget) or obj.kind not in KINDS.values():
        return NotImplemented
    state = obj.fields
    if name=='setAnimationListener':
        state['listener'] = args[1]
        return None
    if name=='setDuration':
        if args[1]<0:
            from .dalvik import GuestException
            raise GuestException('Ljava/lang/IllegalArgumentException;','Animation duration cannot be negative')
        state['duration'] = args[1]
        return None
    if name in ('getDuration','computeDurationHint'):
        return state.get('duration',0)+(state.get('startOffset',0) if name=='computeDurationHint' else 0)
    if name=='setStartOffset':
        state['startOffset'] = args[1]
        return None
    if name=='getStartOffset':
        return state.get('startOffset',0)
    if name=='hasStarted':
        return int(bool(state.get('started')))
    if name=='hasEnded':
        return int(bool(state.get('ended')))
    if name=='cancel':
        cancel(vm,obj,depth)
        return None
    if name=='reset':
        state.update(running=False,started=False,ended=False)
        return None
    if name=='addAnimation' and obj.kind==KINDS['set']:
        state['duration'] = max(state.get('duration',0),args[1].fields.get('startOffset',0)+args[1].fields.get('duration',0))
        return None
    if name.startswith('set') and name not in ('setAnimationListener',):
        state[name] = args[1:]  # Interpolator, fill and repeat settings change frames only.
        return None
    return NotImplemented
