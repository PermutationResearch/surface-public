import { test } from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { makeRunner } from "../src/runner.mjs";
import { makeServer } from "../src/server.mjs";
import { plan, pretendPhones, scriptedModel, tempStore, until } from "./fake.mjs";

// Opens the chat, writes something private, and reports.
const writes = () => scriptedModel(({ prompt }) =>
  prompt.includes("- type ") ? plan("done", { text: "Written" })
    : prompt.includes('"Message"') ? plan("type", { line: 3, text: "my code is 4821" })
      : plan("tap", { line: 1 }));

async function setUp(t, model) {
  const phones = await pretendPhones(["P1", "P2", "P3", "OTHER"]);
  phones.phones.get("P2").model = "Galaxy";
  const { store, drop } = tempStore();
  const runner = makeRunner({ store, surface: phones.surface, modelFor: () => model, parallel: 1, tickMs: 5, retryMs: 1, log() {} });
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
  const [ana, ben] = [store.addCustomer("ana"), store.addCustomer("ben")];
  for (const serial of ["P1", "P2", "P3"]) store.givePhone(ana, serial);
  store.givePhone(ben, "OTHER");
  const client = (customer) => {
    const key = store.addKey(customer, "tasks");
    return async (method, path, body) => {
      const reply = await fetch(`http://127.0.0.1:${server.address().port}${path}`, { method, headers: { Authorization: "Bearer " + key }, ...(body && { body: JSON.stringify(body) }) });
      return { status: reply.status, body: await reply.json() };
    };
  };
  // Every prompt but the check of the result, for one task from its start.
  const go = async (customer, phone, goal, status = "done") => {
    phones.phones.get(phone).screen = "home";
    model.asked.length = 0;
    const { id } = store.addTask(customer.id, { goal, phone, max_steps: 5, max_ms: 60_000 });
    runner.poke();
    await until(() => store.get(id).status === status, `${goal}: ${status}`);
    return model.asked.filter((asked) => !asked.schema.properties.achieved).map((asked) => asked.prompt);
  };
  return { store, ana, ben, asAna: client(ana), asBen: client(ben), go };
}

test("what worked in an app is told the next time, there and on such a phone only", async (t) => {
  const { store, ana, ben, go } = await setUp(t, writes());
  assert.ok((await go(ana, "P1", "Write my code")).every((prompt) => !prompt.includes("What worked")));
  assert.deepEqual(store.notes(ana.id).map(({ app, device, goal, text }) => [app, device, goal, text]), [
    ["org.chat", "Pixel 14", "Write my code", "type the text"],
    ["org.home", "Pixel 14", "Write my code", 'tap "Chat"'],
  ]);

  const [home, chat] = await go(ana, "P3", "Write it again");
  assert.match(home, /What worked in this app before.*\n- for "Write my code": tap "Chat"\n/);
  assert.match(chat, /- for "Write my code": type the text\n/);
  assert.ok(!home.includes("type the text"), "only of the app in front");
  assert.ok(!home.includes("4821"), "what was typed is not kept");

  assert.ok(!(await go(ana, "P2", "Write there")).join().includes("What worked"), "another kind of phone has other menus");
  assert.ok(!(await go(ben, "OTHER", "Write too")).join().includes("What worked"), "nobody sees another customer's");
});

test("only the latest ways are kept, and only of tasks that ended well with a model", async (t) => {
  const model = writes();
  const { store, ana, go } = await setUp(t, model);
  const goals = () => store.notes(ana.id).filter(({ app }) => app === "org.chat").map(({ goal }) => goal);
  await go(ana, "P1", "Scroll down");
  assert.deepEqual(store.notes(ana.id), [], "a plain command teaches nothing");
  for (const goal of ["a", "b", "c", "d", "e", "f", "c"]) await go(ana, "P1", goal);
  assert.deepEqual(goals(), ["b", "d", "e", "f", "c"], "one for each goal, the oldest goes first");
  model.ask = scriptedModel(plan("scroll", { text: "down" }), plan("ask_person", { text: "stuck" })).ask;
  await go(ana, "P1", "stuck", "needs_person");
  assert.ok(!store.notes(ana.id).some(({ goal }) => goal === "stuck"), "it did not end well");
});

test("the owner writes, reads and deletes notes about an app", async (t) => {
  const { asAna, asBen, ana, go } = await setUp(t, writes());
  const { status, body } = await asAna("POST", "/v1/notes", { app: "org.chat", text: " Priya is the one with the cat. " });
  assert.equal(status, 200);
  assert.deepEqual([body.app, body.text], ["org.chat", "Priya is the one with the cat."]);
  for (const bad of [{ app: "chat", text: "x" }, { app: "org.chat", text: " " }, { app: "org.chat", text: "x".repeat(501) }, { app: "org.chat", text: "x", more: 1 }])
    assert.equal((await asAna("POST", "/v1/notes", bad)).status, 400, JSON.stringify(bad).slice(0, 60));

  const [home, chat] = await go(ana, "P2", "Write");
  assert.ok(!home.includes("the cat"));
  assert.match(chat, /The owner's notes about this app:\n- Priya is the one with the cat\.\n/);

  assert.deepEqual((await asBen("GET", "/v1/notes")).body, { notes: [] });
  assert.equal((await asBen("DELETE", "/v1/notes/" + body.note)).status, 404);
  const all = (await asAna("GET", "/v1/notes")).body.notes;
  assert.deepEqual(all.map(({ app, goal }) => [app, goal ?? null]), [["org.chat", null], ["org.chat", "Write"], ["org.home", "Write"]]);
  for (const { note } of all) assert.equal((await asAna("DELETE", "/v1/notes/" + note)).status, 200);
  assert.deepEqual((await asAna("GET", "/v1/notes")).body, { notes: [] });

  for (let n = 0; n < 20; n++) await asAna("POST", "/v1/notes", { app: "org.chat", text: "note " + n });
  assert.equal((await asAna("POST", "/v1/notes", { app: "org.chat", text: "one more" })).status, 409);
});
