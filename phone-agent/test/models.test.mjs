import { test } from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import { checkModel, makeModel, shrunk } from "../src/models.mjs";
import { PNG } from "./fake.mjs";

async function service(t, ...answers) {
  const got = [];
  const server = createServer(async (req, res) => {
    let raw = "";
    for await (const part of req) raw += part;
    got.push({ path: req.url, headers: req.headers, body: JSON.parse(raw) });
    const [status, body, headers = {}] = answers.length > 1 ? answers.shift() : answers[0];
    res.writeHead(status, headers);
    res.end(typeof body === "string" ? body : JSON.stringify(body));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  return { got, url: "http://127.0.0.1:" + server.address().port };
}
const image = { png: PNG(), width: 1080, height: 2400 };
const schema = { type: "object", properties: { ok: { type: "boolean" } }, required: ["ok"], additionalProperties: false };
const request = { system: "rules", prompt: "what now", image, schema };

test("Claude is asked in the form its newest models accept", async (t) => {
  const { got, url } = await service(t, [200, { stop_reason: "end_turn", content: [{ type: "thinking", thinking: "" }, { type: "text", text: '{"ok":true}' }], usage: { input_tokens: 7, output_tokens: 3 } }]);
  const model = makeModel({ kind: "anthropic", url }, { env: { ANTHROPIC_API_KEY: "k" } });
  assert.deepEqual(await model.ask(request), { value: { ok: true }, usage: { input: 7, output: 3 } });
  const [{ path, headers, body }] = got;
  assert.equal(path, "/v1/messages");
  assert.equal(headers["x-api-key"], "k");
  assert.equal(body.model, "claude-opus-5-5");
  assert.deepEqual(body.output_config, { effort: "medium", format: { type: "json_schema", schema } });
  assert.equal(body.fallbacks, "default");
  assert.deepEqual(body.messages[0].content.map((part) => part.type), ["image", "text"]);
  for (const gone of ["temperature", "thinking", "tool_choice"]) assert.equal(body[gone], undefined, gone);
});

test("a refusal is final, and a cut answer is not taken for a whole one", async (t) => {
  const { url } = await service(t, [200, { stop_reason: "refusal", content: [] }], [200, { stop_reason: "max_tokens", content: [{ type: "text", text: '{"ok":true}' }] }]);
  const model = makeModel({ kind: "anthropic", url }, { env: { ANTHROPIC_API_KEY: "k" } });
  await assert.rejects(model.ask(request), (error) => error.fatal === true && /declined/.test(error.shown));
  await assert.rejects(model.ask(request), (error) => error.fatal === false);
});

test("llama-server and hosted models get the picture and the schema", async (t) => {
  const { got, url } = await service(t, [200, { choices: [{ finish_reason: "stop", message: { content: '{"ok":false}' } }], usage: { prompt_tokens: 5, completion_tokens: 1 } }]);
  const model = makeModel({ kind: "openai", model: "some-vl", url: url + "/v1/", keyEnv: "THEIRS" }, { env: { THEIRS: "secret" } });
  assert.deepEqual((await model.ask(request)).value, { ok: false });
  assert.equal(got[0].path, "/v1/chat/completions");
  assert.equal(got[0].headers.authorization, "Bearer secret");
  assert.match(got[0].body.messages[1].content[0].image_url.url, /^data:image\/png;base64,iVBO/);
  assert.deepEqual(got[0].body.response_format.json_schema.schema, schema);
});

test("Ollama gets the picture and the schema", async (t) => {
  const { got, url } = await service(t, [200, { message: { content: '{"ok":true}' }, prompt_eval_count: 4, eval_count: 2 }]);
  const model = makeModel({ kind: "ollama", model: "qwen3-vl", url });
  assert.deepEqual(await model.ask(request), { value: { ok: true }, usage: { input: 4, output: 2 } });
  assert.equal(got[0].body.messages[1].images.length, 1);
  assert.deepEqual(got[0].body.format, schema);
});

test("a busy service is asked again, a wrong key is not", async (t) => {
  const fine = [200, { message: { content: '{"ok":true}' } }];
  const busy = await service(t, [429, "slow down", { "retry-after": "0.01" }], fine);
  await makeModel({ kind: "ollama", model: "m", url: busy.url }).ask(request);
  assert.equal(busy.got.length, 2);
  const shut = await service(t, [401, "bad key"]);
  await assert.rejects(makeModel({ kind: "ollama", model: "m", url: shut.url }).ask(request), (error) => error.fatal && !/bad key/.test(error.shown));
  assert.equal(shut.got.length, 1);
});

test("a place on the shrunk picture lands on the right place of the phone", () => {
  // The sizes the documentation gives for the smaller limits.
  assert.deepEqual(shrunk(1920, 1080, 1568, 1568), [1456, 819]);
  assert.deepEqual(shrunk(1075, 1520, 1568, 1568), [924, 1307]);
  const big = { width: 1440, height: 3120 };
  const claude = makeModel({ kind: "anthropic" }, { env: { ANTHROPIC_API_KEY: "k" } });
  const [w, h] = claude.points(big);
  assert.ok(w < 1440 && h < 3120);
  assert.deepEqual(claude.place(big, w, h), [1439, 3119]);
  assert.deepEqual(claude.points({ width: 1080, height: 2400 }), [1080, 2400]);
  const thousand = makeModel({ kind: "ollama", model: "m", points: 1000 });
  assert.deepEqual(thousand.place(big, 500, 5000), [720, 3119]);
});

test("a model's settings are checked before they are saved", () => {
  for (const bad of [{}, { kind: "other" }, { kind: "ollama" }, { kind: "openai", model: "m" }, { kind: "ollama", model: "m", url: "file:///etc" }, { kind: "ollama", model: "m", points: 5 }])
    assert.throws(() => checkModel(bad), Error, JSON.stringify(bad));
  assert.throws(() => makeModel({ kind: "anthropic", keyEnv: "NOT_SET" }, { env: { ANTHROPIC_API_KEY: "ours" } }), /NOT_SET/);
});

test("the deciding model gets no picture once another model is the eyes", () => {
  const settings = { kind: "ollama", model: "m" };
  assert.equal(makeModel(settings).vision, true);
  assert.equal(makeModel(settings, { eyes: true }).vision, false);
  assert.equal(makeModel({ ...settings, vision: true }, { eyes: true }).vision, true);
});

test("Claude Code answers from the owner's sign-in, with text only and no key", async (t) => {
  const { mkdtempSync, writeFileSync, readFileSync, chmodSync, rmSync } = await import("node:fs");
  const { join } = await import("node:path");
  const { tmpdir } = await import("node:os");
  const dir = mkdtempSync(join(tmpdir(), "claude-code-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const program = join(dir, "claude");
  writeFileSync(program, `#!/usr/bin/env node
let input = "";
process.stdin.on("data", (c) => (input += c)).on("end", () => {
  require("fs").writeFileSync(${JSON.stringify(join(dir, "seen.json"))}, JSON.stringify({ args: process.argv.slice(2), input, key: process.env.ANTHROPIC_API_KEY ?? null }));
  if (input.includes("fail")) return console.log(JSON.stringify({ type: "result", is_error: true, result: "Not logged in. Please run /login" }));
  // Streamed in pieces, as Claude Code does, with a key named like a field inside a string.
  for (const part of ['{"action":"ba', 'ck","text":"say \\\\"weighty\\\\": true",', '"weighty":fal', 'se,"memory":"m"}'])
    console.log(JSON.stringify({ type: "stream_event", event: { type: "content_block_delta", delta: { type: "input_json_delta", partial_json: part } } }));
  console.log(JSON.stringify({ type: "result", is_error: false, result: "", structured_output: { action: "back", text: 'say "weighty": true', weighty: false, memory: "m" }, usage: { input_tokens: 3, cache_read_input_tokens: 4, output_tokens: 5 } }));
});
`);
  chmodSync(program, 0o755);
  process.env.ANTHROPIC_API_KEY = "should-not-pass";
  t.after(() => delete process.env.ANTHROPIC_API_KEY);
  const model = makeModel({ kind: "claude-code", program }, { eyes: true });
  assert.equal(model.vision, false);
  const schema = { type: "object" };
  const firsts = [];
  const out = await model.ask({ system: "S", prompt: "the screen", schema, signal: new AbortController().signal, early: (value) => firsts.push(value), upTo: "weighty" });
  assert.deepEqual(out, { value: { action: "back", text: 'say "weighty": true', weighty: false, memory: "m" }, usage: { input: 7, output: 5 } });
  assert.deepEqual(firsts, [{ action: "back", text: 'say "weighty": true', weighty: false }], "the first fields came once, before the rest");
  const seen = JSON.parse(readFileSync(join(dir, "seen.json"), "utf8"));
  assert.equal(seen.input, "the screen");
  assert.equal(seen.key, null);
  assert.deepEqual(seen.args.slice(0, 4), ["-p", "--model", "claude-opus-5-5", "--effort"]);
  assert.equal(seen.args[seen.args.indexOf("--tools") + 1], "");
  await assert.rejects(model.ask({ system: "S", prompt: "fail", schema }), (e) => e.fatal && /logged in/.test(e.message));
  await assert.rejects(model.ask({ system: "S", prompt: "x", image: { png: Buffer.from("") }, schema }), /text only/);
  assert.throws(() => makeModel({ kind: "claude-code", vision: true }), /text only/);
});

test("Claude Code that ends badly fails the question, not the service", async (t) => {
  const { mkdtempSync, writeFileSync, rmSync } = await import("node:fs");
  const { join } = await import("node:path");
  const { tmpdir } = await import("node:os");
  const dir = mkdtempSync(join(tmpdir(), "claude-code-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const endings = {
    "leaves before it has read the question": ["echo 'not signed in' >&2; exit 1", /stopped \(1\): not signed in/],
    "answers in words": [`cat > /dev/null; echo '{"type":"result","result":"Sorry"}'`, /no usable answer/],
    "writes a line that is no event": ["cat > /dev/null; echo null; exit 3", /stopped \(3\)/],
  };
  for (const [what, [script, reason]] of Object.entries(endings))
    await t.test(what, async () => {
      const program = join(dir, what.replaceAll(" ", "-"));
      writeFileSync(program, `#!/bin/sh\n${script}\n`, { mode: 0o755 });
      const model = makeModel({ kind: "claude-code", program }, { eyes: true });
      // More than a pipe holds, so that some of it is still to be written.
      const asked = model.ask({ system: "S", prompt: "x".repeat(300_000), schema: {}, signal: AbortSignal.timeout(5000) });
      await assert.rejects(asked, (error) => error.fatal === false && reason.test(error.message));
    });
});
