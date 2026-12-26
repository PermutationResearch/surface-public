"""Exercise Surface's compact and legacy MCP servers on isolated fixtures."""
import asyncio
import csv
import json
import os
import tempfile
import threading
from contextlib import asynccontextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

from magic_test_support import ROOT, STARTUP_TIMEOUT, SURFACE, check_launcher

ROWS = [{'name': 'Ada'}, {'name': 'Grace'}]


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, data, mime='application/json'):
        body = data.encode() if isinstance(data, str) else json.dumps(data).encode()
        self.send_response(200)
        self.send_header('Content-Type', mime)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == '/robots.txt':
            self.reply('User-agent: *\nAllow: /\n', 'text/plain')
        elif self.path == '/library':
            articles = ''.join(f'<article><h2>Library {index}</h2></article>' for index in range(12))
            self.reply(f'<!doctype html><title>Local directory</title><main>{articles}</main>', 'text/html')
        elif self.path == '/view':
            self.reply("""<!doctype html><textarea id="tsConfigContainer"></textarea>
                <script>
                document.querySelector('textarea').value = JSON.stringify({
                    sessionid: 'fixture', vizql_root: '/vizql'
                });
                fetch('/bootstrapSession/fixture').then(r => r.text());
                </script>""", 'text/html')
        elif self.path == '/bootstrapSession/fixture':
            self.reply({'data': 'federated.local hyper.local'})
        elif self.path == '/rows.json':
            self.reply(ROWS)
        elif self.path in ('/one', '/two'):
            name = 'Ada' if self.path == '/one' else 'Grace'
            self.reply(f"""<!doctype html><div id="root"></div>
                <script>document.querySelector('div').innerHTML = '<article><b>{name}</b></article>';</script>""",
                       'text/html')
        else:
            self.send_error(404)

    def do_POST(self):
        if not self.path.startswith('/vizql/sessions/fixture/commands/tabdoc/'):
            self.send_error(404)
            return
        self.rfile.read(int(self.headers.get('Content-Length', '0')))
        if self.path.endswith('/launch-hybrid-view-data-dialog'):
            self.reply({'datasource': 'federated.local', 'connection': 'hyper.local'})
        elif self.path.endswith('/get-view-data-dialog-tab-pres-model'):
            # Tableau treats short responses as a provider miss.
            self.reply({'padding': ' ' * 3000, 'viewDataTablePagePresModel': {
                'pageInfo': {'uRowCount': 2},
                'dataSegments': {'1': {'dataColumns': [{'dataType': 'cstring', 'dataValues': ['Ada', 'Grace']}]}},
                'viewDataColumnValuesPresModels': [{'fieldCaption': 'name', 'formatValIdxs': [0, 1]}],
            }})
        else:
            self.send_error(404)


@asynccontextmanager
async def server(tmp, *args):
    env = dict(PATH=os.environ['PATH'], HOME=str(tmp), SURFACE_OPTCHAT_DIR=str(tmp / 'data'),
               SURFACE_LEGACY_DATA_DIR=str(tmp / 'legacy'),
               SURFACE_SCRAPE_ENGINE='blood', PLAYWRIGHT_BROWSERS_PATH=str(tmp / 'empty'),
               PYTHONDONTWRITEBYTECODE='1')
    if os.getenv('SURFACE_BLOOD_BROWSER'):
        env['SURFACE_BLOOD_BROWSER'] = os.environ['SURFACE_BLOOD_BROWSER']
    spec = StdioServerParameters(command=str(SURFACE), args=['scrape', 'native', *args],
                                 cwd=str(ROOT), env=env)
    print('Starting', *args, flush=True)
    async with stdio_client(spec) as (reader, writer), ClientSession(reader, writer) as client:
        async with asyncio.timeout(120):
            await client.initialize()
        yield client


async def call(client, tool, **kwargs):
    print(f"Calling {tool}", flush=True)
    # The first fetch and the capability probe load native HTTP and OCR libraries.
    timeout = STARTUP_TIMEOUT if tool in ('fetch', 'probe_capabilities') else 75
    async with asyncio.timeout(timeout):
        result = await client.call_tool(tool, kwargs)
    if result.isError:
        raise AssertionError(f'{tool} failed: {result.content[0].text[:300]}')
    return result.structuredContent or json.loads(result.content[0].text)


