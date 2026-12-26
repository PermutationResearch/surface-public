"""Use Blood for the legacy Tableau guest page. Upstream handles the data requests."""
import asyncio
import json
from urllib.parse import urlsplit


async def establish(url, wait_ms=4000, set_state='', render_wait_s=90):
    from abom81 import tableau
    from magic_scraper.browser_runtime import BrowserRuntime

    target = urlsplit(url)
    if target.scheme not in ('http', 'https') or not target.hostname or target.username is not None:
        raise ValueError('Expected an HTTP or HTTPS Tableau page without credentials')
    host = f'{target.scheme}://{target.netloc}'
    async with BrowserRuntime() as runtime:
        page = await runtime.browser.new_page(viewport={'width': 1600, 'height': 1000})
        responses = []

        def observe(response):
            if '/bootstrapSession/' in response.url and response.ok:
                responses.append(response)

        page.on('response', observe)
        await page.goto(url, wait_until='networkidle', timeout=45000)
        await asyncio.sleep(wait_ms / 1000)
        state = await tableau._browser_set_state(page, set_state, render_wait_s) if set_state else ''
        config = await page.evaluate("""() => {
            const node = document.querySelector('#tsConfigContainer');
            return node && (node.value || node.textContent);
        }""")
        if not responses or not config:
            raise ValueError('Tableau page did not provide a bootstrap response and session configuration')
        # Scope session data to the origin that will receive the subsequent requests.
        cookies = await page.context.cookies([url])
        return dict(host=host, state_set=state, config=json.loads(config),
                    bootstrap=await responses[0].text(),
                    cookies={item['name']: item['value'] for item in cookies})
