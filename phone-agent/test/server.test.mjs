import { test } from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { makeRunner } from "../src/runner.mjs";
import { makeServer } from "../src/server.mjs";
import { plan, pretendPhones, scriptedModel, tempStore, until } from "./fake.mjs";

async function setUp(t, model) {
  const phones = await pretendPhones(["P1", "P2"]);
  const { store, drop } = tempStore();
  const runner = makeRunner({ store, surface: phones.surface, modelFor: () => model, tickMs: 10, log() {} });
  const server = makeServer({ store, runner, surface: phones.surface, log() {} });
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
    const reply = await fetch(base + path, { method, headers: key ? { Authorization: "Bearer " + key } : {}, ...(body !== undefined && { body: typeof body === "string" ? body : JSON.stringify(body) }) });
    const type = reply.headers.get("content-type");
    return { status: reply.status, type, body: type === "application/json" ? await reply.json() : Buffer.from(await reply.arrayBuffer()) };
  };
  const join = (name, serial) => {
    const customer = store.addCustomer(name);
    store.givePhone(customer, serial);
    return { tasks: client(store.addKey(customer, "tasks")), approve: client(store.addKey(customer, "approve")), customer };
  };
  return { store, phones, client, ana: join("ana", "P1"), ben: join("ben", "P2") };
}
const tap = (line) => plan("tap", { line });

test("a customer gives a task, follows it and answers for it", async (t) => {
  const { ana } = await setUp(t, scriptedModel(tap(1), tap(4), plan("done", { text: "Sent" })));
  const made = await ana.tasks("POST", "/v1/tasks", { goal: "Tell Priya", id: "order-7", max_minutes: 5 });
  assert.equal(made.status, 200);
  const path = "/v1/tasks/" + made.body.task;
  const again = await ana.tasks("POST", "/v1/tasks", { goal: "Tell Priya", id: "order-7" });
  assert.equal(again.body.task, made.body.task, "asking twice makes one task");
  assert.equal((await ana.tasks("POST", "/v1/tasks", { goal: "Another", id: "order-7" })).status, 409);
  let task;
  for (let i = 0; i < 400 && task?.status !== "waiting"; i++) task = (await ana.tasks("GET", path)).body;
  assert.equal(task.approval.step, 'tap "Send"');
  const picture = await ana.tasks("GET", task.approval.picture);
  assert.equal(picture.type, "image/png");
  const answer = path + "/approvals/" + task.approval.id;
  assert.equal((await ana.tasks("POST", answer, { approve: true })).status, 403, "a task key cannot agree");
  assert.equal((await ana.approve("POST", answer, { approve: "yes" })).status, 400);
  assert.equal((await ana.approve("POST", answer, { approve: true })).status, 200);
  for (let i = 0; i < 400 && task.status !== "done"; i++) task = (await ana.tasks("GET", path)).body;
  assert.equal(task.result, "Sent");
  const { events } = (await ana.tasks("GET", path + "/events")).body;
  assert.ok(events.some((event) => event.text === 'tap "Send"' && event.outcome === "done"));
  assert.deepEqual((await ana.tasks("GET", `${path}/events?after=${events.at(-1).n}`)).body.events, []);
});

test("one customer cannot see or touch what is another's", async (t) => {
  const { ana, ben, store } = await setUp(t, scriptedModel(tap(1), tap(4)));
  const { task } = (await ana.tasks("POST", "/v1/tasks", { goal: "Private", id: "x" })).body;
  await until(() => store.get(task).status === "waiting", "the question");
  const { approval } = (await ana.tasks("GET", "/v1/tasks/" + task)).body;
  for (const [method, path, body] of [
    ["GET", ""], ["GET", "/events"], ["POST", "/cancel", {}], ["POST", "/pause", {}], ["POST", "/resume", {}],
    ["GET", `/approvals/${approval.id}.png`], ["POST", "/approvals/" + approval.id, { approve: true }],
  ])
    assert.equal((await ben.approve(method, "/v1/tasks/" + task + path, body)).status, 404, method + path);
  assert.deepEqual((await ben.tasks("GET", "/v1/tasks")).body.tasks, []);
  assert.deepEqual((await ben.tasks("GET", "/v1/tasks?before=" + task)).body.tasks, []);
  assert.deepEqual((await ben.tasks("GET", "/v1/phones")).body.phones.map((phone) => phone.id), ["P2"]);
  assert.equal((await ben.tasks("POST", "/v1/tasks", { goal: "Use hers", phone: "P1" })).status, 404);
  assert.notEqual((await ben.tasks("POST", "/v1/tasks", { goal: "Mine", id: "x" })).body.task, task, "the same id is free for each");
  assert.equal(store.get(task).status, "waiting");
  assert.throws(() => store.givePhone(ben.customer, "P1"), /belongs to ana/);
  assert.throws(() => store.takePhone("P1"), /still has the task/);
});

