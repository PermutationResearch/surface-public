import { test } from "node:test";
import assert from "node:assert/strict";
import { step } from "../src/loop.mjs";
import { plan, pretendPhones, scriptedModel } from "./fake.mjs";

async function setUp(t, quick, strong) {
  const phones = await pretendPhones();
  t.after(() => phones.close());
  await phones.surface.claim("P1", "a", 60);
  const fast = { ...scriptedModel(...quick), vision: false };
  const model = { ...scriptedModel(...strong), vision: false };
  const context = { task: { goal: "Tell Priya I am on my way" }, past: [], state: {}, surface: phones.surface, model, fast, serial: "P1", agent: "a", signal: new AbortController().signal, begin: () => true };
  const go = async () => {
    const out = await step(context);
    context.state = out.state;
    if (out.text) context.past = [...context.past, { text: out.text, outcome: out.outcome }];
    return out;
  };
  const plans = (who) => who.asked.filter((r) => r.schema.properties.action).length;
  return { phone: phones.phones.get("P1"), fast, model, go, plans, context };
}

test("the fast model decides ordinary moves, and the strong one is not asked", async (t) => {
  const { phone, fast, model, go, plans, context } = await setUp(t, [plan("tap", { line: 1 })], [plan("back")]);
  assert.equal((await go()).text, 'tap "Chat"');
  assert.equal(phone.screen, "chat");
  assert.deepEqual([plans(fast), plans(model)], [1, 0]);
  assert.deepEqual(context.state.calls, { fast: 1, strong: 0 });
});

test("after a move went wrong, the strong model decides", async (t) => {
  const { fast, model, go, plans } = await setUp(t, [plan("tap", { line: 9 })], [plan("tap", { line: 1 })]);
  assert.match((await go()).outcome, /^refused, there is no line 9/);
  assert.equal((await go()).text, 'tap "Chat"');
  assert.deepEqual([plans(fast), plans(model)], [1, 1]);
});

test("a step that needs the owner is chosen by the strong model", async (t) => {
  const { phone, fast, model, go, plans } = await setUp(t, [plan("tap", { line: 1 }), plan("tap", { line: 4 })], [plan("tap", { line: 4 })]);
  await go();
  const first = await go();
  assert.match(first.outcome, /the strong model decides it/);
  assert.equal(first.proposal, undefined);
  const second = await go();
  assert.equal(second.proposal.name, 'tap "Send"');
  assert.deepEqual([plans(fast), plans(model)], [2, 1]);
  assert.equal(phone.acts.length, 1, "only Chat was touched");
});

test("when the fast model wants a person, the strong one is asked at once", async (t) => {
  const { fast, model, go, plans } = await setUp(t, [plan("ask_person", { text: "stuck" })], [plan("tap", { line: 1 })]);
  assert.equal((await go()).text, 'tap "Chat"');
  assert.deepEqual([plans(fast), plans(model)], [1, 1]);
});

test("each model checks the other's report that the goal is reached", async (t) => {
  const done = plan("done", { text: "Sent" });
  const verdicts = (who) => who.asked.filter((r) => r.schema.properties.achieved).length;
  const a = await setUp(t, [done], [plan("back")]);
  assert.equal((await a.go()).status, "done");
  assert.deepEqual([verdicts(a.fast), verdicts(a.model)], [0, 1]);
  const b = await setUp(t, [plan("ask_person", { text: "?" })], [done]);
  assert.equal((await b.go()).status, "done");
  assert.deepEqual([verdicts(b.fast), verdicts(b.model)], [1, 0]);
});

test("without a fast model the strong one does it all", async (t) => {
  const { model, go, plans, context } = await setUp(t, [plan("back")], [plan("tap", { line: 1 })]);
  context.fast = null;
  await go();
  assert.equal(plans(model), 1);
});
