import { test } from "node:test";
import assert from "node:assert/strict";
import { Failure } from "../src/http.mjs";
import { makeRunner } from "../src/runner.mjs";
import { lockFolder, openStore } from "../src/store.mjs";
import { plan, pretendPhones, scriptedModel, tempStore, until } from "./fake.mjs";

async function setUp(t, { model, serials = ["P1"], ...more }) {
  const phones = await pretendPhones(serials);
  const { store, folder, drop } = tempStore(more.clock);
  const ana = store.addCustomer("ana");
  for (const serial of serials) store.givePhone(ana, serial);
  const options = { store, surface: phones.surface, modelFor: () => model, tickMs: 10, retryMs: 1, log() {}, ...more };
  const runner = makeRunner(options);
  t.after(async () => {
    await runner.close();
    phones.close();
    drop();
  });
  const add = (goal, extra = {}) => store.addTask(ana.id, { goal, max_steps: 50, max_ms: 60_000, ...extra }).id;
  const reach = (id, status) => until(() => store.get(id).status === status && store.get(id), `${status} (now ${store.get(id).status}: ${store.get(id).reason})`);
  const steps = (id) => store.events(id).filter((e) => e.kind === "step").map((e) => `${e.text}: ${e.outcome}`);
  return { phones, store, folder, ana, runner, options, add, reach, steps };
}
const tap = (line, more) => plan("tap", { line, ...more });

test("a task goes step by step to a checked result, then frees its phone", async (t) => {
  const model = scriptedModel(tap(1, { memory: "in the chat app" }), plan("done", { text: "Four o'clock" }));
  const { phones, store, runner, add, reach, steps } = await setUp(t, { model });
  const id = add("When does Priya come?");
  runner.start();
  const task = await reach(id, "done");
  assert.equal(task.result, "Four o'clock");
  assert.equal(task.steps, 1);
  assert.deepEqual([task.input_tokens, task.output_tokens], [21, 5]);
  assert.deepEqual(steps(id), ['tap "Chat": done']);
  assert.match(model.asked[1].prompt, /Your memory:\nin the chat app/);
  assert.match(model.asked[1].prompt, /- tap "Chat": done/);
  assert.ok(model.asked[2].schema.properties.achieved, "the result was checked");
  await until(() => phones.phones.get("P1").claim === null, "the release");
  assert.equal(store.held().size, 0);
});

test("far more than twelve steps are fine, the task's own limit is kept", async (t) => {
  let turn = 0;
  const model = scriptedModel(() => plan(turn++ % 2 ? "back" : "home"));
  const { runner, add, reach } = await setUp(t, { model });
  const id = add("keep going", { max_steps: 45 });
  runner.start();
  const task = await reach(id, "failed");
  assert.equal(task.steps, 45);
  assert.match(task.reason, /45 steps/);
});

test("sending waits for the owner, then happens once", async (t) => {
  const model = scriptedModel(tap(1), plan("type", { text: "On my way" }), tap(4), plan("done", { text: "Sent" }));
  const { phones, store, ana, runner, add, reach, steps } = await setUp(t, { model });
  const id = add("Tell Priya I am on my way");
  runner.start();
  await reach(id, "waiting");
  const phone = phones.phones.get("P1");
  assert.equal(phone.screen, "chat", "nothing was sent");
  const asked = store.proposal(id);
  assert.equal(asked.proposal.name, 'tap "Send"');
  assert.deepEqual(asked.proposal.typed, ["On my way"]);
  assert.equal(Buffer.from(asked.picture).readUInt32BE(0), 0x89504e47);
  assert.ok(phone.claim, "the phone is kept on this screen");
  store.answer(ana.id, id, asked.id, true, null);
  await reach(id, "done");
  assert.equal(phone.acts.filter((act) => act.n === 4).length, 1);
  assert.deepEqual(steps(id), ['tap "Chat": done', 'type "On my way": done', 'tap "Send": done']);
  assert.throws(() => store.answer(ana.id, id, asked.id, true, null), /already/);
});

