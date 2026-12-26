"""Bounded Magic Scraper adapter. Surface starts only when the operator asks."""
import ipaddress
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
PIN = json.loads((ROOT / 'third_party' / 'magic-scraper.json').read_text())
RUN_ID = re.compile(r'^[0-9a-f]{32}$')
FIELD = re.compile(r'^[A-Za-z_][A-Za-z0-9_]{0,63}$')
PROFILE = re.compile(r'^[A-Za-z0-9][A-Za-z0-9._-]{0,47}$')
MAX_PAGES = 20
MAX_FIELDS = 40
MAX_SELECTOR = 200
TIMEOUT = 180
OUTPUT_LIMIT = 2 << 20
INSTALL = 'Install Magic Scraper with python3 scripts/install-magic-scraper.py'


class ScrapeError(ValueError):
    def __init__(self, code, reason):
        super().__init__(reason)
        self.code = code


def data_dir(folder):
    path = Path(folder).resolve() / 'magic-scraper'
    path.mkdir(parents=True, exist_ok=True, mode=0o700)
    return path


def program():
    named = os.getenv('SURFACE_MAGIC_SCRAPER')
    if named in ('off', 'none', '0'):
        return None
    if named:
        return named
    venv = ROOT / 'var' / 'magic-scraper' / 'venv'
    local = venv / ('Scripts/magic-scraper.exe' if os.name == 'nt' else 'bin/magic-scraper')
    if local.is_file():
        return str(local)
    return shutil.which('magic-scraper')


def command(binary):
    if binary.endswith('.py'):
        return [sys.executable, '-B', binary]
    python = Path(binary).parent / ('python.exe' if os.name == 'nt' else 'python')
    helper = Path(__file__).with_name('magic_scraper_call.py')
    if python.is_file() and helper.is_file():
        return [str(python), '-B', str(helper)]
    return [binary]


def status(folder=None):
    binary = program()
    info = dict(installed=bool(binary), pin=PIN, data=None, program=binary)
    if folder is not None:
        info['data'] = str(data_dir(folder))
    if not binary:
        info['detail'] = INSTALL
        return info
    try:
        out = subprocess.run(command(binary) + ['--version'], capture_output=True, text=True, timeout=15)
        info['version'] = (out.stdout or out.stderr).strip() or None
        if out.returncode:
            info['installed'] = False
            info['detail'] = 'magic-scraper did not report a version'
        extras = subprocess.run(command(binary) + ['status-extras'], capture_output=True, text=True, timeout=15)
        if extras.returncode == 0 and extras.stdout.strip().startswith('{'):
            info['extras'] = json.loads(extras.stdout)
    except (OSError, subprocess.TimeoutExpired, json.JSONDecodeError) as error:
        info['installed'] = False
        info['detail'] = str(error)
    return info


def public_url(url, allow_private=False):
    if not isinstance(url, str) or not url or len(url) > 8000:
        raise ScrapeError(400, 'Give an http or https URL')
    parts = urlsplit(url)
    if parts.scheme not in ('http', 'https') or not parts.hostname:
        raise ScrapeError(400, 'Give an http or https URL')
    if parts.username is not None or parts.password is not None:
        raise ScrapeError(400, 'URLs with credentials are refused')
    host = parts.hostname
    port = parts.port or (443 if parts.scheme == 'https' else 80)
    allow_private = allow_private or os.getenv('SURFACE_SCRAPE_ALLOW_PRIVATE') == '1'
    try:
        addresses = [ipaddress.ip_address(host)]
    except ValueError:
        try:
            found = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
        except socket.gaierror as error:
            raise ScrapeError(400, 'The host did not resolve') from error
        addresses = []
        for item in found:
            addresses.append(ipaddress.ip_address(item[4][0]))
    if not addresses:
        raise ScrapeError(400, 'The host did not resolve')
    if not allow_private:
        for address in addresses:
            if local_address(address):
                raise ScrapeError(400, 'Private and local addresses are refused')
    return url


LOCAL_NETS = tuple(ipaddress.ip_network(net) for net in (
    '0.0.0.0/8', '10.0.0.0/8', '100.64.0.0/10', '127.0.0.0/8', '169.254.0.0/16',
    '172.16.0.0/12', '192.168.0.0/16', '224.0.0.0/4', '::1/128', '::/128',
    'fc00::/7', 'fe80::/10', 'ff00::/8'))


def local_address(address):
    return any(address in net for net in LOCAL_NETS)


def selector(value, what):
    if value is None:
        return None
    if not isinstance(value, str) or not value.strip() or len(value) > MAX_SELECTOR or '\n' in value:
        raise ScrapeError(400, 'Invalid %s' % what)
    return value.strip()


def fields_of(value):
    if value in (None, {}, []):
        return {}
    if not isinstance(value, dict) or len(value) > MAX_FIELDS:
        raise ScrapeError(400, 'fields must be an object of at most 40 names')
    out = {}
    for name, css in value.items():
        if not isinstance(name, str) or not FIELD.fullmatch(name):
            raise ScrapeError(400, 'Invalid field name')
        out[name] = selector(css, 'field selector')
    return out


