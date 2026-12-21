"""Create or restart an isolated, persistent Android test AVD with a local Surface ID."""
import argparse
from pathlib import Path
import json
import os
import re
import subprocess
import sys
import time
from uuid import uuid4
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from surface_app.transports import Android,adb,geometry
from surface_app.httpd import Failure

SDK = Path(os.getenv('ANDROID_HOME',Path.home()/'Library/Android/sdk'))
ADB = os.getenv('SURFACE_ADB','adb')
HOME = Path(os.getenv('SURFACE_ANDROID_HOME',ROOT/'var/android-local')).resolve()
IMAGE = 'system-images/android-34/default/arm64-v8a'


def profile(slot,create=False,locale=None,zone=None):
    file = HOME/f'phone-{slot}.json'
    if file.exists():
        result = json.loads(file.read_text())
        if (locale and result['locale']!=locale) or (zone and result['zone']!=zone):
            raise ValueError('Choose a new slot for a different locale or time zone')
        # Older local profiles requested the legacy shared-net interface.
        result.pop('address',None)
        return result
    if not create:
        raise ValueError('Start this slot first')
    if not (SDK/'emulator/emulator').is_file() or not (SDK/IMAGE/'system.img').is_file():
        raise ValueError('Set ANDROID_HOME to an SDK with the emulator and Android 34 default arm64-v8a')
    locale = locale or 'en-US'
    zone = zone or 'Etc/UTC'
    if not re.fullmatch('[a-z]{2}-[A-Z]{2}',locale):
        raise ValueError('Use a language and region such as en-CA')
    ZoneInfo(zone)
    ident = uuid4().hex
    name = 'SurfaceQA_'+ident[:12]
    avd = HOME/(name+'.avd')
    HOME.mkdir(parents=True,exist_ok=True,mode=0o700)
    avd.mkdir(mode=0o700)
    (HOME/(name+'.ini')).write_text(f'avd.ini.encoding=UTF-8\npath={avd}\ntarget=android-34\n')
    (avd/'config.ini').write_text(f"""AvdId={name}
avd.ini.displayname={name}
avd.ini.encoding=UTF-8
abi.type=arm64-v8a
hw.cpu.arch=arm64
hw.cpu.ncore=2
hw.ramSize=1536
hw.lcd.width=720
hw.lcd.height=1280
hw.lcd.density=320
hw.gpu.enabled=yes
hw.gpu.mode=host
hw.keyboard=yes
hw.audioInput=no
hw.camera.back=none
hw.camera.front=none
hw.sdCard=no
disk.dataPartition.size=3G
fastboot.forceColdBoot=yes
image.sysdir.1={IMAGE}/
tag.id=default
target=android-34
""")
    result = dict(name=name,id='android-'+ident,slot=slot,serial='emulator-'+str(5578+slot*2),
                  locale=locale,zone=zone)
    with file.open('x') as stream:
        json.dump(result,stream)
    return result


def attached(p):
    states = [row.split() for row in adb(ADB,'devices').decode().splitlines()]
    for row in states:
        if row and row[0]==p['serial']:
            if row[1]!='device':
                return 'starting'
            names = adb(ADB,'-s',p['serial'],'emu','avd','name').decode().splitlines()
            if not names:
                return 'transition'
            if names[0]!=p['name']:
                raise ValueError('Port belongs to another emulator. Choose a different slot.')
            return 'attached'
    return 'offline'


def wifi_address(serial):
    output=adb(ADB,'-s',serial,'shell','ip -4 addr show dev wlan0').decode()
    match=re.search(r'inet ([0-9.]+)/',output)
    return match[1] if match else None


def duplicate_slots(p,address):
    duplicates=[]
    for file in HOME.glob('phone-*.json'):
        other=json.loads(file.read_text())
        if other['id']!=p['id'] and attached(other)=='attached' and wifi_address(other['serial'])==address:
            duplicates.append(other['slot'])
    return duplicates


def probe(p):
    state = attached(p)
    if state!='attached':
        return dict(p,state=state)
    dev = Android(ADB,p['serial'],p['name'])
    def prop(key):
        return dev.shell('getprop',key).strip()
    if prop('sys.boot_completed')!='1':
        return dict(p,state='starting')
    dev.identify()
    w,h = geometry(dev.capture())
    layers = dev.tree()
    address = wifi_address(p['serial'])
    conflicts = duplicate_slots(p,address) if address else []
    locale = prop('persist.sys.locale') or prop('ro.product.locale')
    timezone = prop('persist.sys.timezone')
    matches = dict(private_wifi=bool(address) and not conflicts,locale=locale==p['locale'],zone=timezone==p['zone'])
    return dict(p,state='ready' if layers and all(matches.values()) else 'starting',
                width=w,height=h,layers=len(layers),android=dev.version,private_ip=address,
                address_conflicts=conflicts,guest_locale=locale,guest_zone=timezone,matches=matches)