async def compact(client, base):
    tools = await call(client, 'find_tools')
    assert 'extract_saved_html' in tools['available']
    saved = await call(client, 'scrape', url=base + '/one', allow_private=True, render='always',
                       row='article', fields={'name': 'b'})
    assert saved['rendering']['engine'] == 'blood', saved
    read = await call(client, 'read_result', run_id=saved['run_id'], section='records')
    assert read['rows'] == ROWS[:1], read
    batch = await call(client, 'scrape_batch', urls=[base + '/one', base + '/two'],
                       allow_private=True, render='always', row='article', fields={'name': 'b'})
    read = await call(client, 'read_result', run_id=batch['run_id'], section='records')
    assert read['rows'] == ROWS, read
    audit = await call(client, 'run_tool', name='audit_saved_records',
                       arguments={'run_ids': [batch['run_id']], 'keys': ['name'], 'expected_total': 2})
    assert audit.get('status') == 'ok', audit
    job = await call(client, 'collect_site', url=base + '/rows.json', allow_private=True,
                     max_requests=12, files=False, max_seconds=30)
    async with asyncio.timeout(45):
        while True:
            report = await call(client, 'collection_job', run_id=job['run_id'])
            if report['status'] != 'running':
                break
            await asyncio.sleep(0.1)
    assert report['status'] in ('complete', 'partial'), report
    print('7 compact tools verified', flush=True)


def read_export(path):
    if path.suffix in ('.csv', '.tsv'):
        with path.open(encoding='utf-8-sig', newline='') as source:
            return list(csv.DictReader(source, delimiter=',' if path.suffix == '.csv' else '\t'))
    if path.suffix == '.json':
        return json.loads(path.read_text())
    if path.suffix == '.jsonl':
        return [json.loads(line) for line in path.read_text().splitlines()]
    if path.suffix == '.parquet':
        from pyarrow import parquet
        return parquet.read_table(path).to_pylist()
    from openpyxl import load_workbook
    book = load_workbook(path, read_only=True)
    try:
        rows = book.active.values
        fields = next(rows)
        return [dict(zip(fields, row)) for row in rows]
    finally:
        book.close()


async def legacy(client, base, tmp):
    guide = await call(client, 'guide')
    assert len(guide['supertools']) == 11, guide
    assert (await call(client, 'session', op='status'))['ok']
    assert (await call(client, 'build', op='bricks'))['bricks']
    assert (await call(client, 'prove', mode='history'))['ok']
    memory = await call(client, 'maintain', op='search', query='fixture.invalid')
    assert memory['results'] == [], memory
    url = base + '/library'
    args = dict(url=url, mode='incremental', name='library', key_field='name')
    first = await call(client, 'pull', records=ROWS[:1], **args)
    delta = await call(client, 'pull', records=ROWS, **args)
    assert first['first_run'] and delta['added'] == ROWS[1:], (first, delta)
    fetched = await call(client, 'fetch', url=url)
    assert fetched['ok'] and 'Library 11' in fetched['html'], fetched
    crawl = await call(client, 'crawl', start_url=url, max_pages=1, use_sitemap=False)
    assert crawl['pages_ok'] == 1, crawl
    html = '<script id="__NEXT_DATA__" type="application/json">' + json.dumps({'items': ROWS}) + '</script>'
    data = await call(client, 'extract', mode='embedded', html=html)
    assert data['total_records'] == 2, data
    for fmt in ('csv', 'tsv', 'json', 'jsonl', 'parquet', 'xlsx'):
        path = tmp / f'legacy.{fmt}'
        export = await call(client, 'extract', mode='export', records=ROWS, out=str(path))
        assert export['ok'], export
        assert read_export(path) == ROWS, fmt
    view = await call(client, 'extract', mode='tableau', source=base + '/view',
                      worksheet='People', dashboard='Demo')
    assert view['rows'] == ROWS, view
    print('Legacy embedded data, six export formats and Blood Tableau verified', flush=True)
    catalog = await call(client, 'research', mode='sources', target='public libraries',
                         sources=['socrata'], per_source=1)
    assert catalog['sources_ok'] == ['socrata'] and catalog['count'] == 1, catalog
    caps = await call(client, 'probe_capabilities')
    assert caps['columnar_io']['pyarrow'] and caps['browsers']['playwright'], caps
    print('11 legacy tools verified', flush=True)


async def main():
    with tempfile.TemporaryDirectory() as directory, ThreadingHTTPServer(('127.0.0.1', 0), Fixture) as http:
        tmp = Path(directory)
        threading.Thread(target=http.serve_forever, daemon=True).start()
        base = f'http://127.0.0.1:{http.server_port}'
        try:
            async with server(tmp, 'abom81-scraper') as client:
                await legacy(client, base, tmp)
            async with server(tmp, 'mcp', '--compact') as client:
                await compact(client, base)
        finally:
            http.shutdown()


if __name__ == '__main__':
    check_launcher()
    asyncio.run(main())
