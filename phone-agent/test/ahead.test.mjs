import { test } from "node:test";
import assert from "node:assert/strict";
import { step } from "../src/loop.mjs";
import { plan, pretendPhones, scriptedModel } from "./fake.mjs";

async function setUp(t, ...answers) {
  const phones = await pretendPhones();
  t.after(() => phones.close());
  await phones.surface.claim("P1", "a", 60);
  const model = { ...scriptedModel(...answers), vision: false };
  const context = { task: { goal: "Tell Priya I am on my way" }, past: [], state: {}, surface: phones.surface, model, serial: "P1", agent: "a", signal: new AbortController().signal, begin: () => true };
  // Steps one after the other, as the runner takes them.
  const go = async () => {
    const out = await step(context);
    context.state = out.state;
    if (out.text) context.past = [...context.past, { text: out.text, outcome: out.outcome }];
    return out;
  };
  return { phone: phones.phones.get("P1"), model, go };
}

const ahead = (action, target, text = "", weighty = false) => ({ action, target, text, weighty });

test("moves planned ahead are made without asking the model again", async (t) => {
  const { phone, model, go } = await setUp(t, plan("tap", { line: 1, then: [ahead("type", "Message", "On my way")] }));
  assert.equal((await go()).text, 'tap "Chat"');
  assert.equal(phone.screen, "chat");
  const out = await go();
  assert.equal(out.text, 'type "On my way" (planned)');
  assert.equal(out.outcome, "done");
  assert.equal(model.asked.length, 1);
  assert.equal(phone.acts.at(-1).text, "On my way");
});

test("a planned move that needs the owner goes back to the model", async (t) => {
  const { phone, model, go } = await setUp(t, plan("tap", { line: 1, then: [ahead("tap", "Send")] }), plan("wait"));
  await go();
  const out = await go();
  assert.equal(out.text, "wait");
  assert.equal(phone.acts.length, 2, "Send was not touched");
  assert.equal(model.asked.length, 2);
  assert.match(model.asked[1].prompt, /planned move tap "Send" was not made: the owner must agree to it first/);
});

test("a planned move the model calls weighty, or does not say so of, goes back to it", async (t) => {
  for (const weighty of [true, null]) {
    const { phone, model, go } = await setUp(t, plan("tap", { line: 1, then: [ahead("tap", "Attach", "", weighty)] }), plan("wait"));
    await go();
    await go();
    assert.equal(phone.acts.filter((act) => act.type === "tap").length, 1);
    assert.match(model.asked[1].prompt, /planned move tap "Attach" was not made: the owner must agree/);
  }
});

test("a planned OK goes back to the model, which sees what it agrees to", async (t) => {
  const { phone, model, go } = await setUp(t, plan("home", { then: [ahead("tap", "OK")] }), plan("wait"));
  await go();
  phone.screen = "empty";
  await go();
  assert.equal(phone.acts.filter((act) => act.type === "tap").length, 0);
  assert.match(model.asked[1].prompt, /planned move tap "OK" was not made: its name does not say what it agrees to/);
});

test("a planned move whose line is not there goes back to the model", async (t) => {
  const { model, go } = await setUp(t, plan("tap", { line: 1, then: [ahead("tap", "Photos"), ahead("back", "")] }), plan("wait"));
  await go();
  await go();
  assert.match(model.asked[1].prompt, /planned move tap "Photos" was not made: no line is named "Photos"/);
  assert.deepEqual((await go(), model.asked.length), 3, "the rest of the plan was dropped");
});

test("a password screen stops planned moves for a person", async (t) => {
  const { phone, model, go } = await setUp(t, plan("tap", { line: 2, then: [ahead("tap", "Next")] }));
  await go();
  assert.equal(phone.screen, "login");
  assert.equal((await go()).status, "needs_person");
  assert.equal(phone.acts.length, 1);
  assert.equal(model.asked.length, 1);
});

test("an answer with a broken plan ahead is refused", async (t) => {
  const { phone, go } = await setUp(t, plan("tap", { line: 1, then: "tap Send" }));
  assert.match((await go()).outcome, /refused, then was missing or wrong/);
  assert.equal(phone.acts.length, 0);
});

test("the move is made while the model is still writing the rest of its answer", async (t) => {
  const { phone, model, go } = await setUp(t, plan("tap", { line: 1 }));
  let release;
  const real = model.ask;
  model.ask = async (request) => {
    request.early({ action: "tap", line: 1, x: 0, y: 0, text: "", weighty: false });
    await new Promise((done) => (release = done));
    return real(request);
  };
  const out = go();
  await new Promise((done) => setTimeout(done, 100));
  assert.equal(phone.screen, "chat", "tapped before the answer was finished");
  release();
  assert.equal((await out).text, 'tap "Chat"');
  assert.equal(phone.acts.length, 1);
});

test("a move that needs the owner is never made early", async (t) => {
  const { phone, model, go } = await setUp(t, plan("tap", { line: 1 }));
  phone.screen = "chat";
  const real = model.ask;
  model.ask = async (request) => {
    request.early({ action: "tap", line: 4, x: 0, y: 0, text: "", weighty: false });
    return real({ ...request, early: null });
  };
  model.ask = ((ask) => async (request) => {
    const out = await ask(request);
    return { ...out, value: plan("tap", { line: 4 }) };
  })(model.ask);
  const out = await go();
  assert.equal(out.proposal.name, 'tap "Send"');
  assert.equal(phone.acts.length, 0);
});
