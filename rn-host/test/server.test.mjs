import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { request } from "node:http";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import { setTimeout as sleep } from "node:timers/promises";
import { createRnServer } from "../src/server.mjs";

// fetch() (undici) forbids overriding the Host header, so a foreign-Host
// probe has to go through node:http, which sends it verbatim.
const rawStatus = (port, host) =>
  new Promise((resolve, reject) => {
    const req = request(
      { host: "127.0.0.1", port, method: "POST", path: "/sessions", headers: { Host: host, "Content-Type": "application/json" } },
      (res) => {
        res.resume();
        resolve(res.statusCode);
      },
    );
    req.on("error", reject);
    req.end("{}");
  });

const root = fileURLToPath(new URL("..", import.meta.url));
const headingOf = (f) => f.spec.screens.home.body.children[0].text;

test("an agent can mount a live screen and drive it over HTTP", async (t) => {
  process.env.SURFACE_RN_ROOT = root;
  const server = createRnServer();
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const base = "http://127.0.0.1:" + server.address().port;
  const host = "127.0.0.1:" + server.address().port;
  t.after(() => server.close());

  const post = (path, body) =>
    fetch(base + path, {
      method: "POST",
      headers: { Host: host, "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });

  const created = await post("/sessions", { path: "examples/Tickets.jsx" }).then((r) => r.json());
  assert.ok(created.id, "a session id is returned");
  assert.equal(headingOf(created), "Tickets (3)");
  const button = created.interactive.find((e) => e.label === "New request");
  assert.ok(button, "the button is listed");

  const pressed = await post(`/sessions/${created.id}/press`, { target: "New request" }).then((r) => r.json());
  assert.equal(headingOf(pressed), "Tickets (4)", "pressing re-ran onPress and the state advanced");

  const fetched = await fetch(`${base}/sessions/${created.id}`, { headers: { Host: host } }).then((r) => r.json());
  assert.equal(headingOf(fetched), "Tickets (4)", "the session kept its state");

  // Path traversal outside the root is refused.
  const escape = await post("/sessions", { path: "../../../etc/hosts" });
  assert.equal(escape.status, 403);

  // A foreign Host header is refused (DNS-rebinding guard).
  assert.equal(await rawStatus(server.address().port, "evil.example"), 403);

  const gone = await fetch(`${base}/sessions/${created.id}`, { method: "DELETE", headers: { Host: host } });
  assert.equal(gone.status, 200);
  assert.equal((await fetch(`${base}/sessions/${created.id}`, { headers: { Host: host } })).status, 404);
});

test("a web page of another site cannot open a screen", async (t) => {
  process.env.SURFACE_RN_ROOT = root;
  const server = createRnServer();
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  t.after(() => server.close());
  const { port } = server.address();
  const status = (headers, body = '{"path":"examples/Tickets.jsx"}') =>
    new Promise((resolve, reject) => {
      const req = request({ host: "127.0.0.1", port, method: "POST", path: "/sessions", headers }, (res) => {
        res.resume();
        resolve(res.statusCode);
      });
      req.on("error", reject);
      req.end(body);
    });
  const json = { "Content-Type": "application/json; charset=utf-8" };
  assert.equal(await status(json), 200);
  assert.equal(await status({ ...json, Origin: "http://localhost:8787" }), 200);
  // A page can send this one without asking the server first.
  assert.equal(await status({ "Content-Type": "text/plain;x=application/json" }), 415);
  for (const Origin of ["https://evil.example", "http://localhost.evil.example", "null"]) assert.equal(await status({ ...json, Origin }), 403, Origin);
  assert.equal(await status({ ...json, "Sec-Fetch-Site": "cross-site" }), 403);
  const long = JSON.stringify({ path: "examples/Tickets.jsx", more: "x".repeat(200_000) });
  assert.notEqual(await status({ ...json, "Transfer-Encoding": "chunked" }, long), 200, "a long body without a length");
});

async function freePort() {
  const probe = createServer().listen(0, "127.0.0.1");
  await once(probe, "listening");
  const { port } = probe.address();
  probe.close();
  await once(probe, "close");
  return port;
}

const startHost = (port) =>
  spawn(process.execPath, ["src/server.mjs"], {
    cwd: root,
    env: { ...process.env, SURFACE_RN_PORT: String(port), SURFACE_RN_ROOT: root },
    stdio: ["ignore", "pipe", "ignore"],
  });

test("a bug in one screen leaves the host and the other sessions running", async (t) => {
  const port = await freePort();
  const host = startHost(port);
  t.after(() => host.kill());
  await once(host.stdout, "data"); // the ready line

  const base = `http://127.0.0.1:${port}/sessions`;
  const post = (path, body) =>
    fetch(base + path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    }).then((r) => r.json());

  const other = await post("", { path: "examples/Tickets.jsx" });
  const failing = await post("", { path: "test/fixtures/Failing.jsx" });
  assert.deepEqual(failing.errors, []);
  for (const target of ["Await", "Timer", "Promise"]) {
    await post(`/${failing.id}/press`, { target });
    await sleep(50);
  }
  assert.equal(host.exitCode, null, "the host is still running");
  const after = await fetch(`${base}/${failing.id}`).then((r) => r.json());
  assert.deepEqual(after.errors, ["network down"], "the caller can see what its press failed with");
  const pressed = await post(`/${other.id}/press`, { target: "New request" });
  assert.equal(headingOf(pressed), "Tickets (4)", "the other session kept its state");
});

test("a host that cannot use its port exits with an error", async (t) => {
  const taken = createServer().listen(0, "127.0.0.1");
  await once(taken, "listening");
  t.after(() => taken.close());
  const [code] = await once(startHost(taken.address().port), "exit");
  assert.notEqual(code, 0);
});

test("deleting a session over HTTP unmounts its screen", async (t) => {
  process.env.SURFACE_RN_ROOT = root;
  const server = createRnServer();
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  t.after(() => server.close());
  const base = "http://127.0.0.1:" + server.address().port + "/sessions";

  const created = await fetch(base, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path: "test/fixtures/Effects.jsx" }),
  }).then((r) => r.json());
  assert.equal(headingOf(created), "loaded");
  assert.equal(globalThis.effectsMounted, true);
  assert.equal((await fetch(`${base}/${created.id}`, { method: "DELETE" })).status, 200);
  assert.equal(globalThis.effectsMounted, false);
});
