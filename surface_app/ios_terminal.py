"""Guest libvterm text buffer. Session-local commands, no host files or processes."""
from .arm_memory import HEAP
from .native import Widget


def input_line(image, kind, text):
    """Pass keyboard events to the compiled UIKeyInput responder."""
    target = next(addr for addr,owner in image.instances.items()
                  if (owner,'insertText:') in image.methods)
    if kind=='backspace':
        image.call(target,'deleteBackward',[])
    elif kind=='clear':
        image.terminal.fields['line'] = ''
    else:
        if len(text)>512:
            raise ValueError('Paste up to 512 characters at a time')
        image.call(target,'insertText:',['\n' if kind=='enter' else text])


def command(image, screen):
    """Built-ins live entirely in this session. Never open a file or run a process."""
    import shlex
    from posixpath import join,normpath
    state = screen.fields
    line = state['line']
    state['line'] = ''
    output = ''
    try:
        words = shlex.split(line)
    except ValueError as exc:
        words,output = [],str(exc)
    if words:
        verb,*args = words
        if verb=='echo':
            output = ' '.join(args)
        elif verb=='pwd':
            output = state['cwd']
        elif verb=='whoami':
            output = 'guest'
        elif verb=='help':
            output = 'Built-ins: echo pwd whoami cd ls clear help'
        elif verb in ('ls','cd'):
            dest = normpath(join(state['cwd'],args[0] if args else '/guest' if verb=='cd' else '.'))
            if dest not in ('/','/guest','/tmp'):
                output = 'No such guest directory'
            elif verb=='cd':
                state['cwd'] = dest
            elif dest=='/':
                output = 'guest  tmp'
        elif verb=='clear':
            screen.text = ''
            return
        else:
            output = verb+': command unavailable'
    reply = '$ '+line+'\n'+output+'\n'
    image.call(state['receiver'],'feed:',[reply],image.callback_depth+2)


def terminal(image, call, r, string):
    if call == '_vterm_new':
        screen = Widget('UILabel')
        if hasattr(image,'terminal'):
            image.terminal.visible = False
        image.terminal = screen
        screen.fields.update(rows=r[0],columns=r[1],line='',cwd='/guest')
        image.root.children.append(screen)
        return screen
    if call.startswith('_vterm_') and isinstance(r[0],Widget):
        screen = r[0]
        if call in ('_vterm_obtain_state','_vterm_obtain_screen'):
            return screen
        if call == '_vterm_output_set_callback':
            screen.fields['receiver'] = r[2]
            return 0
        if call == '_vterm_keyboard_unichar':
            if len(screen.fields['line'])>=512:
                raise ValueError('Guest command too long')
            screen.fields['line'] += chr(r[1])
            return 0
        if call == '_vterm_keyboard_key':
            if r[1]==1:
                command(image,screen)
            elif r[1]==3:
                screen.fields['line'] = screen.fields['line'][:-1]
            return 0
        if call == '_vterm_input_write':
            text = string(image,r[1]).encode()[:min(r[2],4096)].decode(errors='replace')
            screen.text = (screen.text+'\n'+text).replace('\r','').strip()[-4096:]
            return len(text.encode())
        if call == '_vterm_screen_reset':
            screen.text = ''
            return 0
        if call == '_vterm_set_size':
            screen.fields.update(rows=r[1],columns=r[2])
            return 0
        if call in ('_vterm_set_utf8','_vterm_state_set_default_colors',
                    '_vterm_state_set_palette_color','_vterm_screen_set_callbacks',
                    '_vterm_screen_enable_altscreen','_vterm_screen_set_damage_merge',
                    '_vterm_screen_flush_damage','_vterm_free'):
            return 0
    # POSIX process and filesystem services are deliberately unavailable.
    if call=='_forkpty' and hasattr(image,'terminal'):
        from .arm_memory import write
        image.pty_id = getattr(image,'pty_id',100)+1
        write(image,r[0],image.pty_id,4)
        return image.pty_id
    if call in ('_fcntl','_ioctl') and hasattr(image,'terminal'):
        return 0
    if call in ('_forkpty','_execve','_access','_kill'):
        return -1
    if call == '___error':
        image.memory[HEAP+0x7fff000] = 78
        return HEAP+0x7fff000
    if call == '_strerror':
        return 'No guest shell available' if r[0] == 78 else 'Guest I/O unavailable'
    if call == '_getuid':
        return 501
    if call == '_getpwuid':
        return 0
    if call == '_NSHomeDirectory':
        return '/guest'
    if call == '_strrchr':
        text = string(image,r[0])
        offset = text.rfind(chr(r[1]&255))
        return r[0]+offset if offset>=0 and isinstance(r[0],int) else 0
    if call == '_strlen':
        return len(string(image,r[0]).encode())
    if call == '_strdup':
        return string(image,r[0])
    if call == '_asprintf':
        return -1
    return NotImplemented