test("without a key there is nothing, and odd requests are refused", async (t) => {
  const { ana, client, store } = await setUp(t, scriptedModel(() => new Promise(() => {})));
  assert.equal((await client()("GET", "/v1/tasks")).status, 401);
  assert.equal((await client("pa_tasks_wrong")("GET", "/v1/tasks")).status, 401);
  for (const body of ["{", "[]", {}, { goal: " " }, { goal: "x".repeat(4001) }, { goal: "x", max_steps: 0 }, { goal: "x", max_minutes: 1.5 }, { goal: "x", shell: "id" }])
    assert.equal((await ana.tasks("POST", "/v1/tasks", body)).status, 400, JSON.stringify(body).slice(0, 40));
  assert.equal((await ana.tasks("POST", "/v1/tasks", { goal: "x", id: "y".repeat(70_000) })).status, 413);
  assert.equal((await ana.tasks("GET", "/v1/tasks?status=odd")).status, 400);
  assert.equal((await ana.tasks("GET", "/v1/tasks?limit=0")).status, 400);
  assert.equal((await ana.tasks("GET", "/v1/nothing")).status, 404);
  store.dropKeys(ana.customer, "tasks");
  assert.equal((await ana.tasks("GET", "/v1/tasks")).status, 401, "a dropped key is dead at once");
});

test("cancelling ends a task while the model is still thinking", async (t) => {
  const model = scriptedModel(() => new Promise(() => {}));
  const { ana, phones } = await setUp(t, model);
  const { task } = (await ana.tasks("POST", "/v1/tasks", { goal: "Think" })).body;
  await until(() => model.asked.length, "the question");
  assert.equal((await ana.tasks("POST", `/v1/tasks/${task}/cancel`)).body.status, "cancelled");
  await until(() => phones.phones.get("P1").claim === null, "the release");
  assert.equal((await ana.tasks("POST", `/v1/tasks/${task}/resume`)).status, 409);
});

test("account routing fences unscoped tasks and exposes bindings only to the owner", async (t) => {
  const { ana, ben, store, phones } = await setUp(t, scriptedModel(plan("done")));
  store.bindAccount(ana.customer, "fixture", "P1");
  const list = async (client) => (await client("GET", "/v1/phones")).body.phones;
  assert.equal((await list(ana.tasks))[0].account, "fixture");
  assert.equal((await list(ben.tasks))[0].account, undefined);
  assert.equal((await ben.tasks("POST", "/v1/tasks", { goal: "test", account: "fixture" })).status, 404);
  assert.equal((await ana.tasks("POST", "/v1/tasks", { goal: "test", phone: "P1" })).status, 409);
  const general = await ana.tasks("POST", "/v1/tasks", { goal: "check the default test view" });
  await until(() => store.get(general.body.task).reason === "waiting for a matching phone", "no unbound phone");
  assert.equal(phones.phones.get("P1").look, 0);
  const scoped = await ana.tasks("POST", "/v1/tasks", { goal: "check a fixture", account: "fixture" });
  assert.equal(scoped.body.account, "fixture");
  assert.equal(scoped.body.phone, "P1");
  await until(() => store.get(scoped.body.task).status === "done", "the bound job");
  assert.equal(store.get(general.body.task).status, "queued");
  store.unbindAccount(ana.customer, "fixture");
  await until(() => store.get(general.body.task).status === "done", "the general job");
});

test("an offline account phone never falls back to an online sibling", async (t) => {
  const { ana, store, phones } = await setUp(t, scriptedModel(plan("done")));
  store.takePhone("P2");
  store.givePhone(ana.customer, "P2");
  store.bindAccount(ana.customer, "fixture", "P1");
  phones.phones.get("P1").on = false;
  const scoped = await ana.tasks("POST", "/v1/tasks", { goal: "read the fixture title", account: "fixture" });
  const general = await ana.tasks("POST", "/v1/tasks", { goal: "read a test title" });
  await until(() => store.get(general.body.task).status === "done", "the general job on P2");
  assert.equal(store.get(general.body.task).serial, "P2");
  assert.equal(store.get(scoped.body.task).status, "queued");
  phones.phones.get("P1").on = true;
  await until(() => store.get(scoped.body.task).status === "done", "P1 back online");
  assert.equal(store.get(scoped.body.task).serial, "P1");
});