def run_id_of(value):
    if not isinstance(value, str) or not RUN_ID.fullmatch(value):
        raise ScrapeError(400, 'run_id must be 32 hex characters')
    return value


def invoke(folder, args):
    binary = program()
    if not binary:
        raise ScrapeError(503, INSTALL)
    env = os.environ.copy()
    env['MAGIC_SCRAPER_DATA_DIR'] = str(data_dir(folder))
    blood = env.get('SURFACE_BLOOD_BROWSER')
    if blood and os.path.dirname(blood):
        env['SURFACE_BLOOD_BROWSER'] = os.path.abspath(blood)
    env['PYTHONDONTWRITEBYTECODE'] = '1'
    try:
        done = subprocess.run(command(binary) + args, capture_output=True, text=True,
                              timeout=TIMEOUT, env=env, cwd=str(data_dir(folder)))
    except subprocess.TimeoutExpired as error:
        raise ScrapeError(504, 'Magic Scraper took too long') from error
    except OSError as error:
        raise ScrapeError(503, 'Could not start Magic Scraper: %s' % error) from error
    raw = done.stdout or ''
    if len(raw.encode()) > OUTPUT_LIMIT:
        raise ScrapeError(502, 'Magic Scraper output was too large')
    try:
        payload = json.loads(raw) if raw.strip() else {}
    except json.JSONDecodeError as error:
        detail = (done.stderr or raw or 'Magic Scraper failed').strip().splitlines()
        raise ScrapeError(502, detail[-1] if detail else 'Magic Scraper failed') from error
    if not isinstance(payload, dict):
        raise ScrapeError(502, 'Magic Scraper returned no object')
    payload.setdefault('ok', done.returncode == 0 and payload.get('status') in (
        None, 'ok', 'prepared', 'stored', 'expired', 'not_saved'))
    if done.returncode not in (0, 2) and not payload.get('status'):
        detail = (done.stderr or 'Magic Scraper failed').strip().splitlines()
        raise ScrapeError(502, detail[-1] if detail else 'Magic Scraper failed')
    return payload


def scrape(folder, body):
    if not isinstance(body, dict):
        raise ScrapeError(400, 'Expected a JSON object')
    unknown = set(body) - {'url', 'allow_private', 'max_pages', 'render', 'row', 'fields', 'next_selector', 'required', 'profile'}
    if unknown:
        raise ScrapeError(400, 'Unknown scrape option')
    allow_private = body.get('allow_private', False)
    if not isinstance(allow_private, bool):
        raise ScrapeError(400, 'allow_private must be a boolean')
    url = public_url(body.get('url'), allow_private)
    pages = body.get('max_pages', 1)
    if not isinstance(pages, int) or isinstance(pages, bool) or not 1 <= pages <= MAX_PAGES:
        raise ScrapeError(400, 'max_pages must be 1 to 20')
    render = body.get('render', 'off')
    if render not in ('off', 'auto', 'always'):
        raise ScrapeError(400, 'render must be off, auto or always')
    args = ['scrape', url, '--render', render, '--max-pages', str(pages)]
    if allow_private:
        args.append('--allow-private')
    row = selector(body.get('row'), 'row selector')
    if row:
        args += ['--row', row]
    for name, css in fields_of(body.get('fields')).items():
        args += ['--field', '%s=%s' % (name, css)]
    nxt = selector(body.get('next_selector'), 'next selector')
    if nxt:
        args += ['--next-selector', nxt]
    required = body.get('required') or []
    if not isinstance(required, list) or len(required) > MAX_FIELDS:
        raise ScrapeError(400, 'required must be a list of field names')
    for name in required:
        if not isinstance(name, str) or not FIELD.fullmatch(name):
            raise ScrapeError(400, 'Invalid required field')
        args += ['--required', name]
    profile = body.get('profile')
    if profile:
        args += ['--profile', profile_of(profile)]
    return invoke(folder, args)


def profile_of(value):
    if not isinstance(value, str) or not PROFILE.fullmatch(value):
        raise ScrapeError(400, 'profile must be a short name of letters, digits, dots, dashes or underscores')
    return value


def prepare(folder, body):
    if not isinstance(body, dict):
        raise ScrapeError(400, 'Expected a JSON object')
    unknown = set(body) - {'profile', 'url', 'ready_selector', 'headed', 'max_seconds'}
    if unknown:
        raise ScrapeError(400, 'Unknown scrape option')
    profile = profile_of(body.get('profile'))
    url = public_url(body.get('url'))
    ready = selector(body.get('ready_selector'), 'ready selector')
    if not ready:
        raise ScrapeError(400, 'Give ready_selector for the signed-in page')
    args = ['prepare-session', profile, url, '--ready-selector', ready]
    if body.get('headed'):
        args.append('--headed')
    seconds = body.get('max_seconds', 300 if body.get('headed') else 60)
    if not isinstance(seconds, (int, float)) or isinstance(seconds, bool) or not 1 <= float(seconds) <= 600:
        raise ScrapeError(400, 'max_seconds must be 1 to 600')
    args += ['--max-seconds', str(seconds)]
    return invoke(folder, args)


