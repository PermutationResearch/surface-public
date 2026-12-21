"""First composition for simple text-only AndroidX content.

The app's composable body is DEX code. Surface supplies the Composer and
collects emitted text primitives for the retained widget tree. There is no
snapshot state, modifier layout or recomposition.
"""
from .native import Widget

COMPOSER = 'Landroidx/compose/runtime/Composer;'
MODIFIER = 'Landroidx/compose/ui/Modifier;'
UNIT = 'Lkotlin/Unit;'
LAMBDA = 'Lkotlin/jvm/internal/Lambda;'
CONTENT = 'Landroidx/activity/compose/ComponentActivityKt;'
TEXT = {'Landroidx/compose/material/TextKt;', 'Landroidx/compose/material3/TextKt;',
        'Landroidx/compose/foundation/text/BasicTextKt;'}
FACTORIES = {'Landroidx/compose/runtime/internal/ComposableLambdaKt;',
             'Landroidx/compose/runtime/internal/ComposableLambda_jvmKt;'}
RUNTIME = 'Landroidx/compose/runtime/ComposerKt;'
BRIDGED = {COMPOSER,MODIFIER,UNIT,LAMBDA,CONTENT,RUNTIME,*TEXT,*FACTORIES}


def render(program,body,depth):
    if not isinstance(body,Widget):
        raise ValueError('Expected a Compose Function2')
    composer = Widget(COMPOSER)
    layout = Widget('LinearLayout')
    composer.fields['layout'] = layout
    for result,params in (('V',(COMPOSER,'I')),
                          ('Ljava/lang/Object;',('Ljava/lang/Object;','Ljava/lang/Object;'))):
        key = body.kind,'invoke',result,params
        if key in program.code:
            program.invoke(key,[body,composer,1],depth)
            program.root = layout
            return
    raise ValueError('Unsupported Compose content signature '+body.kind)


def invoke(program,key,args,depth):
    owner,name,_,_ = key
    if owner==CONTENT and name in ('setContent','setContent$default'):
        return render(program,args[2],depth+1)
    if owner==LAMBDA and name=='<init>':
        args[0].fields['arity'] = args[1]
        return
    if owner in FACTORIES:
        if name in ('composableLambdaInstance','rememberComposableLambda'):
            return args[2]
        if name=='composableLambda':
            return args[3]
    if owner==RUNTIME:
        if name=='isTraceInProgress':
            return 0
        if name in ('sourceInformation','sourceInformationMarkerStart','sourceInformationMarkerEnd'):
            return
    if owner==COMPOSER:
        if name=='startRestartGroup':
            return args[0]
        if name in ('endRestartGroup','getSkipping'):
            return 0
        if name in ('changed','changedInstance','shouldExecute'):
            return 1
        if name in ('startReplaceableGroup','endReplaceableGroup','startReplaceGroup','endReplaceGroup'):
            return
    if owner in TEXT and name.split('-',1)[0] in ('Text','BasicText'):
        composer = next((v for v in args if isinstance(v,Widget) and v.kind==COMPOSER),None)
        if not composer or not isinstance(args[0],str):
            raise ValueError('Expected plain Compose text and an active Composer')
        children = composer.fields['layout'].children
        if len(children)>=512:
            raise ValueError('Oversized Compose tree')
        children.append(Widget('TextView',args[0]))
        return
    return NotImplemented
