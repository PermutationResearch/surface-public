# Magic Scraper

Surface can extract JSON and CSV records from websites through [Magic Scraper](https://github.com/Abomination81/magic-scraper), an MIT-licensed local scraper. Surface does not vendor that repository. `python3 scripts/install-magic-scraper.py` clones the pinned commit in `magic-scraper.json` into `var/magic-scraper` and installs the original browser-capture, browsers and captcha extras plus parquet, pdf-extraction and openpyxl for XLSX export in a private virtual environment.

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

## Offline Blood self-check

Run `./surface scrape native blood-check --engine-info` for the Blood and Magic Scraper versions. Run `./surface scrape native blood-check` to open temporary test pages, click a button, wait for a DOM change, read the text snapshot, list and close tabs, and test popup, download and network policy support. The command prints JSON and exits with a nonzero code on failure. It does not load a saved profile or require a remote debugging port.

These checks implement local engine reporting and verification inspired by [Moltskin Browser](https://github.com/yushui2022/Moltskin-Browser) through Surface’s own Blood adapter. They use no Moltskin binary or Chromium patches.

## Sandbox addresses and empty results

Use `./surface scrape URL --allow-private` or `./surface scrape native scrape URL --allow-private` for an authorized sandbox whose DNS resolves into a private range such as `198.18.0.0/15`. Surface MCP, the compact Magic Scraper MCP server and authenticated `POST /v1/scrape` accept `"allow_private": true` on one scrape. Leave it off for ordinary public pages. The flag permits private addresses for the whole request. It does not relax the HTTP/HTTPS scheme or URL credential checks.

Surface keeps publisher metadata in the saved JSON-LD section and excludes it from automatic listing records. For JSON-LD `ItemList` results, automatic extraction counts individual entries, including nested `ListItem.item` objects. Named entries already present in the graph are counted once. The original containers remain in the `json_ld` section. An empty page or unavailable results with no record section produce a header-only CSV and an empty JSON records array. The original page metadata and text remain available through explicit section reads.

## Original runtime

Set `SURFACE_SCRAPE_ENGINE=upstream` to use the pinned package without the Blood adapter. This applies to both Surface launchers and their scraper servers. The default is `blood`. Explicit `--browser` selections on the native CLI use the original package so it can honor the requested engine. The upstream runtime may require its own browser binaries. An explicit `PLAYWRIGHT_BROWSERS_PATH` takes priority. The installer and launcher also recognize an existing `var/magic-scraper/ms-playwright` cache, including one linked to a separate disk.

## Interactive sign-in

```sh
./surface scrape prepare shop https://example.com/login --ready-selector '#account' --headed
./surface scrape https://example.com/orders --profile shop --render always
```

The first command opens a fresh visible browser. Sign in there. Set `SURFACE_CHROME` to the absolute path of a Chrome or Chromium executable, or use an installed Playwright Chromium or Google Chrome. The scraper stores the profile locally when the selector appears. Keep the profile directory private. The second command runs on Blood. Omit `--headed` for profiles that can be prepared entirely in Blood.

## Use the upstream commands and tools

`./surface scrape native COMMAND [OPTIONS]` runs the installed Magic Scraper CLI locally with its own flags and permissions. Run `./surface scrape native COMMAND --help` for command-specific options. For optional features, repeat the installer’s `--extra` flag, for example `python3 scripts/install-magic-scraper.py --extra tableau --extra data --extra documents`. See `--help` for the pinned groups. Some OCR and document modes also need external models. The working directory for exports stays unchanged. Native and standard commands share the launcher's saved data. Set the same absolute `SURFACE_OPTCHAT_DIR` for both launchers to share runs and profiles between them.

For a local MCP client, use `./surface scrape native mcp` for the compact server or `./surface scrape native mcp --full` for the specialist server. The package’s third entry point, `./surface scrape native abom81-scraper`, runs the 11-tool compatibility server. Its Tableau guest session uses Blood by default, then passes the session to the original Tableau data reader. Provider-specific engines retain their own dependencies. Set `SURFACE_LEGACY_DATA_DIR` to isolate the legacy knowledge, session and generated scraper directories. Leaving it unset preserves existing paths. These are separate stdio processes. The Surface HTTP routes and built-in MCP server retain their existing limited operations.

## Collecting more records

Start with `--render auto` on mixed static and JavaScript listings. For a paginated list with known selectors, use `./surface scrape URL --render auto --row article --field title=h2 --max-pages 5 --next-selector 'a[rel="next"]'`. Read the saved records with `./surface scrape read RUN_ID`. Use `audit_saved_records` on the specialist MCP server to compare runs by a stable key.

For `read_public_catalog`, set the request’s `max_pages` from 1 to 10. If a page-limited result supplies `next_request`, pass that object as the next request to continue. A bounded `explore_site` report can stay partial even with no outstanding work. Inspect `ui_frontier_status`, failed branches and deferred actions before repeating a run.

## Verification

Run `python3 scripts/test-blood-scrape.py -v` with the local install. Export `SURFACE_TEST_BIN=target/debug/surface` to run the launcher tests, CLI comparison and both MCP checks against Rust. The DevTools suite imports the adapter directly. Startup is checked separately from request timeouts. Set `SURFACE_TEST_STARTUP_TIMEOUT` in seconds for a cold launcher or a first-time import of native libraries (default 600). Set `SURFACE_TEST_HEADED=1` to test a visible session and reuse on Blood. The scripted probes check routing, popup handling, downloads and denial, rendering, stored records and profiles.

The parity script compares native command help and all three MCP tool definitions against the original package. The server checks exercise seven compact tools and one or more modes of each of the 11 legacy tools, including six export formats and a Tableau fixture. Legacy research queries one public Socrata catalogue entry. The other inputs are local. The DevTools suite runs the four upstream stream, download and generated file modules.

For the full MCP smoke test, use the pinned checkout's test fixtures with pytest and pytest-asyncio installed in the same environment. This test creates a temporary home, points Playwright at an empty browser directory and checks each advertised tool. It uses loopback fixtures except for a one-page Internet Archive catalogue query. The CAPTCHA check uses a normal page with no challenge. A bounded UI report is expected to be partial even when the tested frontier is exhausted.

```sh
var/magic-scraper/venv/bin/python scripts/check-magic-parity.py
var/magic-scraper/venv/bin/python scripts/check-magic-servers.py
var/magic-scraper/venv/bin/python scripts/check-blood-devtools.py
PYTHONPATH=var/magic-scraper/src/tests var/magic-scraper/venv/bin/python scripts/check-magic-tools.py
```

Rerun these checks when updating Magic Scraper. The adapter uses the pinned package's browser runtime, page reader, and stream transport.
