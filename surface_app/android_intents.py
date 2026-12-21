"""Session-local Android intent targets, separate from the calling activity."""
from .native import Widget

SOUND = {'android.settings.SOUND_SETTINGS','android.settings.panel.action.VOLUME'}
MEDIA = {'android.intent.action.GET_CONTENT','android.intent.action.OPEN_DOCUMENT'}
ACCESS = 'android.settings.ACCESSIBILITY_SETTINGS'
LOCATION = 'android.settings.LOCATION_SOURCE_SETTINGS'
OVERLAY = 'android.settings.action.MANAGE_OVERLAY_PERMISSION'
DIAL = 'android.intent.action.DIAL'
PROFILE = 'android.app.action.PROVISION_MANAGED_PROFILE'
BATTERY = 'android.settings.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS'
WRITE = 'android.settings.action.MANAGE_WRITE_SETTINGS'
ADMIN = 'android.app.action.ADD_DEVICE_ADMIN'


def open_panel(vm,intent,request=None):
    action = intent.fields.get('action')
    generic = None
    if action not in SOUND | MEDIA | {ACCESS,LOCATION,OVERLAY,DIAL,PROFILE,ADMIN,BATTERY,WRITE}:
        generic = outside(intent)
        if generic is None:
            return False
    state = dict(action=action,request=request,previous=vm.dialog,intent=intent,generic=generic)
    if action==DIAL:
        uri = getattr(intent.fields.get('data'),'text','')
        state['digits'] = uri[4:68] if uri.startswith('tel:') else ''
    vm.dialog = Widget('SystemPanel',fields=state)
    vm.back = vm.back_stack
    render(vm)
    return True


SYSTEM_PREFIXES = ('android.settings.','android.app.action.','android.app.role.action.','android.net.wifi.',
                   'android.bluetooth.adapter.action.REQUEST','android.provider.','android.media.action.',
                   'android.os.storage.action.','android.service.','android.nfc.','android.credentials.','android.speech.',
                   'android.accounts.action.')
SYSTEM_ACTIONS = {'PICK','CREATE_DOCUMENT','RINGTONE_PICKER','INSERT','EDIT','CALL','DELETE','UNINSTALL_PACKAGE',
                  'INSTALL_PACKAGE','SET_WALLPAPER','APPLICATION_PREFERENCES','POWER_USAGE_SUMMARY','VOICE_COMMAND',
                  'ASSIST','MUSIC_PLAYER','SEARCH','MANAGE_NETWORK_USAGE','SHOW_APP_INFO','QUICK_VIEW'}


def outside(intent):
    """Title and lines for an intent that a phone's own apps would answer: settings, a browser, sharing.

    A session holds one app, so these screens state what is missing. They are not the real ones.
    """
    fields = intent.fields
    action = fields.get('action')
    if not isinstance(action,str):
        return None
    uri = str(getattr(fields.get('data'),'text','') or '')[:200]
    name = action.rsplit('.',1)[-1]
    label = name.replace('_',' ').capitalize()
    if action.startswith(SYSTEM_PREFIXES):
        return 'Settings' if action.startswith('android.settings.') else 'System',[
            label,*([uri] if uri else []),'This system screen is unavailable in this session.']
    if action=='android.intent.action.VIEW' and uri:
        if uri.startswith(('http://','https://')):
            return 'Open link',[uri,'No browser is installed in this session.']
        return 'Open with',[uri,'No app in this session can open this.']
    if action=='android.intent.action.WEB_SEARCH':
        return 'Web search',['No browser is installed in this session.']
    if action in ('android.intent.action.SEND','android.intent.action.SENDTO','android.intent.action.SEND_MULTIPLE',
                  'android.intent.action.CHOOSER'):
        return 'Share',[*([uri] if uri else []),'No app in this session can receive this.']
    if action=='android.intent.action.MAIN' and 'android.intent.category.HOME' in (fields.get('categories') or ()):
        return 'Home',['The home screen is outside this session.']
    if action.startswith('android.intent.action.') and name in SYSTEM_ACTIONS:
        return 'System',[label,*([uri] if uri else []),'This system screen is unavailable in this session.']
    return None


