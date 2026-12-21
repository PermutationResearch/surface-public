"""Guest GL view lifecycle. Android GL drawing is not available in the layout renderer."""


def invoke(vm,name,args):
    view = args[0]
    vm.gl_surface = True
    if name in ('setEGLContextClientVersion','setRenderer','setRenderMode','setPreserveEGLContextOnPause',
                'setEGLConfigChooser','setDebugFlags','setZOrderOnTop','setZOrderMediaOverlay'):
        view.fields[name] = args[1] if len(args)==2 else args[1:]
        return
    if name=='getRenderMode':
        return view.fields.get('setRenderMode',1)
    if name=='requestRender':
        view.fields['dirty'] = True
        return
    if name in ('onResume','onPause'):
        view.fields['paused'] = name=='onPause'
        return
    return NotImplemented
