# Magic Scraper

Surface can extract JSON and CSV records from websites through [Magic Scraper](https://github.com/Abomination81/magic-scraper), an MIT-licensed local scraper. Surface does not vendor that repository. `python3 scripts/install-magic-scraper.py` clones the pinned commit in `magic-scraper.json` into `var/magic-scraper` and installs its core package in a private virtual environment.

Copyright (c) 2026 Magic Scraper contributors. The MIT license text is in the Magic Scraper repository `LICENSE` file.

Surface exposes only page scrape and saved-run read. It does not enable Magic Scraper's CAPTCHA, stealth-browser, or credential extras. Use sources you have permission to read.
