import { test } from "node:test";
import assert from "node:assert/strict";
import { step } from "../src/loop.mjs";
import { plan, pretendPhones } from "./fake.mjs";

// A model whose answers stream: `decide` and `check` get the request and can
// call its `early` before they return.
async function setUp(t, { decide, check }) {
  const phones = await pretendPhones();
  t.after(() => phones.close());
  await phones.surface.claim("P1", "a", 60);
  const log = [];
  const model = {
    vision: false,
    points: ({ width, height }) => [width, height],
    place: (_, x, y) => [x, y],
    async ask(request) {
      const kind = request.schema.properties.achieved ? "check" : "decide";
      log.push(kind + " asked");
      const value = await (kind === "check" ? check : decide)(request, log);
      log.push(kind + " answered");
      return { value, usage: { input: 1, output: 1 } };
    },
  };
  const context = { task: { goal: "Find it" }, past: [], state: {}, surface: phones.surface, model, serial: "P1", agent: "a", signal: new AbortController().signal, begin: () => true };
  return { log, go: () => step(context) };
}

const done = plan("done", { text: "Found" });
const first = { action: "done", line: 0, x: 0, y: 0, text: "Found", weighty: false };

test("the check starts as soon as the report is written, before the rest of the answer", async (t) => {
  const { log, go } = await setUp(t, {
    async decide(request, log) {
      request.early(first);
      await new Promise((done) => setTimeout(done, 50));
      log.push("rest of the answer written");
      return done;
    },
    check: async () => ({ achieved: true, evidence: "it shows" }),
  });
  assert.equal((await go()).status, "done");
  assert.ok(log.indexOf("check asked") < log.indexOf("rest of the answer written"), log.join(", "));
});

test("the check ends at its first yes, and its call is stopped", async (t) => {
  let stopped = false;
  const { go } = await setUp(t, {
    decide: async () => done,
    check: (request) =>
      new Promise((_, fail) => {
        request.signal.addEventListener("abort", () => ((stopped = true), fail(request.signal.reason)));
        request.early({ achieved: true });
      }),
  });
  const out = await go();
  assert.deepEqual([out.status, out.result], ["done", "Found"]);
  await new Promise((done) => setImmediate(done));
  assert.ok(stopped);
});

test("a no waits for the reason", async (t) => {
  const { go } = await setUp(t, {
    decide: async () => done,
    async check(request) {
      request.early({ achieved: false });
      return { achieved: false, evidence: "the list is still loading" };
    },
  });
  assert.equal((await go()).outcome, "refused, the check said: the list is still loading");
});

test("a report that changed before the answer was finished is checked again", async (t) => {
  const claims = [];
  const { go } = await setUp(t, {
    async decide(request) {
      request.early({ ...first, text: "Fou" });
      return done;
    },
    async check(request) {
      claims.push(request.prompt.match(/with the result "([^"]*)"/)[1]);
      return { achieved: true, evidence: "it shows" };
    },
  });
  assert.equal((await go()).result, "Found");
  assert.deepEqual(claims, ["Fou", "Found"]);
});