def render(vm):
    panel = vm.dialog
    panel.children.clear()
    state = panel.fields
    action = state['action']
    intent = state['intent'].fields
    def text(value):
        panel.children.append(Widget('TextView',value))
    def button(label,command):
        return Widget('Button',label,handler=True,fields={'panelCommand':command})
    def pair(left,right):
        panel.children.append(Widget('TableRow',children=[left,right]))
    if state.get('generic'):
        title,lines = state['generic']
        for line in lines:
            text(line)
    elif action in SOUND:
        title = 'Sound'
        text(f'Media volume {vm.media_volume} of 15')
        pair(button('Volume down','quieter'),button('Volume up','louder'))
    elif action==ACCESS:
        title = 'Accessibility'
        text(f'Text size {vm.text_percent}%')
        pair(button('Smaller text','smaller'),button('Larger text','larger'))
        text('No accessibility services installed in this session.')
    elif action==LOCATION:
        title = 'Location'
        text('No position provider is connected.')
        panel.children.append(button('Location on' if vm.location else 'Location off','location'))
    elif action==DIAL:
        title = 'Phone'
        text(state['digits'] or 'Enter number')
        for row in ('123','456','789','*0#'):
            panel.children.append(Widget('TableRow',children=[button(c,c) for c in row]))
        panel.children.append(button('Delete','delete'))
        text('Calls are unavailable in this session.')
    elif action in (OVERLAY,WRITE,BATTERY):
        title = {OVERLAY:'Display over other apps',WRITE:'Modify system settings',
                 BATTERY:'Battery optimization'}[action]
        uri = getattr(intent.get('data'),'text','')
        if uri.startswith('package:'):
            text(uri[8:])
        if action==BATTERY:
            package = uri[8:] if uri.startswith('package:') else ''
            exempt = vm.application.fields.get('energy_exempt',set())
            if package:
                panel.children.append(button('Optimize' if package in exempt else 'Allow background use','battery'))
        else:
            text('Off. This permission is unavailable in this session.')
    elif action in MEDIA:
        title = 'Choose a file'
        text(intent.get('type') or '*/*')
        text('No matching files in session storage.')
    elif action==PROFILE:
        title = 'Work profile'
        text('Managed profiles are unavailable in this session.')
    elif action==ADMIN:
        title = 'Device administrator'
        text('Administrator access is unavailable in this session.')
    state['setTitle'] = title
    panel.children.append(button('Cancel' if state['request'] is not None else 'Back','close'))


def command(vm,key):
    state = vm.dialog.fields
    if key=='close':
        vm.dialog = state['previous']
        request = state['request']
        if request is not None and request>=0:
            callback = vm.activity.kind,'onActivityResult','V',('I','I','Landroid/content/Intent;')
            vm.invoke(callback,[vm.activity,request,0,0],0,virtual=True)
        if not vm.activity.fields.get('finishing'):
            vm.resume()
        return
    if key in ('louder','quieter'):
        vm.media_volume = max(0,min(15,vm.media_volume+(1 if key=='louder' else -1)))
    elif key in ('larger','smaller'):
        vm.text_percent = max(80,min(150,vm.text_percent+(10 if key=='larger' else -10)))
    elif key=='battery':
        package = state['intent'].fields['data'].text[8:]
        vm.application.fields.setdefault('energy_exempt',set()).symmetric_difference_update({package})
    elif key=='location':
        vm.location = not vm.location
    elif key=='delete':
        state['digits'] = state['digits'][:-1]
    elif key in '0123456789*#' and len(state['digits'])<64:
        state['digits'] += key
    render(vm)

