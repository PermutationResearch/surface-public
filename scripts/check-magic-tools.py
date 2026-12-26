"""Exercise the pinned specialist MCP server against local fixtures and a public catalogue."""

import asyncio
import io
import json
import os
import tempfile
import threading
import zipfile
from contextlib import ExitStack, contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

import pyarrow as pa
import pymupdf
import spreadsheet_fixture
import test_captures
import test_file_batch
import test_hub
import test_related
import test_tableau
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
from pyarrow import parquet

from magic_test_support import ROOT, SURFACE, check_launcher

BINARY = str(SURFACE)

files = {
    "items.csv": b"id,name\n1,Ada\n2,Grace\n",
    "items.json": b'[{"id":1,"name":"Ada"},{"id":2,"name":"Grace"}]',
    "items.jsonl": b'{"id":1}\n{"id":2}\n',
    "items.xlsx": spreadsheet_fixture.package(2),
}
buf = io.BytesIO()
with zipfile.ZipFile(buf, "w") as z:
    z.writestr("items.csv", files["items.csv"])
files["items.zip"] = buf.getvalue()
buf = io.BytesIO()
parquet.write_table(pa.table({"id": [1, 2], "name": ["Ada", "Grace"]}), buf)
files["items.parquet"] = buf.getvalue()
with pymupdf.open() as doc:
    doc.new_page().insert_text((70, 90), "Blood Browser data extraction test. Ada and Grace. Two records.")
    files["items.pdf"] = doc.tobytes()
html = b"""<!doctype html><html><head><title>Fixture</title></head><body><h1 id="ready">Records</h1><table><tr><th>id</th><th>name</th></tr><tr><td>1</td><td>Ada</td></tr><tr><td>2</td><td>Grace</td></tr></table><a href="/items.csv">Download CSV</a><script>fetch('/items.json').then(r=>r.json()).then(rows=>{document.title=rows[0].name})</script></body></html>"""


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = urlsplit(self.path).path.strip("/")
        mime = "text/plain"
        if path == "robots.txt":
            body = b"User-agent: *\nAllow: /\n"
        elif path == "sitemap.xml":
            body = b'<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"></urlset>'
            mime = "application/xml"
        elif path == "openapi.json":
            body = b'{"openapi":"3.0.0","info":{"title":"Records","version":"1"},"paths":{}}'
            mime = "application/json"
        elif path == "status":
            body = json.dumps(
                {
                    "id": "1",
                    "status": "ready",
                    "files": [{"url": base + "/items.csv", "size": len(files["items.csv"])}],
                }
            ).encode()
            mime = "application/json"
        elif path in files:
            body = files[path]
            mime = {"csv": "text/csv", "json": "application/json"}.get(
                path.split(".")[-1], "application/octet-stream"
            )
        elif path == "ui":
            body = html.replace(b'<a href="/items.csv">Download CSV</a>', b"")
            mime = "text/html"
        elif path == "":
            body = html
            mime = "text/html"
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def put(name, obj):
    path = folder / name
    path.write_text(obj if isinstance(obj, str) else json.dumps(obj))
    return str(path)


