# Magic Scraper

Surface can extract JSON and CSV records from websites through [Magic Scraper](https://github.com/Abomination81/magic-scraper), an MIT-licensed local scraper. Surface does not vendor that repository. `python3 scripts/install-magic-scraper.py` clones the pinned commit in `magic-scraper.json` into `var/magic-scraper` and installs the browser-capture, browsers and captcha extras in a private virtual environment.

Copyright (c) 2026 Magic Scraper contributors. The MIT license text is in the Magic Scraper repository `LICENSE` file.

Surface exposes page scrape, saved-run read, and named login profiles. CAPTCHA handling uses Magic Scraper's own path: 2Captcha when `ABOM81_2CAPTCHA_KEY` is set, otherwise a visible browser for the operator. Sign in yourself in that window; Surface does not take a password in the scrape request. Use sources you have permission to read.
