"""Offline diagnostics for Surface's Blood adapter. Only synthetic pages are opened."""
import argparse
import asyncio
import json
import shutil
import subprocess


def engine_info(executable):
    from magic_scraper import __version__

    path = shutil.which(executable)
    if not path:
        raise FileNotFoundError('Install blood-browser in var/bin or set SURFACE_BLOOD_BROWSER')
    version = subprocess.run([path, '--version'], capture_output=True, text=True,
                             check=True, timeout=15).stdout.strip()
    if not version.startswith('blood-browser '):
        raise ValueError('The configured executable did not identify itself as blood-browser')
    return {'engine': 'blood', 'version': version, 'magic_scraper': __version__}


async def run_self_test(report):
    from magic_scraper.browser_runtime import BrowserRuntime

    checks = report['checks'] = {}
    async with BrowserRuntime(popups=True, downloads=True) as runtime:
        checks['selected_blood'] = runtime.selected == 'blood'
        for note in runtime.notes:
            checks.update(note.get('capabilities', {}))
        context = await runtime.browser.new_context()
        try:
            page = await context.new_page()
            page.set_default_timeout(5000)
            await page.set_content("""<title>Surface</title><main><h1>Ready</h1>
                <button onclick="document.querySelector('h1').textContent='Done'">Run</button>
                </main>""")
            await page.locator('button').click()
            await page.locator('h1').filter(has_text='Done').wait_for()
            checks['page_interaction'] = await page.title() == 'Surface'
            report['snapshot'] = await page.locator('main').inner_text()
            tab = await context.new_page()
            checks['list_pages'] = set(context.pages) == {page, tab}
            await tab.close()
            checks['close_page'] = context.pages == [page]
        finally:
            await context.close()


def main(args, executable, use_blood):
    parser = argparse.ArgumentParser(prog='surface scrape native blood-check', description=__doc__)
    parser.add_argument('--engine-info', action='store_true', help='Report versions without opening a page')
    options = parser.parse_args(args)
    report = {'ok': False}
    try:
        report.update(engine_info(executable))
        if not options.engine_info:
            use_blood(executable)
            asyncio.run(asyncio.wait_for(run_self_test(report), timeout=45))
        report['ok'] = options.engine_info or all(report['checks'].values())
    except Exception as error:
        report['error'] = f'{type(error).__name__}: {error}'.splitlines()[0]
    print(json.dumps(report, indent=2))
    return 0 if report['ok'] else 1
