"""Compare the local Surface entry points with the installed Magic Scraper package."""
import argparse
import asyncio
import os
import subprocess
import sys
import tempfile

from magic_scraper.cli import parser
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

from magic_test_support import ROOT, SURFACE, check_launcher

NATIVE = [str(SURFACE), 'scrape', 'native']
ENTRY = """from importlib.metadata import distribution
import sys
sys.argv.pop(0)
scripts = distribution('magic-scraper-v3').entry_points
sys.exit(next(s for s in scripts if s.group == 'console_scripts' and s.name == sys.argv[0]).load()())
"""


async def schemas(command, env):
    spec = StdioServerParameters(command=str(command[0]), args=command[1:], env=env, cwd=str(ROOT))
    async with stdio_client(spec) as (reader, writer), ClientSession(reader, writer) as client:
        async with asyncio.timeout(120):
            await client.initialize()
            tools = (await client.list_tools()).tools
        return {tool.name: tool.model_dump(exclude_none=True) for tool in tools}


async def compare(env):
    for name, args, alias in (
        ('magic-scraper-mcp', ['--compact'], 'mcp'),
        ('magic-scraper-mcp', ['--full'], 'mcp'),
        ('abom81-scraper', [], 'abom81-scraper'),
    ):
        print('Checking upstream', name, *args, flush=True)
        upstream = await schemas([sys.executable, '-B', '-c', ENTRY, name, *args], env)
        print('Checking Surface', alias, *args, flush=True)
        surface = await schemas([*NATIVE, alias, *args], env)
        if not upstream or upstream != surface:
            raise AssertionError(f'{name} {args} tool definitions differ')
        print(name, *args, len(upstream), 'tool definitions matched', flush=True)


def compare_cli(env):
    cli = parser()
    commands = next(a.choices for a in cli._actions if isinstance(a, argparse._SubParsersAction))
    # Surface adds one request-scoped flag. All upstream arguments must remain.
    commands['scrape'].add_argument('--allow-private', action='store_true',
                                    help='Allow private addresses for this authorized scrape only')
    for name, expected in [('', cli), *commands.items()]:
        args = [name] if name else []
        actual = subprocess.check_output([*NATIVE, *args, '--help'], text=True, cwd=ROOT, env=env, timeout=60)
        if actual != expected.format_help():
            raise AssertionError(f'{args} CLI help differs')
    print(len(commands), 'commands matched')


if __name__ == '__main__':
    check_launcher()
    with tempfile.TemporaryDirectory() as tmp:
        os.environ['COLUMNS'] = '80'
        environment = dict(PATH=os.environ['PATH'], HOME=tmp, SURFACE_OPTCHAT_DIR=tmp,
                           PYTHONDONTWRITEBYTECODE='1', COLUMNS='80')
        if os.getenv('SURFACE_BLOOD_BROWSER'):
            environment['SURFACE_BLOOD_BROWSER'] = os.environ['SURFACE_BLOOD_BROWSER']
        compare_cli(environment)
        asyncio.run(compare(environment))