def inspect_profile(folder, profile):
    return invoke(folder, ['inspect-session', profile_of(profile)])


def read(folder, run_id, section='records', limit=25, offset=0):
    run_id_of(run_id)
    if section not in ('records', 'pages', 'tables', 'warnings'):
        raise ScrapeError(400, 'section must be records, pages, tables or warnings')
    if not isinstance(limit, int) or isinstance(limit, bool) or not 1 <= limit <= 100:
        raise ScrapeError(400, 'limit must be 1 to 100')
    if not isinstance(offset, int) or isinstance(offset, bool) or offset < 0 or offset > 100000:
        raise ScrapeError(400, 'offset must be 0 or more')
    return invoke(folder, ['read', run_id, '--section', section, '--limit', str(limit),
                           '--offset', str(offset)])


def cli(args, folder):
    if not args or args[0] in ('-h', '--help'):
        print('surface scrape status')
        print('surface scrape native COMMAND [OPTIONS]  (full local Magic Scraper CLI)')
        print('surface scrape URL [--allow-private] [--max-pages N] [--render off|auto|always] [--profile NAME]')
        print('                 [--row CSS] [--field NAME=CSS] [--next-selector CSS] [--required FIELD]')
        print('surface scrape prepare PROFILE URL --ready-selector CSS [--headed] [--max-seconds N]')
        print('surface scrape inspect PROFILE')
        print('surface scrape read RUN_ID [--section records] [--limit N] [--offset N]')
        return 0
    if args[0] == 'native':
        binary = program()
        if not binary:
            raise ScrapeError(503, INSTALL)
        cmd = command(binary)
        if len(cmd) == 1 or binary.endswith('.py'):
            raise ScrapeError(503, 'Native commands require the Magic Scraper virtual environment')
        env = dict(os.environ, MAGIC_SCRAPER_DATA_DIR=str(data_dir(folder)))
        return subprocess.run(cmd + args, env=env).returncode
    if args[0] == 'status':
        info = status(folder)
        print(json.dumps(info, indent=2))
        return 0 if info.get('installed') else 1
    if args[0] == 'inspect':
        if len(args) < 2:
            raise ScrapeError(400, 'Name the profile to inspect')
        print(json.dumps(inspect_profile(folder, args[1]), indent=2))
        return 0
    if args[0] == 'prepare':
        if len(args) < 3:
            raise ScrapeError(400, 'Name the profile and the page to prepare')
        body = {'profile': args[1], 'url': args[2], 'headed': False}
        rest = args[3:]
        while rest:
            flag = rest.pop(0)
            if flag == '--headed':
                body['headed'] = True
                continue
            if not rest:
                raise ScrapeError(400, 'Missing value for %s' % flag)
            value = rest.pop(0)
            if flag == '--ready-selector':
                body['ready_selector'] = value
            elif flag == '--max-seconds':
                body['max_seconds'] = float(value)
            else:
                raise ScrapeError(400, 'Unknown scrape option')
        result = prepare(folder, body)
        print(json.dumps(result, indent=2))
        return 0 if result.get('ok', True) else 2
    if args[0] == 'read':
        if len(args) < 2:
            raise ScrapeError(400, 'Name the run to read')
        section, limit, offset = 'records', 25, 0
        rest = args[2:]
        while rest:
            flag = rest.pop(0)
            if not rest:
                raise ScrapeError(400, 'Missing value for %s' % flag)
            value = rest.pop(0)
            if flag == '--section':
                section = value
            elif flag == '--limit':
                limit = int(value)
            elif flag == '--offset':
                offset = int(value)
            else:
                raise ScrapeError(400, 'Unknown scrape option')
        print(json.dumps(read(folder, args[1], section, limit, offset), indent=2))
        return 0
    private = args[0] == '--allow-private'
    if private:
        args = args[1:]
    if not args:
        raise ScrapeError(400, 'Give an http or https URL')
    body = {'url': args[0], 'fields': {}, 'required': [], 'allow_private': private}
    rest = args[1:]
    while rest:
        flag = rest.pop(0)
        if flag == '--allow-private':
            body['allow_private'] = True
            continue
        if not rest:
            raise ScrapeError(400, 'Missing value for %s' % flag)
        value = rest.pop(0)
        if flag == '--max-pages':
            body['max_pages'] = int(value)
        elif flag == '--render':
            body['render'] = value
        elif flag == '--row':
            body['row'] = value
        elif flag == '--next-selector':
            body['next_selector'] = value
        elif flag == '--required':
            body['required'].append(value)
        elif flag == '--field':
            name, sep, css = value.partition('=')
            if not sep:
                raise ScrapeError(400, 'Use --field NAME=CSS')
            body['fields'][name] = css
        elif flag == '--profile':
            body['profile'] = value
        else:
            raise ScrapeError(400, 'Unknown scrape option')
    result = scrape(folder, body)
    print(json.dumps(result, indent=2))
    return 0 if result.get('ok') else 2
