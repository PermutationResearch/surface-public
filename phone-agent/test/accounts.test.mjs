import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { checkTask } from "../src/server.mjs";
import { openStore } from "../src/store.mjs";
import { tempStore } from "./fake.mjs";

function setup(t) {
  const { store, folder, drop } = tempStore();
  t.after(drop);
  const ana = store.addCustomer("ana");
  const ben = store.addCustomer("ben");
  store.givePhone(ana, "P1");
  store.givePhone(ana, "P2");
  store.givePhone(ben, "P3");
  const submit = (body) => store.addTask(ana.id, checkTask({ goal: "check the local test screen", ...body }));
  return { store, folder, ana, ben, submit };
}

test("only local alias identifiers are accepted", () => {
  for (const account of [null, 123, {}, "a@b", " bad", "", "x".repeat(65)]) {
    assert.throws(() => checkTask({ goal: "check", account }), { status: 400 });
  }
  assert.equal(checkTask({ goal: "check", account: "qa_1" }).account, "qa_1");
});

test("bindings are bijective per customer and cannot cross ownership", (t) => {
  const { store, ana, ben, submit } = setup(t);
  store.bindAccount(ana, "qa", "P1");
  assert.throws(() => store.bindAccount(ana, "qa", "P2"));
  assert.throws(() => store.bindAccount(ana, "second", "P1"));
  assert.throws(() => store.bindAccount(ben, "qa", "P1"));
  store.bindAccount(ben, "qa", "P3");
  assert.equal(store.addTask(ben.id, checkTask({ goal: "check", account: "qa" })).phone, "P3");
  assert.throws(() => submit({ account: "other" }), { status: 404 });
  assert.throws(() => submit({ account: "qa", phone: "P3" }), { status: 404 });
  assert.throws(() => submit({ account: "qa", phone: "P2" }), { status: 409 });
  assert.throws(() => submit({ phone: "P1" }), { status: 409 });
  assert.throws(() => store.takePhone("P1"));
});

test("an alias pins the task through retries, pauses and recovery", (t) => {
  const { store, ana, submit } = setup(t);
  store.bindAccount(ana, "qa", "P1");
  const body = { id: "check-1", account: "qa" };
  const task = submit(body);
  assert.equal(task.phone, "P1");
  assert.equal(submit(body).id, task.id);
  assert.throws(() => submit({ id: body.id }), { status: 409 });
  assert.equal(store.start(task.id, "P2"), false);
  assert.equal(store.start(task.id, "P3"), false);
  assert.equal(store.start(task.id, "P1"), true);
  store.recover();
  assert.equal(store.start(task.id, "P2"), false);
  store.ask(ana.id, task.id, "pause");
  assert.throws(() => store.unbindAccount(ana, "qa"));
  store.ask(ana.id, task.id, "cancel");
  store.unbindAccount(ana, "qa");
  store.takePhone("P1");
});

test("a new binding excludes previously queued general tasks at claim time", (t) => {
  const { store, ana, submit } = setup(t);
  const general = submit({});
  store.bindAccount(ana, "qa", "P1");
  assert.equal(store.start(general.id, "P1"), false);
  assert.equal(store.get(general.id).serial, null);
  assert.equal(store.start(general.id, "P2"), true);
  assert.throws(() => store.bindAccount(ana, "other", "P2"));
});

test("operator CLI persists the binding across store opens", (t) => {
  const { folder, submit } = setup(t);
  const main = fileURLToPath(new URL("../src/main.mjs", import.meta.url));
  const cli = (...args) => execFileSync(process.execPath, [main, "account", ...args], {
    env: { PHONE_AGENT_DIR: folder }, encoding: "utf8",
  });
  cli("bind", "ana", "qa", "P1");
  assert.match(cli("list", "ana"), /qa.*P1/);
  assert.doesNotMatch(cli("list", "ben"), /qa/);
  cli("unbind", "ana", "qa");
  assert.equal(submit({ phone: "P1" }).phone, "P1");
});

test("a pre-binding store upgrades without losing existing queued jobs", (t) => {
  const { folder, submit } = setup(t);
  const task = submit({ phone: "P1" });
  const old = new DatabaseSync(join(folder, "tasks.db"));
  old.exec("DROP INDEX phones_by_account; ALTER TABLE phones DROP COLUMN account; ALTER TABLE tasks DROP COLUMN account;");
  old.close();
  const upgraded = openStore(folder);
  try {
    assert.equal(upgraded.get(task.id).account, null);
    assert.equal(upgraded.start(task.id, "P1"), true);
  } finally {
    upgraded.close();
  }
});