async def run(client, stack):
    tools = {tool.name: tool for tool in (await client.list_tools()).tools}
    called = set()
    expected = {
        "resolve_resource": "recovered",
        "plan_file_downloads": "planned",
        "plan_tableau_collections": "planned",
        "audit_saved_records": "ok",
        "extract_saved_html": "ok",
        "prepare_access_profile": "prepared",
        "inspect_access_profile": "stored",
    }

    async def call(name, request=None, **kw):
        assert name not in called, name
        called.add(name)
        if request is not None:
            kw["request"] = request
        if "output_dir" in tools[name].inputSchema["properties"]:
            kw["output_dir"] = str(folder / name)
        result = await asyncio.wait_for(client.call_tool(name, kw), 80)
        if result.isError:
            raise AssertionError((name, result.content[0].text))
        out = result.structuredContent or json.loads(result.content[0].text)
        if name == "solve_captcha_tool":
            assert out["page_state"] == "accessible" and not out["captcha_found"] and not out["solve_note"], (
                out
            )
        elif name == "compile_captured_api":
            assert out["url"] == "https://capture.test/graphql", out
        elif name == "compile_api_recipe":
            assert out["url"] == base + "/items.json", out
        elif name == "read_public_catalog":
            assert out["pages"] == 1 and out["distinct_records"] > 0 and out["stop"] == "page_limit", out
        elif name == "explore_site":
            # The upstream exploration report always marks bounded runs partial.
            assert out["browser_engine"] == "blood" and out["coverage"]["ui_states"] > 0, out
            assert out["ui_frontier_status"] == "exhausted" and not out["ui_failed_branches"], out
            report = json.loads((folder / name / "ui-report.json").read_text())
            assert not report["deferred"], report["deferred"]
        else:
            assert out.get("status") == expected.get(name, "complete") and out.get("accepted", True), (
                name,
                out,
            )
        if name == "discover_access_paths":
            assert out["verified_paths"] and not out["deferred"], out
        if name == "prepare_access_profile":
            assert out["engine"] == "blood", out
        if name == "download_file_batch":
            assert out["files"] == len(files), out
        if name == "audit_saved_records":
            assert out["unique_rows"] == 2, out
        if name == "harvest_api":
            assert out["records"] == 2, out
        print(name, out.get("status", out.get("page_state", "compiled")), flush=True)

    shared = {"allow_private": True, "delay": 0}
    discovery = dict(url=base + "/", max_pages=8, **shared)
    await call("discover_site", discovery)
    await call("discover_apis", discovery)
    await call(
        "resolve_resource", dict(**discovery, title="Fixture", search=False, candidate_urls=[base + "/"])
    )
    await call(
        "download_resource", dict(url=base + "/items.csv", **shared), output_file=str(folder / "test.csv")
    )
    await call("compile_api_recipe", operation={"url": base + "/items.json", "id": "items"})
    await call("harvest_api", dict(recipe={"url": base + "/items.json"}, **shared))
    await call("extract_saved_html", html_file=put("saved.html", html.decode()), source_url=base + "/")
    await call(
        "reconcile_datasets",
        {
            "reference": {"path": put("left.jsonl", files["items.jsonl"].decode())},
            "candidate": {"path": put("right.jsonl", files["items.jsonl"].decode())},
            "require_complete_sources": False,
            "identity_paths": ["/id"],
        },
    )
    await call("harvest_export_job", dict(recipe={"url": base + "/status"}, poll_interval=0, **shared))
    await call("acquire_discovered_resources", {"discovery": discovery})
    await call("discover_resource_frontier", discovery)
    _, path, templates = await test_captures.capture_inputs(folder / "inputs")
    await call(
        "compile_captured_api",
        {"capture": json.loads(path.read_text().splitlines()[0]), "requests_dir": str(templates)},
    )
    nodes = [{"kind": "download", "url": base + "/" + name, "id": str(i)} for i, name in enumerate(files)]
    await call(
        "plan_file_downloads",
        discovery_report=put("report.json", {"graph": {"nodes": nodes}}),
        output_file=str(folder / "planned.jsonl"),
    )
    manifest = put(
        "batch.jsonl", "".join(json.dumps({"url": base + "/" + name, "name": name}) + "\n" for name in files)
    )
    await call("download_file_batch", manifest_file=manifest, options=shared)
    for name in [
        "extract_pdf_documents",
        "extract_json_files",
        "extract_jsonlines_files",
        "extract_archive_files",
        "extract_spreadsheet_files",
        "extract_delimited_files",
        "extract_parquet_files",
    ]:
        await call(name, {"source_dir": str(folder / "download_file_batch")})

    def site(fixture):
        return stack.enter_context(contextmanager(fixture.__wrapped__)())

    hub, state = site(test_hub.hub_site)
    await call("harvest_hub_repository", test_hub.request(hub, state).model_dump(mode="json"))
    arc, _ = site(test_file_batch.attachment_site)
    await test_file_batch.source(arc, folder / "arc")
    await call("harvest_arcgis_attachments", dict(source_dir=str(folder / "arc"), **shared))
    related = site(test_related.related_site)
    await test_related.seed(related, folder / "graph")
    await call("harvest_arcgis_relationships", dict(source_dir=str(folder / "graph"), **shared))
    ui = dict(discovery, url=base + "/ui", max_actions=4, follow_links=False)
    await call("discover_access_paths", ui)
    await call("solve_captcha_tool", discovery)
    await call("explore_site", dict(**ui, max_scroll_steps=0, static_discovery=False))
    await call("prepare_access_profile", dict(**discovery, access_profile="test", ready_selector="#ready"))
    await call("inspect_access_profile", profile="test")
    proc = await asyncio.create_subprocess_exec(
        BINARY,
        "scrape",
        base + "/",
        "--row",
        "table tr:has(td)",
        "--field",
        "name=td:last-child",
        cwd=ROOT,
        env=dict(env, SURFACE_SCRAPE_ALLOW_PRIVATE="1"),
        stdout=asyncio.subprocess.PIPE,
    )
    raw, _ = await proc.communicate()
    await call("audit_saved_records", run_ids=[json.loads(raw)["run_id"]], keys=["name"])
    tb, state = site(test_tableau.tableau_site)
    state["db"].execute("DELETE FROM data WHERE ordinal>=10")
    state["db"].commit()
    opts = dict(browser="auto", **shared)
    url = tb + "/views/Fixture/View"
    recipe = {"url": url, "tableau": {"sheet": "Dashboard", "worksheet": "Rows"}}
    axes = [{"kind": "filter", "name": "Category"}]
    await call("inspect_tableau_view", dict(url=url, **opts))
    await call(
        "plan_tableau_collections",
        {"recipe": recipe, "axes": axes, "inventory_file": str(folder / "inspect_tableau_view/report.json")},
        output_file=str(folder / "manifest.json"),
    )
    await call(
        "harvest_collection_batch", manifest_file=str(folder / "manifest.json"), options={"collection": opts}
    )
    await call("discover_tableau_paths", {"recipe": recipe, "axes": axes, "collection": opts})
    await call("harvest_tableau_adaptive", {"recipe": recipe, "collection": opts, "target_rows": 100})
    await call("read_public_catalog", {"catalog": "internet_archive", "subject": "Astronomy"})
    assert called == set(tools), set(tools) ^ called
    print(f"{len(called)} tools checked")


async def main():
    global base, env, folder
    with ExitStack() as stack:
        folder = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Handler))
        base = f"http://127.0.0.1:{server.server_port}"
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        env = {
            "PATH": os.environ["PATH"],
            "HOME": str(folder),
            "SURFACE_OPTCHAT_DIR": str(folder / "data"),
            "SURFACE_BLOOD_BROWSER": os.environ.get("SURFACE_BLOOD_BROWSER", ""),
            "PLAYWRIGHT_BROWSERS_PATH": str(folder / "no-chromium"),
            "ABOM81_CAPTCHA_HUMAN_SECONDS": "0",
            "PYTHONDONTWRITEBYTECODE": "1",
        }
        spec = StdioServerParameters(command=BINARY, cwd=str(ROOT), args=["scrape", "native", "mcp", "--full"], env=env)
        async with stdio_client(spec) as (r, w), ClientSession(r, w) as client:
            async with asyncio.timeout(120):
                await client.initialize()
            await run(client, stack)


if __name__ == "__main__":
    check_launcher()
    asyncio.run(main())
