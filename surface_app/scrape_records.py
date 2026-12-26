"""Record selection for Surface's pinned Magic Scraper child process."""
import re

PUBLISHERS = {'publisher', 'organization', 'newsmediaorganization', 'newsorganization', 'website'}
LISTINGS = {'collectionpage', 'searchresultspage', 'itemlist'}


def types(item):
    raw = item.get('@type', [])
    return {value.rsplit('/', 1)[-1].casefold() for value in (raw if isinstance(raw, list) else [raw])
            if isinstance(value, str)}


def listing_records(page, rows):
    graph = [item for item in page.sections.get('json_ld', []) if isinstance(item, dict)]
    listing = any(types(item) & LISTINGS for item in graph) or re.search(
        r'\b(listings?|search results|jobs|vacancies|properties|products)\b', page.title, re.I)
    publishers = {item['publisher'].get('@id') for item in graph
                  if isinstance(item.get('publisher'), dict) and isinstance(item['publisher'].get('@id'), str)}
    for row in rows:
        kinds = types(row)
        identity = row.get('@id')
        reference = isinstance(identity, str) and (
            identity in publishers or identity.casefold().endswith('#publisher'))
        if reference or (listing and kinds and kinds <= PUBLISHERS):
            continue
        yield row


def item_records(rows):
    """Expand inline JSON-LD lists without duplicating named nodes in the graph."""
    identities = {row['@id'] for row in rows if isinstance(row.get('@id'), str)}
    for row in rows:
        members = row.get('itemListElement')
        if 'itemlist' not in types(row) or not isinstance(members, list):
            yield row
            continue
        for member in members:
            if isinstance(member, str) and member.strip():
                yield {'name': member}
            if not isinstance(member, dict) or not member:
                continue
            item = member.get('item') if 'listitem' in types(member) else None
            record = item if isinstance(item, dict) else member
            identity = record.get('@id')
            if isinstance(identity, str) and identity in identities:
                continue
            if record.keys() - {'@type', '@context', 'position'}:
                yield record


def install_record_rules():
    """Apply before selection, scoring and export. Keep explicit reads and strict checks."""
    from magic_scraper import page_export, page_extract
    from magic_scraper.pages.progress import PageRun

    records = page_extract.Page.records
    accept = PageRun.accept
    choose = page_export._choose_section

    def select(page, method, rows):
        if method == 'json_ld':
            selected = list(listing_records(page, rows))
            if len(selected) < len(rows):
                page.warnings.append('publisher_metadata_excluded')
            rows = list(item_records(selected))
            if not rows:
                return
        return records(page, method, rows)

    async def accept_page(run, page):
        text = page.sections.get('text', [])
        if (page.kind == 'html' and page.needs_browser and not page.method and len(text) == 1
                and re.fullmatch(r'loading(?:\.{1,3}|…)?', text[0], re.I)):
            if 'scripted_page_without_records' not in page.warnings:
                page.warnings.append('scripted_page_without_records')
        await accept(run, page)

    def export_section(index, section):
        selected = choose(index, section)
        if (not section and index.get('stop') in ('empty_page', 'results_unavailable')
                and selected not in ('records', 'embedded_records', 'network_records')):
            # The upstream writer already represents an empty selection as zero records.
            return ''
        return selected

    page_extract.Page.records = select
    PageRun.accept = accept_page
    page_export._choose_section = export_section
