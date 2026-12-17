// React Native behaviours a live session has to keep.
import { test } from "node:test";
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { loadScreen, specFor } from "../src/render.mjs";
import { Session } from "../src/session.mjs";

const fixture = (name) => fileURLToPath(new URL(`fixtures/${name}.jsx`, import.meta.url));
const open = async (name) => new Session(...(await loadScreen(fixture(name))));
const children = (session) => session.spec().app.screens.home.body.children;
const texts = (nodes) => nodes.map((node) => node.text);
const pressLabel = (session, label) => session.press(session.resolve(label));

test("reordering a keyed list moves its rows without duplicating them", async () => {
  const session = await open("Reorder");
  pressLabel(session, "Reverse");
  assert.deepEqual(texts(children(session)[0].children), ["c", "b", "a"]);
  pressLabel(session, "Rotate");
  assert.deepEqual(texts(children(session)[0].children), ["b", "a", "c"]);
});

test("state set by an effect or a timer reaches the next spec", async (t) => {
  const session = await open("Effects");
  t.after(() => session.close?.());
  assert.equal(children(session)[0].text, "loaded", "the mount effect has run");
  await sleep(60);
  assert.equal(children(session)[1].text, "fired", "the timer's update is visible");
});

test("closing a session unmounts the screen", async () => {
  const session = await open("Effects");
  children(session);
  assert.equal(globalThis.effectsMounted, true);
  session.close();
  assert.equal(globalThis.effectsMounted, false, "the effect cleanup ran");
});

test("a disabled button refuses a press", async () => {
  const session = await open("Controls");
  assert.throws(() => pressLabel(session, "Delete"), /disabled/);
  assert.equal(children(session)[0].text, "none");
});

test("a read-only field refuses typing", async () => {
  const session = await open("Controls");
  assert.throws(() => session.type(session.resolve("locked", true), "x"), /disabled/);
});

test("a pressable is found by its visible text and by its own testID", async () => {
  for (const target of ["Save", "save-button"]) {
    const session = await open("Controls");
    pressLabel(session, target);
    assert.equal(children(session)[0].text, "saved", target);
  }
});

test("a field sends Surface its value and a name of its own", async () => {
  const session = await open("Controls");
  session.type(session.resolve("name", true), "Grace");
  const fields = children(session).filter((node) => node.type === "TextInput");
  assert.deepEqual(texts(fields), ["Grace", "fixed", "draft"]);
  assert.equal(new Set(fields.map((field) => field.name)).size, 3, "names are distinct");
  assert.ok(fields.every((field) => field.name), "names are not empty");
});

test("nested style arrays are flattened", async () => {
  const session = await open("Controls");
  assert.deepEqual(children(session)[0].style, { color: "#111111", fontSize: 20, flexGrow: 1 });
  assert.deepEqual(session.spec().droppedStyles, []);
});

test("a screen can import its own local files", async () => {
  assert.deepEqual(texts(children(await open("MultiFile"))), ["Hello Ada", "footer"]);
});

test("a file that registers no screen is an error, not the previous screen", async () => {
  await loadScreen(fixture("Controls"));
  await assert.rejects(loadScreen(fixture("NoRegister")), /registerComponent/);
});

test("screens loaded at the same time each get their own component", async () => {
  const names = ["Reorder", "Controls", "Effects", "MultiFile"];
  const loaded = await Promise.all(names.map((name) => loadScreen(fixture(name))));
  assert.deepEqual(loaded.map(([name]) => name), names);
});

test("corner, border and text styles reach Surface instead of being dropped", async () => {
  const { app, droppedStyles } = specFor(...(await loadScreen(fixture("Styled"))));
  const [ring, name] = app.screens.home.body.children;
  assert.deepEqual(droppedStyles, []);
  assert.deepEqual(
    [ring.style.borderRadius, ring.style.borderWidth, ring.style.borderColor],
    [30, 2, "#d6249f"],
  );
  assert.equal(ring.style.overflow, "hidden");
  assert.deepEqual([name.style.fontWeight, name.style.textAlign], ["600", "center"]);
});

test("an imported or required picture file reaches Surface as its path", async () => {
  const session = await open("Pictures");
  const file = fileURLToPath(new URL("fixtures/parts/dot.png", import.meta.url));
  assert.deepEqual(
    children(session).map((image) => image.src),
    [file, file, "https://example.org/a.jpg"],
  );
});
