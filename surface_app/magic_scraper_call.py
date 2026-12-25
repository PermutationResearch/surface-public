"""Call the installed Magic Scraper package with Surface's address policy."""
import asyncio
import json
import os
import sys


def main():
    args = sys.argv[1:]
    if args[:1] == ['--version']:
        from magic_scraper import __version__
        print(__version__)
        return 0
    allow_private = os.getenv('SURFACE_SCRAPE_ALLOW_PRIVATE') == '1'
    if args[:1] == ['scrape']:
        from magic_scraper.keychain import scrape
        parsed = parse_scrape(args[1:])
        result = asyncio.run(scrape(allow_private=allow_private, **parsed))
        print(json.dumps(result, indent=2, allow_nan=False))
        return 0 if result.get('status') == 'ok' else 2
    if args[:1] == ['read']:
        from magic_scraper.keychain import read_result
        parsed = parse_read(args[1:])
        result = asyncio.run(read_result(**parsed))
        print(json.dumps(result, indent=2, allow_nan=False))
        return 2 if result.get('status') == 'unknown_section' else 0
    print('unknown command', file=sys.stderr)
    return 3


def parse_scrape(args):
    if not args:
        raise SystemExit('Give an http or https URL')
    out = {'url': args[0], 'fields': {}, 'required_fields': []}
    rest = args[1:]
    while rest:
        flag = rest.pop(0)
        if flag == '--render':
            out['render'] = rest.pop(0)
        elif flag == '--max-pages':
            out['max_pages'] = int(rest.pop(0))
        elif flag == '--row':
            out['row'] = rest.pop(0)
        elif flag == '--next-selector':
            out['next_selector'] = rest.pop(0)
        elif flag == '--required':
            out['required_fields'].append(rest.pop(0))
        elif flag == '--field':
            name, _, css = rest.pop(0).partition('=')
            out['fields'][name] = css
        else:
            raise SystemExit('Unknown scrape option')
    if not out['fields']:
        out['fields'] = None
    if not out['required_fields']:
        out['required_fields'] = None
    return out


def parse_read(args):
    out = {'run_id': args[0], 'section': 'records', 'limit': 25, 'offset': 0}
    rest = args[1:]
    while rest:
        flag = rest.pop(0)
        if flag == '--section':
            out['section'] = rest.pop(0)
        elif flag == '--limit':
            out['limit'] = int(rest.pop(0))
        elif flag == '--offset':
            out['offset'] = int(rest.pop(0))
        else:
            raise SystemExit('Unknown scrape option')
    return out


if __name__ == '__main__':
    try:
        raise SystemExit(main())
    except SystemExit:
        raise
    except Exception as error:
        print(str(error), file=sys.stderr)
        raise SystemExit(3)
