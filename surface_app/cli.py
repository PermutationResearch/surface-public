"""Surface entry point. No package installation, compilation or network setup."""
import argparse
import json
import os
from pathlib import Path
import sys
import threading
import time

from .application import Application
from .importers import read_spec
from .httpd import Failure, serve
from .machines import Progress, avds, manage_ios, start_android, vm_socket, samsung, resume_ios
from .simulator import Simulator


def parser():
    p = argparse.ArgumentParser(prog='surface')
    sub = p.add_subparsers(dest='command', required=True)
    web = sub.add_parser('serve')
    web.add_argument('--bind', default='127.0.0.1:8790')
    web.add_argument('--adb', default=os.getenv('SURFACE_ADB', 'adb'))
    web.add_argument('--local-dashboard', action='store_true')
    ios = web.add_mutually_exclusive_group()
    ios.add_argument('--no-ios', action='store_true')
    ios.add_argument('--ios-on-demand', action='store_true', help='Allow starting the selected saved iPhone from Builds')
    sub.add_parser('ios').add_argument('action', choices=['start', 'stop', 'status', 'check', 'resume'])
    sub.add_parser('samsung')
    sub.add_parser('android').add_argument('avd', nargs='?')
    source = sub.add_parser('source',help='Run a trusted registered React Native screen in Node')
    source.add_argument('path',type=Path)
    source.add_argument('--platform',choices=['ios','android','surface'],default='ios')
    source.add_argument('--device',default='phone')
    source.add_argument('--event',action='append',default=[],help='press:label or type:field=text')
    source.add_argument('--png',type=Path,help='Save the last Surface frame')
    source.add_argument('--spec-out',type=Path,help='Save the final static layout for the workspace')
    run = sub.add_parser('run')
    run.add_argument('--app', default='condo')
    run.add_argument('--spec', type=Path)
    run.add_argument('--script', type=Path)
    run.add_argument('--controller', help='Run a named Objective-C view controller from an iOS build')
    run.add_argument('--native', action='store_true', help='Only use the DEX or ARM64 interpreter')
    run.add_argument('--device', default='phone')
    run.add_argument('--png', type=Path)
    sub.add_parser('chat')
    sub.add_parser('bench').add_argument('--sessions', type=int, default=100)
    scrape = sub.add_parser('scrape')
    scrape.add_argument('--allow-private', action='store_true', help='Permit private addresses for this scrape')
    scrape.add_argument('args', nargs=argparse.REMAINDER)
    return p


def execute(a):
    if a.command == 'serve':
        folder = os.getenv('SURFACE_OPTCHAT_DIR', 'var/surface-stdlib')
        app = Application(folder, a.adb, None if a.no_ios else vm_socket())
        if a.ios_on_demand:
            from .ios_host import IOSHost
            app.ios_host = IOSHost()
        if not a.no_ios:
            pipe = sys.stdin if os.getenv('SURFACE_IOS_PROGRESS_STDIN') == '1' else None
            threading.Thread(target=Progress().run, args=(app.devices, pipe), daemon=True).start()
        serve(app, a.bind, a.local_dashboard)
    elif a.command == 'ios':
        if a.action == 'resume':
            return resume_ios()
        from .ios_host import IOSHost, verify
        if a.action=='check':
            result = verify(vm_socket())
        elif os.getenv('SURFACE_IOS_LEGACY')=='1':
            return manage_ios(a.action)
        else:
            host = IOSHost()
            result = {'status':host.status, 'start':host.start, 'stop':host.stop}[a.action]()
        print(json.dumps(result))
    elif a.command == 'samsung':
        return samsung()
    elif a.command == 'android':
        print(json.dumps(start_android(a.avd) if a.avd else avds()))
    elif a.command == 'source':
        from .source import run
        return run(a)
    elif a.command == 'run':
        from .pixels import draw, png
        opts = {'device': a.device, 'app': a.app}
        binary = a.spec and a.spec.suffix.lower() in ('.apk', '.ipa', '.dex', '.macho')
        if a.controller:
            if not binary or a.spec.suffix.lower() not in ('.ipa','.macho'):
                raise Failure(400,'--controller requires an IPA or Mach-O')
            a.native = True
        if a.native and not binary:
            raise Failure(400, '--native needs --spec with an APK, IPA, DEX or Mach-O file')
        if binary:
            from .builds import open_native
            from .packages import Package, MAX_BUILD
            with a.spec.open('rb') as source:
                data = source.read(MAX_BUILD+1)
                package = None if a.native else Package.detect(data)
            if package:
                from .webview import WebSession
                from .simulator import PROFILES
                if a.device not in PROFILES:
                    raise Failure(400, 'Unknown device profile')
                session = WebSession('cli', package, a.device)
                try:
                    result = session.perform(json.loads(a.script.read_text())) if a.script else {'ok': True}
                    print(json.dumps(dict(result, package=package.info, **session.scene())))
                    if a.png:
                        a.png.write_bytes(session.render.screenshot())
                    return int(not result.get('ok', True))
                finally:
                    session.close()
            sim = open_native(data, a.device, a.controller)
        else:
            if a.spec:
                opts['spec'] = read_spec(a.spec)
            sim = Simulator(opts)
        result = sim.run(json.loads(a.script.read_text())) if a.script else sim.observe()
        if hasattr(sim, 'native'):
            result = dict(result, native=sim.native)
        print(json.dumps(result))
        if a.png:
            a.png.write_bytes(png(sim.width, sim.height, draw(sim.width, sim.height, sim.nodes)))
        return int(not result.get('ok', True))
    elif a.command == 'scrape':
        from .scrape import ScrapeError, cli
        folder = os.getenv('SURFACE_OPTCHAT_DIR', 'var/surface-stdlib')
        try:
            return cli(['--allow-private', *a.args] if a.allow_private else a.args, folder)
        except ScrapeError as error:
            print(error, file=sys.stderr)
            return 1
    elif a.command == 'bench':
        start = time.monotonic()
        sessions = [Simulator({}) for _ in range(a.sessions)]
        print(json.dumps(dict(sessions=len(sessions), seconds=time.monotonic()-start)))
    else:
        app = Application(os.getenv('SURFACE_OPTCHAT_DIR', 'var/surface-stdlib'), 'off', None)
        key = app.create({}, True)['chat']['id']
        print(json.dumps(app.route('POST', ['chats', key, 'subagents'], {'task': 'ticket'})))


def main():
    os.umask(0o077)
    try:
        return execute(parser().parse_args())
    except (Failure, OSError, ValueError, KeyError, IndexError) as error:
        print(error, file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 0
