import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { loadScreen } from "../src/render.mjs";
import { Session } from "../src/session.mjs";

const example = (name) => fileURLToPath(new URL(`../examples/${name}`, import.meta.url));

const heading = (spec) => spec.app.screens.home.body.children[0].text;

test("pressing a button runs onPress, re-renders, and the spec updates", async () => {
  const [name, Component] = await loadScreen(example("Tickets.jsx"));
  const session = new Session(name, Component);

  assert.equal(heading(session.spec()), "Tickets (3)");
  const button = session.spec().interactive.find((e) => e.label === "New request");
  assert.ok(button, "the button is listed as interactive");

  assert.equal(heading(session.press(button.id)), "Tickets (4)");
  // Press again via label resolution; the handler closed over the new count.
  assert.equal(heading(session.press(session.resolve("New request"))), "Tickets (5)");
});

test("typing into a field runs onChangeText and the echo updates", async () => {
  const [name, Component] = await loadScreen(example("Search.jsx"));
  const session = new Session(name, Component);

  const echo = (spec) => spec.app.screens.home.body.children[1].text;
  assert.equal(echo(session.spec()), "No filter");

  const field = session.spec().interactive.find((e) => e.field);
  assert.ok(field, "the text input is listed as a field");
  const after = session.type(field.id, "leak");
  assert.equal(echo(after), "Filter: leak");
  // The field's own value prop reflects the typed text.
  assert.equal(after.app.screens.home.body.children[0].text, "leak");
});

test("a stable element keeps its id across re-renders", async () => {
  const [name, Component] = await loadScreen(example("Tickets.jsx"));
  const session = new Session(name, Component);
  const before = session.spec().interactive.find((e) => e.label === "New request").id;
  session.press(before);
  const after = session.spec().interactive.find((e) => e.label === "New request").id;
  assert.equal(after, before, "the button's id is stable so events keep landing");
});

test("liking a post in the feed fills its heart and adds one like", async () => {
  const [name, Component] = await loadScreen(example("feed/Feed.jsx"));
  const session = new Session(name, Component);
  const seen = () => JSON.stringify(session.spec().app);
  assert.deepEqual(session.spec().droppedStyles, [], "the feed uses only styles Surface draws");
  assert.match(seen(), /"1,204 likes"/);
  assert.equal(seen().split("heart-red.png").length - 1, 0, "no post starts liked");

  session.press(session.resolve("Like"));
  assert.match(seen(), /"1,205 likes"/);
  assert.equal(seen().split("heart-red.png").length - 1, 1, "one heart is filled");
  session.press(session.resolve("Unlike"));
  assert.match(seen(), /"1,204 likes"/);
});

test("pressing a switch turns it over and says so", async () => {
  const path = fileURLToPath(new URL("../examples/feed/Account.jsx", import.meta.url));
  const session = new Session(...(await loadScreen(path, { os: "ios" })));
  const quiet = () => session.spec().interactive.find((e) => e.label === "Quiet hours");
  assert.equal(quiet().value, false);
  session.press(session.resolve("Quiet hours"));
  assert.equal(quiet().value, true);
  session.close();
});
