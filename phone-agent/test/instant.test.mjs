import { test } from "node:test";
import assert from "node:assert/strict";
import { instant, step } from "../src/loop.mjs";
import { pretendPhones, scriptedModel, plan } from "./fake.mjs";

test("plain commands are known without a model, and nothing else is", () => {
  assert.deepEqual(instant("Go home."), { action: "home", text: "" });
  assert.deepEqual(instant("back"), { action: "back", text: "" });
  assert.deepEqual(instant("Scroll down"), { action: "scroll", text: "down" });
  assert.deepEqual(instant("Open Settings"), { action: "open", text: "com.android.settings" });
  assert.deepEqual(instant("Open Settings", "ios"), { action: "open", text: "com.apple.Preferences" });
  assert.deepEqual(instant("open safari", "ios"), { action: "open", text: "com.apple.mobilesafari" });
  assert.deepEqual(instant("open com.example.app"), { action: "open", text: "com.example.app" });
  assert.deepEqual(instant("Open https://example.com"), { action: "open", text: "https://example.com" });
  for (const goal of ["Open my bank and pay Ana", "Go home and call mom", "open the thing", "Send a message"]) assert.equal(instant(goal), null, goal);
});

test("an instant command is made and reported without asking the model", async (t) => {
  const phones = await pretendPhones();
  t.after(() => phones.close());
  await phones.surface.claim("P1", "a", 60);
  const model = scriptedModel(plan("back"));
  const context = { task: { goal: "Go home" }, past: [], state: {}, surface: phones.surface, model, serial: "P1", agent: "a", signal: new AbortController().signal, begin: () => true };
  phones.phones.get("P1").screen = "chat";
  const first = await step(context);
  assert.deepEqual([first.text, first.outcome], ["go home", "done"]);
  assert.equal(phones.phones.get("P1").screen, "home");
  const second = await step({ ...context, state: first.state, past: [{ text: first.text, outcome: first.outcome }] });
  assert.deepEqual([second.status, second.result], ["done", "Done: go home."]);
  assert.equal(model.asked.length, 0);
});

test("a password screen still stops an instant command", async (t) => {
  const phones = await pretendPhones();
  t.after(() => phones.close());
  await phones.surface.claim("P1", "a", 60);
  phones.phones.get("P1").screen = "login";
  const out = await step({ task: { goal: "Go back" }, past: [], state: {}, surface: phones.surface, model: scriptedModel(plan("back")), serial: "P1", agent: "a", signal: new AbortController().signal, begin: () => true });
  assert.equal(out.status, "needs_person");
  assert.equal(phones.phones.get("P1").acts.length, 0);
});