def start(p):
    log = HOME/(p['name']+'.log')
    child = None
    if attached(p)=='offline':
        args = [SDK/'emulator/emulator','-avd',p['name'],'-port',p['serial'].split('-')[1],
                '-no-window','-no-snapshot','-no-audio','-no-boot-anim','-gpu','host',
                '-timezone',p['zone'],'-change-locale',p['locale']]
        with log.open('ab') as out:
            child = subprocess.Popen(args,stdin=subprocess.DEVNULL,stdout=out,stderr=subprocess.STDOUT,
                         start_new_session=True,env=dict(os.environ,ANDROID_HOME=str(SDK),ANDROID_AVD_HOME=str(HOME)))
    deadline = time.monotonic()+900
    last = ''
    while time.monotonic()<deadline:
        if child and child.poll() is not None:
            raise ValueError(f'Emulator exited ({child.returncode}). See {log}')
        try:
            result = probe(p)
            if result['state']=='ready':
                return dict(result,reused=child is None)
            last=result['state']
        except (Failure,IndexError) as error:
            last=str(error)
        time.sleep(3)
    raise ValueError(f'Android not ready ({last}). See {log}')


def check(p):
    """Drive the real local Dashboard API. No remote account or installed APK needed."""
    import secrets
    from urllib.request import Request,urlopen
    from urllib.error import HTTPError
    port = int(os.getenv('SURFACE_IOS_PORT','8795'))
    folder = Path(os.getenv('SURFACE_OPTCHAT_DIR',ROOT/'var/surface-local'))
    token = os.getenv('SURFACE_TOKEN') or (folder/'access-token').read_text().strip()
    def api(path,data=None):
        request = Request(f'http://127.0.0.1:{port}/v1/devices'+path,
                          data=None if data is None else json.dumps(data).encode(),
                          headers={'Authorization':'Bearer '+token,'Content-Type':'application/json'})
        try:
            with urlopen(request,timeout=75) as response:
                return response.read() if path.endswith('.png') else json.load(response)
        except HTTPError as error:
            with error:
                raise ValueError(f'Surface {error.code} on {path}') from error
    identity = p['id']
    if not any(d['id']==identity for d in api('')['devices']):
        raise ValueError('Managed phone unavailable on this dashboard')
    owner='local-check-'+secrets.token_hex(8)
    claim=api('/claim',dict(id=identity,agent=owner,seconds=120))
    if claim['id']!=identity:
        api('/'+claim['id']+'/release',dict(agent=owner))
        raise ValueError('Server did not honor requested phone ID')
    prefix='/'+identity
    def act(**action):
        result=api(prefix+'/actions',dict(agent=owner,actions=[action]))
        if not result['ok']:
            raise ValueError(action['type']+' failed: '+result.get('detail','Action failed'))
    def view():
        tree=api(prefix+'/tree')['layers']
        image=api(prefix+'/screenshot.png')
        if not tree or geometry(image)!=(claim['width'],claim['height']):
            raise ValueError('Missing UI or wrong screen dimensions')
        return tree,image
    try:
        act(type='home')
        time.sleep(1)
        home,before=view()
        act(type='open',app='com.android.settings')
        for _ in range(5):
            time.sleep(1)
            settings,after=view()
            if home!=settings and before!=after and any(
                    row['testID'] in ('search_action_bar','homepage_container','main_content','settings_homepage_container')
                    or row['text'] in ('Network & internet','Settings') for row in settings):
                break
        else:
            raise ValueError('Settings was not visible in the UI tree and screenshot')
        act(type='home')
        time.sleep(1)
        returned,final=view()
        if returned==settings or final==after:
            raise ValueError('Home did not change the screen')
        return dict(id=identity,verified=True,size=geometry(final),
                    layers=[len(home),len(settings),len(returned)])
    finally:
        api(prefix+'/release',dict(agent=owner))


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action',choices=['start','status','stop','check'])
    parser.add_argument('--slot',type=int,choices=range(1,6),default=1)
    parser.add_argument('--locale')
    parser.add_argument('--zone')
    args=parser.parse_args()
    try:
        p=profile(args.slot,args.action=='start',args.locale,args.zone)
        if args.action=='start':
            result=start(p)
        elif args.action=='check':
            result=check(p)
        elif args.action=='status':
            result=probe(p)
        else:
            state=attached(p)
            if state in ('starting','transition'):
                raise ValueError('Cannot verify device ownership yet')
            if state=='attached':
                adb(ADB,'-s',p['serial'],'emu','kill')
                for _ in range(120):
                    if not any(row.split()[:1]==[p['serial']] for row in adb(ADB,'devices').decode().splitlines()):
                        break
                    time.sleep(.5)
                else:
                    raise ValueError('Shutdown pending')
            result=dict(p,state='offline')
        print(json.dumps(result))
    except (Failure,ValueError,OSError,ZoneInfoNotFoundError) as e:
        parser.error(str(e))


if __name__=='__main__':
    main()