test("a drag onto a button that counts waits for the owner too", async (t) => {
  const model = scriptedModel(tap(1), plan("drag", { line: 5, text: "line 4" }), plan("done", { text: "Sent" }));
  const { phones, store, ana, runner, add, reach } = await setUp(t, { model });
  const id = add("Send Priya the picture");
  runner.start();
  await reach(id, "waiting");
  const phone = phones.phones.get("P1");
  assert.equal(phone.acts.length, 1, "nothing was dragged");
  const asked = store.proposal(id);
  assert.equal(asked.proposal.name, 'drag "Attach" to "Send"');
  store.answer(ana.id, id, asked.id, true, null);
  await reach(id, "done");
  assert.deepEqual(phone.acts.at(-1), { type: "swipe", from: [540, 450], to: [540, 350], ms: 800 });
});

test("a no is told to the model with the owner's words", async (t) => {
  const model = scriptedModel(tap(1), tap(4), plan("done", { text: "Left it" }));
  const { phones, store, ana, runner, add, reach } = await setUp(t, { model });
  const id = add("Tell Priya");
  runner.start();
  await reach(id, "waiting");
  store.answer(ana.id, id, store.proposal(id).id, false, "I will call her");
  await reach(id, "done");
  assert.equal(phones.phones.get("P1").screen, "chat");
  assert.match(model.asked[2].prompt, /tap "Send": they said no, do not do it, and said: I will call her/);
});

test("what was agreed is not done on another screen", async (t) => {
  const model = scriptedModel(tap(1), tap(4), plan("done"));
  const { phones, store, ana, runner, add, reach, steps } = await setUp(t, { model });
  const id = add("Tell Priya");
  runner.start();
  await reach(id, "waiting");
  phones.phones.get("P1").screen = "home";
  store.answer(ana.id, id, store.proposal(id).id, true, null);
  await reach(id, "done");
  assert.match(steps(id).at(-1), /not done, the screen had changed/);
  assert.equal(phones.phones.get("P1").acts.length, 1);
});

test("a yes does not carry over to other content behind the same button", async (t) => {
  // Neither for a line, nor for Enter in a field of the same name.
  for (const move of [tap(4), plan("enter")]) {
    const model = scriptedModel(tap(1), move, plan("done"));
    const { phones, store, ana, runner, add, reach, steps } = await setUp(t, { model });
    const id = add("Tell Priya");
    runner.start();
    await reach(id, "waiting");
    phones.phones.get("P1").screen = "stranger";
    store.answer(ana.id, id, store.proposal(id).id, true, null);
    await reach(id, "done");
    assert.match(steps(id).at(-1), /not done, the screen had changed/);
    assert.equal(phones.phones.get("P1").acts.length, 1, "nothing was sent to somebody else");
    await runner.close();
  }
});

const reply = { action: "type", target: "Message", text: "On my way", weighty: false };

test("a planned move whose answer was lost is not made again unasked", async (t) => {
  const model = scriptedModel(tap(1, { then: [reply, { ...reply, action: "scroll", target: "", text: "down" }] }), plan("done"));
  const one = await setUp(t, { model });
  const act = one.phones.surface.act;
  one.phones.surface.act = async (serial, agent, acts, ...rest) => {
    const answer = await act(serial, agent, acts, ...rest);
    if (acts[0].type === "type") throw new Failure("the answer was lost");
    return answer;
  };
  const id = one.add("Tell Priya");
  one.runner.start();
  await one.reach(id, "done");
  assert.deepEqual(one.phones.phones.get("P1").acts.map((made) => made.type), ["tap", "type"]);
  assert.match(model.asked[1].prompt, /type "On my way" \(planned\): unknown, the phone did not answer/);
});

