import { test } from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { setTimeout as sleep } from "node:timers/promises";
import { Failure } from "../src/http.mjs";
import { makeRunner } from "../src/runner.mjs";
import { makeServer } from "../src/server.mjs";
import { turns } from "../src/surface.mjs";
import { plan, pretendPhones, scriptedModel, tempStore, until } from "./fake.mjs";

const tap = (line) => plan("tap", { line });

async function setUp(t, { count = 3, model, parallel = 100, voice = null }) {
  const serials = Array.from({ length: count }, (_, i) => "P" + String(i + 1).padStart(3, "0"));
  const phones = await pretendPhones([...serials, "OTHER"]);
  const { store, drop } = tempStore();
  const runner = makeRunner({ store, surface: phones.surface, modelFor: () => (typeof model === "function" ? model() : model), parallel, tickMs: 10, log() {} });
  const server = makeServer({ store, runner, surface: phones.surface, voice, log() {} });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  runner.start();
  t.after(async () => {
    server.close();
    await runner.close();
    phones.close();
    drop();
  });
  const base = "http://127.0.0.1:" + server.address().port;
  const client = (key) => async (method, path, body) => {
    const reply = await fetch(base + path, { method, headers: { Authorization: "Bearer " + key }, ...(body && { body: Buffer.isBuffer(body) ? body : JSON.stringify(body) }) });
    return { status: reply.status, body: await reply.json() };
  };
  const ana = store.addCustomer("ana");
  for (const serial of serials) store.givePhone(ana, serial);
  const ben = store.addCustomer("ben");
  store.givePhone(ben, "OTHER");
  const tasks = client(store.addKey(ana, "tasks"));
  const settled = async (id, is) => {
    for (const end = Date.now() + 20_000; Date.now() < end; await sleep(20)) {
      const { body } = await tasks("GET", "/v1/orders/" + id);
      if (is(body.counts)) return body;
    }
    throw Error("the order did not get there in time");
  };
  return { store, phones, base, serials, tasks, settled, ana, approve: client(store.addKey(ana, "approve")), ben: client(store.addKey(ben, "tasks")) };
}

// Each phone's own next move, from what its own screen shows.
const perPhone = (moves) => scriptedModel(({ prompt }) => moves(prompt));

test("one order is carried out by a hundred phones at once, each deciding for itself", async (t) => {
  let now = 0, most = 0;
  const model = perPhone(async (prompt) => {
    most = Math.max(most, ++now);
    await sleep(150);
    now -= 1;
    return prompt.includes("See you at four") ? plan("done", { text: "The chat is open" }) : tap(1);
  });
  const { tasks, settled, phones, serials } = await setUp(t, { count: 100, model });
  const made = await tasks("POST", "/v1/orders", { goal: "Open the chat with Priya" });
  assert.equal(made.status, 200);
  assert.equal(made.body.tasks.length, 100);
  const done = await settled(made.body.order, (counts) => counts.done === 100);
  assert.ok(done.tasks.every((task) => task.result === "The chat is open"));
  assert.ok(serials.every((id) => phones.phones.get(id).acts.length === 1), "every phone was touched once");
  assert.equal(phones.phones.get("OTHER").acts.length, 0, "another customer's phone was left alone");
  assert.ok(most > 60, `the phones work side by side, at most ${most} did`);
  await until(() => serials.every((id) => phones.phones.get(id).claim === null), "giving every phone back");
});

test("an order goes to the phones that are on, or to those named, or to none", async (t) => {
  const { tasks, phones, store, ana } = await setUp(t, { model: scriptedModel(plan("wait")) });
  phones.phones.get("P002").on = false;
  const to = async (body) => (await tasks("POST", "/v1/orders", body)).body.tasks?.map((task) => task.phone);
  assert.deepEqual(await to({ goal: "Look" }), ["P001", "P003"]);
  assert.deepEqual(await to({ goal: "Look", phones: ["P003", "P002", "P003"] }), ["P002", "P003"]);
  const before = store.tasks(ana.id, {}).length;
  assert.equal((await tasks("POST", "/v1/orders", { goal: "Look", phones: ["P001", "OTHER"] })).status, 404);
  assert.equal(store.tasks(ana.id, {}).length, before, "a wrong phone leaves no half an order");
  assert.equal((await tasks("POST", "/v1/orders", { goal: "Look", phones: [] })).status, 400);
  for (const phone of phones.phones.values()) phone.on = false;
  assert.equal((await tasks("POST", "/v1/orders", { goal: "Look" })).status, 409);
});

test("a phone reserved for an account takes part under its account", async (t) => {
  const { tasks, store, ana, settled } = await setUp(t, { count: 2, model: scriptedModel(plan("done", { text: "ok" })) });
  store.bindAccount(ana, "qa-1", "P002");
  const { body } = await tasks("POST", "/v1/orders", { goal: "Look" });
  assert.deepEqual(body.tasks.map((task) => task.account), [undefined, "qa-1"]);
  await settled(body.order, (counts) => counts.done === 2);
});

