"""Check the standalone Surface runtime from the repository root without downloading inputs."""
import argparse
import ast
import os
from pathlib import Path
import re
import subprocess
import sys


def checks(full):
    for path in [Path('test_surface.py'),*sorted(Path('scripts').glob('test-*.py'))]:
        args = []
        if path.name=='test-server.py':
            args = ['./surface']
        if path.name in ('test-native-apps.py','test-packaged-apps.py'):
            directory = (os.getenv('NATIVE_INPUTS','var/native-apps') if path.name=='test-native-apps.py'
                         else os.getenv('PACKAGE_INPUTS'))
            if not directory or not Path(directory).is_dir():
                yield path.name, None
                continue
            args = [directory]
        yield path.name, [sys.executable,'-B',str(path),*args]
    if full:
        for folder in ('rn-host/test','phone-agent/test','social-vision/tests'):
            paths = sorted(Path(folder).glob('*.test.mjs'))
            if not paths:
                raise ValueError('No tests in '+folder)
            yield folder,['node','--test',*map(str,paths)]
        yield 'test-builds.sh',['sh','scripts/test-builds.sh']
        yield 'test-workspace.cjs',['node','scripts/test-workspace.cjs']
        yield 'test-ios-vm.cjs',['node','scripts/test-ios-vm.cjs','./surface','--browser']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--full',action='store_true',help='also compile preview fixtures and run browser tests')
    parser.add_argument('--strict',action='store_true',help='fail for missing optional fixtures or skipped tests')
    args = parser.parse_args()
    if not Path('surface_app').is_dir() or not Path('test_surface.py').is_file():
        parser.error('Run from the Surface repository root')
    sources = [Path('surface'),Path('test_surface.py')]
    for folder in ('surface_app','scripts','rn-host/src'):
        sources.extend(Path(folder).rglob('*.py'))
    for path in sources:
        ast.parse(path.read_bytes(),filename=str(path))
    print(f'Parsed {len(sources)} Python sources',flush=True)
    js = []
    for folder in ('surface_app','scripts','rn-host/src','rn-host/shim','phone-agent/src','social-vision'):
        js.extend(p for p in Path(folder).rglob('*') if p.suffix in ('.js','.cjs','.mjs') and 'node_modules' not in p.parts)
    for path in js:
        subprocess.run(['node','--check',str(path)],check=True)
    print(f'Parsed {len(js)} JavaScript sources',flush=True)
    failed,missing = [],[]
    passed = tests = skipped = 0
    env = dict(os.environ,PYTHONDONTWRITEBYTECODE='1')
    if args.full and Path('var/native-releases').is_dir():
        env.setdefault('TEST_RELEASES','1')
    if Path('var/native-apps').is_dir():
        env.setdefault('NATIVE_INPUTS',str(Path('var/native-apps').resolve()))
    for name,cmd in checks(args.full):
        if not cmd:
            missing.append(name)
            print('SKIP',name,'missing inputs',flush=True)
            continue
        try:
            # The offline GPU test explicitly checks the no-context path.
            child_env = dict(env)
            if name=='test-ios-tools.py' or name.endswith('.cjs'):
                child_env.pop('SURFACE_METAL',None)
            result = subprocess.run(cmd,env=child_env,capture_output=True,text=True,timeout=300)
        except (OSError,subprocess.TimeoutExpired) as exc:
            print('FAIL',name,exc,flush=True)
            failed.append(name)
            continue
        output = result.stdout+result.stderr
        total = re.search(r'Ran (\d+) tests? in',output)
        n = int(total[1]) if total else 0
        skip = re.search(r'skipped=(\d+)',output)
        count = int(skip[1]) if skip else 0
        if result.returncode or (name.endswith('.py') and not n and not count):
            failed.append(name)
            print('FAIL',name,output,flush=True)
            continue
        tests += n
        skipped += count
        if (n and count<n) or not name.endswith('.py'):
            passed += 1
            print('PASS',name,f'{n} tests, {count} skipped' if n else output.strip()[-480:],flush=True)
        else:
            missing.append(name)
            print('SKIP',name,output.strip()[-300:],flush=True)
    print(f'{passed} suites passed, {tests} Python tests reported, {skipped} skips')
    print('Missing or fully skipped:',missing)
    print('Failed:',failed)
    return int(bool(failed or args.strict and (missing or skipped)))


if __name__=='__main__':
    raise SystemExit(main())