test("a planned move cut off by a crash is not made again after a restart", async (t) => {
  const model = scriptedModel(tap(1, { then: [reply] }));
  const first = await setUp(t, { model });
  let release;
  first.phones.onAct = (act) => act.type === "type" && new Promise((go) => (release = go));
  const id = first.add("Tell Priya");
  first.runner.start();
  await until(() => release, "the typing");
  // As after a power cut: another program opens the same folder.
  const store = openStore(first.folder);
  const next = scriptedModel(plan("done"));
  const runner = makeRunner({ ...first.options, store, modelFor: () => next });
  runner.start();
  try {
    await first.reach(id, "done");
    assert.equal(first.phones.phones.get("P1").acts.filter((act) => act.type === "type").length, 1);
    assert.match(next.asked[0].prompt, /type "On my way" \(planned\): the program stopped here/);
  } finally {
    first.phones.onAct = null;
    release();
    await runner.close();
    store.close();
  }
});

test("text typed before the model failed is still shown when the owner is asked", async (t) => {
  const model = scriptedModel(tap(1), plan("type", { text: "On my way" }), tap(4));
  const ask = model.ask;
  let turn = 0;
  model.ask = async (request) => {
    turn += 1;
    const out = await ask(request);
    if (turn !== 2) return out;
    request.early(out.value);
    await until(() => phones.phones.get("P1").acts.length === 2, "the typing");
    throw new Failure("the model went away");
  };
  const { phones, store, runner, add, reach } = await setUp(t, { model });
  const id = add("Tell Priya");
  runner.start();
  await reach(id, "waiting");
  assert.deepEqual(store.proposal(id).proposal.typed, ["On my way"]);
});

test("typing cannot press Enter", async (t) => {
  for (const action of ["type", "retype"])
    for (const text of ["On my way\n", "a\rb", "a\tb", "a\u2028b"]) {
      const { phones, runner, add, reach, steps } = await setUp(t, { model: scriptedModel(tap(1), plan(action, { text }), plan("done")) });
      const id = add("Tell Priya");
      runner.start();
      await reach(id, "done");
      assert.match(steps(id)[1], /refused, text cannot hold Enter/);
      assert.equal(phones.phones.get("P1").acts.length, 1);
      await runner.close();
    }
});

test("Enter in a message and a step the model calls weighty also wait", async (t) => {
  for (const second of [plan("enter"), tap(5, { weighty: true }), plan("tap", { x: 500, y: 350 })]) {
    const { phones, runner, add, reach } = await setUp(t, { model: scriptedModel(tap(1), second) });
    const id = add("Tell Priya");
    runner.start();
    await reach(id, "waiting");
    assert.equal(phones.phones.get("P1").acts.length, 1);
    await runner.close();
  }
});

test("a model that calls harmless steps weighty does not wake the owner", async (t) => {
  const careful = { weighty: true };
  const model = scriptedModel(plan("home", careful), plan("scroll", { text: "down", ...careful }), plan("back", careful), plan("done"));
  const { runner, add, reach, steps } = await setUp(t, { model });
  const id = add("look around");
  runner.start();
  await reach(id, "done");
  assert.equal(steps(id).length, 3);
});

test("an app that forbids pictures is worked from its lines", async (t) => {
  const model = scriptedModel(tap(1), plan("tap", { x: 5, y: 5 }), tap(4), plan("done"));
  const { phones, store, ana, runner, add, reach, steps } = await setUp(t, { model });
  phones.phones.get("P1").secret = true;
  const id = add("Tell Priya");
  runner.start();
  await reach(id, "waiting");
  assert.equal(model.asked[0].image, null);
  assert.match(steps(id)[1], /there is no picture/);
  store.answer(ana.id, id, store.proposal(id).id, true, null);
  await reach(id, "done");
});

test("a password or a robot check stops the task before the model is asked", async (t) => {
  // Such screens often forbid pictures too, which must not get in the way.
  for (const [line, why] of [[2, /password/], [3, /not a robot/]]) {
    const model = scriptedModel(tap(line), tap(2));
    const { phones, store, ana, runner, add, reach } = await setUp(t, { model });
    phones.phones.get("P1").secret = true;
    const id = add("Get in");
    runner.start();
    assert.match((await reach(id, "needs_person")).reason, why);
    assert.ok(phones.phones.get("P1").claim && store.held().has("P1"), "the phone is kept for the person on this screen");
    assert.equal(model.asked.length, 1);
    assert.equal(phones.phones.get("P1").acts.length, 1);
    // Going on changes nothing while the check is still there.
    store.ask(ana.id, id, "resume");
    await reach(id, "needs_person");
    assert.equal(phones.phones.get("P1").acts.length, 1);
    await runner.close();
  }
});

