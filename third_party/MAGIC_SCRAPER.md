# Magic Scraper

Surface can extract JSON and CSV records from websites through [Magic Scraper](https://github.com/Abomination81/magic-scraper), an MIT-licensed local scraper. Surface does not vendor that repository. `python3 scripts/install-magic-scraper.py` clones the pinned commit in `magic-scraper.json` into `var/magic-scraper` and installs the original browser-capture, browsers and captcha extras plus parquet and pdf-extraction in a private virtual environment.

Copyright (c) 2026 Magic Scraper contributors. The MIT license text is in the Magic Scraper repository `LICENSE` file.

Surface exposes page scrape, saved-run read, and named login profiles. Use sources you have permission to read. Blood runs headless. Use the explicit `--headed` option when an operator needs to sign in. Magic Scraper retains its own challenge handling. The Blood adapter leaves the package’s provider settings untouched.

## Use Blood Browser

Install [Blood Browser 0.1.1](https://github.com/context-dot-dev/blood-browser/releases/tag/v0.1.1) separately. Surface's scraper checks `SURFACE_BLOOD_BROWSER`, then `var/bin/blood-browser`, then `blood-browser` on PATH. An explicit path takes precedence. Both Surface launchers use the same helper.

```sh
./surface scrape status
./surface scrape https://example.com --render always --field title=h1
./surface scrape native --help
./surface scrape native read RUN_ID --section records
```

Check `extras.blood_browser` for the executable and `extras.playwright` for the driver. A rendered HTML result reports `engine: "blood"`. The default `--render off` uses HTTP alone. Use `auto` to render when needed and `always` to require rendering on HTML pages. Magic Scraper fetches the original document under its HTTP policy and routes the approved HTML to Blood over a private DevTools pipe. Playwright supplies the CDP client and Node runtime. The installer also provisions the original browsers. Headless rendering on Blood does not launch Chromium or silently fall back to it. No browser port is opened.

The pipe adapter routes the browser's Fetch policy to each page and tracks redirects, popup readiness and native downloads. Stream capture uses Blood's page and iframe targets to observe the original fetch and XHR responses. Cross-site frames have distinct DevTools IDs but share an OS process with the page. The adapter uses the initiating window's navigation event to associate popup downloads with the matching destination. When multiple windows claim the same download it retains Blood's reported frame.

## Sandbox addresses and empty results

Use `./surface scrape URL --allow-private` or `./surface scrape native scrape URL --allow-private` for an authorized sandbox whose DNS resolves into a private range such as `198.18.0.0/15`. Surface MCP, the compact Magic Scraper MCP server and authenticated `POST /v1/scrape` accept `"allow_private": true` on one scrape. Leave it off for ordinary public pages. The flag permits private addresses for the whole request. It does not relax the HTTP/HTTPS scheme or URL credential checks.

Surface keeps publisher metadata in the saved JSON-LD section and excludes it from automatic listing records. An empty page or unavailable results with no record section produce a header-only CSV and an empty JSON records array. The original page metadata and text remain available through explicit section reads.

## Original runtime

Set `SURFACE_SCRAPE_ENGINE=upstream` to use the pinned package without the Blood adapter. This applies to both Surface launchers and their scraper servers. The default is `blood`. Explicit `--browser` selections on the native CLI use the original package so it can honor the requested engine. The upstream runtime may require its own browser binaries. An explicit `PLAYWRIGHT_BROWSERS_PATH` takes priority. The installer and launcher also recognize an existing `var/magic-scraper/ms-playwright` cache, including one linked to a separate disk.

## Interactive sign-in

```sh
./surface scrape prepare shop https://example.com/login --ready-selector '#account' --headed
./surface scrape https://example.com/orders --profile shop --render always
```

The first command opens a fresh visible browser. Sign in there. Set `SURFACE_CHROME` to the absolute path of a Chrome or Chromium executable, or use an installed Playwright Chromium or Google Chrome. The scraper stores the profile locally when the selector appears. Keep the profile directory private. The second command runs on Blood. Omit `--headed` for profiles that can be prepared entirely in Blood.

## Use the upstream commands and tools

`./surface scrape native COMMAND [OPTIONS]` runs the installed Magic Scraper CLI locally with its own flags and permissions. Run `./surface scrape native COMMAND --help` for command-specific options. Some document and OCR commands need additional Python packages. The working directory for exports stays unchanged. Native and standard commands share the launcher's saved data. Set the same absolute `SURFACE_OPTCHAT_DIR` for both launchers to share runs and profiles between them.

For a local MCP client, use `./surface scrape native mcp` for the compact server or `./surface scrape native mcp --full` for the specialist server. The package’s third entry point, `./surface scrape native abom81-scraper`, runs its original compatibility server unchanged. These are separate stdio processes. The Surface HTTP routes and built-in MCP server retain their existing limited operations.

## Verification

Run `python3 scripts/test-blood-scrape.py -v` with the local install. Set `SURFACE_TEST_BIN=target/debug/surface` for the Rust launcher. Set `SURFACE_TEST_HEADED=1` to test a visible session and reuse on Blood. The scripted probes check routing, popup handling, downloads and denial, rendering, stored records and profiles.

For the full MCP smoke test, use the pinned checkout's test fixtures with pytest and pytest-asyncio installed in the same environment. This test creates a temporary home, points Playwright at an empty browser directory and checks each advertised tool. It uses loopback fixtures except for a one-page Internet Archive catalogue query. The CAPTCHA check uses a normal page with no challenge. A bounded UI report is expected to be partial even when the tested frontier is exhausted.

```sh
var/magic-scraper/venv/bin/python scripts/check-magic-parity.py
var/magic-scraper/venv/bin/python scripts/check-blood-devtools.py
PYTHONPATH=var/magic-scraper/src/tests var/magic-scraper/venv/bin/python scripts/check-magic-tools.py
```

Rerun these checks when updating Magic Scraper. The adapter uses the pinned package's browser runtime, page reader, and stream transport.