test("asking twice with the same id makes one order", async (t) => {
  const { tasks } = await setUp(t, { model: scriptedModel(plan("wait")) });
  const first = await tasks("POST", "/v1/orders", { goal: "Look", id: "o-1" });
  const again = await tasks("POST", "/v1/orders", { goal: "Look", id: "o-1" });
  assert.equal(again.body.order, first.body.order);
  assert.equal((await tasks("GET", "/v1/tasks")).body.tasks.length, 3);
  assert.equal((await tasks("POST", "/v1/orders", { goal: "Else", id: "o-1" })).status, 409);
});

test("stopping an order stops every phone before its next touch", async (t) => {
  const model = scriptedModel(({ signal }) => new Promise((_, fail) => signal.addEventListener("abort", () => fail(signal.reason))));
  const { tasks, phones, settled, serials, ben } = await setUp(t, { count: 20, parallel: 10, model });
  const { body } = await tasks("POST", "/v1/orders", { goal: "Look" });
  await settled(body.order, (counts) => counts.running === 10 && counts.queued === 10);
  assert.equal((await ben("POST", `/v1/orders/${body.order}/cancel`)).status, 404, "another customer cannot reach it");
  const stopped = await tasks("POST", `/v1/orders/${body.order}/cancel`);
  assert.deepEqual(stopped.body.counts, { cancelled: 20 });
  await until(() => serials.every((id) => phones.phones.get(id).claim === null), "giving every phone back");
  assert.ok(serials.every((id) => phones.phones.get(id).acts.length === 0));
});

test("every phone still asks before a step that counts, and one yes is for one phone", async (t) => {
  const model = perPhone((prompt) => (prompt.includes("On my way") ? plan("done", { text: "Sent" }) : prompt.includes("Send") ? tap(4) : tap(1)));
  const { tasks, approve, settled, phones } = await setUp(t, { model });
  const { body } = await tasks("POST", "/v1/orders", { goal: "Tell Priya" });
  const asking = await settled(body.order, (counts) => counts.waiting === 3);
  const answer = (task) => `/v1/tasks/${task.task}/approvals/${task.approval.id}`;
  assert.equal((await tasks("POST", answer(asking.tasks[0]), { approve: true })).status, 403);
  await approve("POST", answer(asking.tasks[0]), { approve: true });
  const after = await settled(body.order, (counts) => counts.done === 1);
  assert.equal(after.counts.waiting, 2);
  assert.deepEqual([...phones.phones.values()].map((phone) => phone.screen), ["sent", "chat", "chat", "home"]);
});

test("a plain order is carried out without a model, and any other waits for one", async (t) => {
  const model = () => { throw new Failure("Set ANTHROPIC_API_KEY", true); };
  const { tasks, settled, phones } = await setUp(t, { model });
  const plain = await tasks("POST", "/v1/orders", { goal: "Open Settings." });
  await settled(plain.body.order, (counts) => counts.done === 3);
  assert.equal(phones.phones.get("P001").acts.length, 1);
  const other = await tasks("POST", "/v1/orders", { goal: "Find the version" });
  await settled(other.body.order, (counts) => counts.needs_person === 3);
  assert.equal(phones.phones.get("P001").acts.length, 1);
});

test("speech becomes text and starts nothing by itself", async (t) => {
  const heard = [];
  const { tasks, base } = await setUp(t, { model: scriptedModel(plan("wait")), voice: async (sound) => (heard.push(sound), "Open Settings") });
  assert.deepEqual((await tasks("POST", "/v1/voice", Buffer.from("sound"))).body, { text: "Open Settings" });
  assert.equal(heard[0].toString(), "sound");
  assert.deepEqual((await tasks("GET", "/v1/tasks")).body.tasks, []);
  assert.equal((await tasks("POST", "/v1/voice", Buffer.alloc(8 * 1024 * 1024 + 1))).status, 413);
  assert.equal((await fetch(base + "/v1/voice", { method: "POST", body: "x" })).status, 401);
  assert.match(await (await fetch(base + "/")).text(), /Phone commander/);
});

test("only so many requests go to Surface at once, and one that is stopped gives up its place in line", async () => {
  const turn = turns(2);
  let now = 0, most = 0;
  const work = async () => { most = Math.max(most, ++now); await sleep(10); now -= 1; };
  const stop = new AbortController();
  const all = [turn(work), turn(work), turn(work, stop.signal), turn(work), turn(work)];
  stop.abort();
  const out = await Promise.allSettled(all);
  assert.deepEqual(out.map(({ status }) => status), ["fulfilled", "fulfilled", "rejected", "fulfilled", "fulfilled"]);
  assert.equal(most, 2);
  most = 0;
  await Promise.all([turn(work), turn(work), turn(work)]);
  assert.equal(most, 2, "no place was lost to the one that was stopped");
});