test("nobody answers: the phone is freed and the question withdrawn", async (t) => {
  let now = 1_000_000;
  const model = scriptedModel(tap(1), tap(4));
  const { phones, store, ana, runner, add, reach } = await setUp(t, { model, clock: () => now });
  const id = add("Tell Priya");
  runner.start();
  await reach(id, "waiting");
  const asked = store.proposal(id);
  now += 16 * 60_000;
  await reach(id, "paused");
  await until(() => phones.phones.get("P1").claim === null, "the release");
  assert.throws(() => store.answer(ana.id, id, asked.id, true, null), /withdrawn/);
});

test("a stopped program goes on where it was, and says what it does not know", async (t) => {
  const model = scriptedModel(tap(1), () => new Promise(() => {}));
  const first = await setUp(t, { model });
  const id = first.add("When does Priya come?");
  first.runner.start();
  await until(() => model.asked.length === 2, "the second question");
  // As after a power cut: no goodbye, and one step without its outcome.
  first.store.say(id, "step", "scroll down");
  const store = openStore(first.folder);
  const next = scriptedModel(plan("done", { text: "Four" }));
  const runner = makeRunner({ ...first.options, store, modelFor: () => next });
  runner.start();
  await first.reach(id, "done");
  assert.match(next.asked[0].prompt, /- tap "Chat": done\n- scroll down: the program stopped here/);
  await runner.close();
  store.close();
});

test("a yes is used up before the phone is touched, so a crash cannot send twice", async (t) => {
  const model = scriptedModel(tap(1), tap(4), plan("done"));
  const { phones, store, ana, runner, add, reach } = await setUp(t, { model });
  const id = add("Tell Priya");
  runner.start();
  await reach(id, "waiting");
  const asked = store.proposal(id);
  // The yes is gone by the time the phone is touched.
  let left = "not looked";
  phones.onAct = () => { left = store.approved(id); };
  store.answer(ana.id, id, asked.id, true, null);
  await reach(id, "done");
  assert.equal(left, undefined);
  assert.equal(store.useUp(asked.id), false);
  assert.equal(phones.phones.get("P1").acts.filter((act) => act.n === 4).length, 1);
});

test("pause and cancel hold before the next touch", async (t) => {
  let answer;
  const model = scriptedModel(() => new Promise((go) => (answer = go)));
  const { phones, store, ana, runner, add, reach } = await setUp(t, { model });
  const id = add("Open the chat");
  runner.start();
  await until(() => answer, "the question");
  store.ask(ana.id, id, "pause");
  answer(tap(1));
  await until(() => phones.phones.get("P1").claim === null, "the release");
  assert.equal(phones.phones.get("P1").acts.length, 0);
  assert.equal(store.get(id).status, "paused");
  answer = null;
  store.ask(ana.id, id, "resume");
  await until(() => answer, "the next question");
  store.ask(ana.id, id, "cancel");
  answer(tap(1));
  await reach(id, "cancelled");
  assert.throws(() => store.ask(ana.id, id, "resume"), /cannot resume/);
});

test("a phone locked with a PIN is left to a person at once", async (t) => {
  const model = scriptedModel(plan("done", { text: "Four" }));
  const { phones, store, ana, runner, add, reach } = await setUp(t, { model });
  const phone = phones.phones.get("P1");
  phone.locked = true;
  // A plain command would not notice by itself: it asks no model.
  for (const goal of ["When does Priya come?", "Go home"]) {
    const id = add(goal);
    runner.start();
    assert.match((await reach(id, "needs_person")).reason, /locked/);
    assert.equal(phone.acts.length, 0);
    assert.equal(model.asked.length, 0);
    store.ask(ana.id, id, "cancel");
    await runner.freeTask(store.get(id));
  }
  phone.locked = false;
  await reach(add("When does Priya come?"), "done");
});

