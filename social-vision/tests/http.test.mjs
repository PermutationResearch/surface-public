import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
const port = 18794;
const base = "http://127.0.0.1:" + port;
let server;
before(async () => {
  server = spawn(process.execPath, [fileURLToPath(new URL("../server.mjs", import.meta.url))], {
    // No phone of this computer is asked for anything.
    env: { ...process.env, SOCIAL_VISION_PORT: String(port), SOCIAL_VISION_ADB: fileURLToPath(new URL("fake-adb.mjs", import.meta.url)) },
    stdio: ["ignore", "pipe", "inherit"],
  });
  await new Promise((ready, fail) => {
    server.stdout.once("data", ready);
    server.once("exit", () => fail(Error("server exited before it was ready")));
  });
});
after(() => server.kill());
const headers = {
  "Sec-Fetch-Site": "cross-site",
  "Sec-Fetch-Mode": "navigate",
};
test("a link from another origin can open the standalone landing page", async () => {
  const result = await fetch(base + "/", { headers });
  assert.equal(result.status, 200);
  assert.match(await result.text(), /Vision agents/);
});
test("another origin cannot submit media or read local service status", async () => {
  const post = await fetch(base + "/analyze", {
    method: "POST",
    headers: {
      ...headers,
      Origin: "https://example.invalid",
      "Content-Type": "application/json",
    },
    body: "{}",
  });
  assert.equal(post.status, 403);
  assert.equal((await fetch(base + "/status", { headers })).status, 403);
});
test("the phone wall loads, and another origin can neither list nor drive phones", async () => {
  assert.match(await (await fetch(base + "/phones")).text(), /Phones/);
  const list = await (await fetch(base + "/phones/list")).json();
  assert.equal(typeof list.adb, "boolean");
  assert.ok(Array.isArray(list.phones));
  assert.equal((await fetch(base + "/phones/list", { headers })).status, 403);
  const tap = await fetch(base + "/phones/any/act", {
    method: "POST",
    headers: { ...headers, Origin: "https://example.invalid", "Content-Type": "application/json" },
    body: '{"type":"key","key":"home"}',
  });
  assert.equal(tap.status, 403);
});