test("tasks share out the phones, one at a time on each", async (t) => {
  const open = [];
  const model = scriptedModel(() => new Promise((go) => open.push(go)));
  const { store, runner, add, reach } = await setUp(t, { model, serials: ["P1", "P2"] });
  const ids = ["a", "b", "c"].map((goal) => add(goal));
  runner.start();
  await until(() => open.length === 2, "two tasks at work");
  assert.deepEqual(ids.map((id) => store.get(id).status), ["running", "running", "queued"]);
  assert.notEqual(store.get(ids[0]).serial, store.get(ids[1]).serial);
  open[0](plan("done"));
  await until(() => open.length === 3, "the third task");
  open[1](plan("done"));
  open[2](plan("done"));
  for (const id of ids) await reach(id, "done");
});

test("a broken phone or model is tried again, then left to a person", async (t) => {
  let turn = 0;
  const flaky = scriptedModel(() => { if (turn++ < 3) throw new Failure("http://10.0.0.5 answered 500"); return plan("done"); });
  const one = await setUp(t, { model: flaky });
  const id = one.add("a");
  one.runner.start();
  await one.reach(id, "done");
  assert.ok(!JSON.stringify(one.store.events(id)).includes("10.0.0.5"), "a customer does not see what is inside");
  const dead = await setUp(t, { model: scriptedModel(() => { throw new Failure("bad key", true); }) });
  const other = dead.add("b");
  dead.runner.start();
  assert.match((await dead.reach(other, "needs_person")).reason, /operator/);
});

test("a program that failed frees its phone at once; nobody on the screen can mend it", async (t) => {
  const { phones, store, add, reach, runner } = await setUp(t, { model: scriptedModel(() => { throw new Failure("no program", true); }) });
  const id = add("a");
  runner.start();
  await reach(id, "needs_person");
  await until(() => phones.phones.get("P1").claim === null, "the release");
  assert.equal(store.held().size, 0);
  assert.equal(store.holding().length, 0);
});

test("a task whose run broke frees its phone", async (t) => {
  const { phones, store, add, reach, runner } = await setUp(t, { model: scriptedModel(plan("done")) });
  store.approved = () => { throw Error("the database broke"); };
  const id = add("a");
  runner.start();
  assert.match((await reach(id, "needs_person")).reason, /program failed/);
  await until(() => phones.phones.get("P1").claim === null, "the release");
});

test("the same useless step is not repeated for ever", async (t) => {
  const model = scriptedModel(tap(4));
  const { phones, runner, add, reach } = await setUp(t, { model });
  const id = add("Find the settings for sound");
  runner.start();
  assert.match((await reach(id, "needs_person")).reason, /changed nothing 3 times/);
  assert.equal(phones.phones.get("P1").acts.length, 3);
});

test("a result the check does not believe is worked on further", async (t) => {
  const model = scriptedModel(plan("done", { text: "All good" }));
  const real = model.ask;
  model.ask = async (request) => (request.schema.properties.achieved ? { value: { achieved: false, evidence: "this is the home screen" }, usage: { input: 0, output: 0 } } : real(request));
  const { runner, add, reach, steps } = await setUp(t, { model });
  const id = add("Find it");
  runner.start();
  assert.match((await reach(id, "needs_person")).reason, /home screen/);
  assert.equal(steps(id).length, 2);
});

test("an answer that breaks the schema never reaches the phone", async (t) => {
  const model = scriptedModel({ action: "tap", line: "1" }, plan("shell", { text: "rm" }), tap(99), plan("open", { text: "tel:911" }), plan("done"));
  const { phones, runner, add, reach, steps } = await setUp(t, { model });
  const id = add("x");
  runner.start();
  await reach(id, "done");
  assert.equal(phones.phones.get("P1").acts.length, 0);
  assert.ok(steps(id).every((step) => step.includes("refused")));
  assert.equal(steps(id).length, 4);
});

test("only one program works from a folder", (t) => {
  const { folder, drop } = tempStore();
  const unlock = lockFolder(folder);
  assert.throws(() => lockFolder(folder), /Another phone-agent/);
  unlock();
  lockFolder(folder)();
  t.after(drop);
});
