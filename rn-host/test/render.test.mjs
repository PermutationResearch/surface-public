import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { loadScreen, specFor } from "../src/render.mjs";

const example = fileURLToPath(new URL("../examples/Tickets.jsx", import.meta.url));

test("an unmodified RN screen lowers to a Surface spec", async () => {
  const [name, Component] = await loadScreen(example);
  assert.equal(name, "Tickets");
  const { app, droppedStyles, missing } = specFor(name, Component);

  assert.equal(app.entry, "home");
  const body = app.screens.home.body;
  assert.equal(body.type, "View");

  // useState(3) ran: the heading reflects the initial count.
  const heading = body.children[0];
  assert.equal(heading.type, "Text");
  assert.equal(heading.text, "Tickets (3)");

  // FlatList mapped three items through the shim into a ScrollView.
  const list = body.children[1];
  assert.equal(list.type, "ScrollView");
  assert.equal(list.children.length, 3);
  assert.equal(list.children[0].children[0].text, "Lobby leak");
  assert.equal(list.children[0].style.flexDirection, "row");

  // The Button carries its RN `title` as text.
  assert.equal(body.children[2].type, "Button");
  assert.equal(body.children[2].text, "New request");

  // This screen uses only supported styles and defined APIs.
  assert.deepEqual(droppedStyles, []);
  assert.deepEqual(missing, []);
});

test("side padding and alignSelf reach the spec, percent padding is reported", async () => {
  const [name, Component] = await loadScreen(
    fileURLToPath(new URL("./fixtures/Padding.jsx", import.meta.url)),
  );
  const { app, droppedStyles } = specFor(name, Component);
  const body = app.screens.home.body;
  assert.deepEqual(body.style, { paddingHorizontal: 16, paddingTop: 8 });
  assert.deepEqual(body.children[0].style, { alignSelf: "flex-end", paddingLeft: 4, opacity: 0.5 });
  assert.deepEqual(droppedStyles.sort(), ["paddingBottom"]);
});

test("an unknown component is reported and rendered as a stub", async () => {
  const [name, Component] = await loadScreen(
    fileURLToPath(new URL("../examples/Unknown.jsx", import.meta.url)),
  );
  const { app, missing } = specFor(name, Component);
  assert.ok(missing.includes("LinearGradient"), `missing: ${missing}`);
  const kinds = JSON.stringify(app.screens.home.body);
  assert.ok(kinds.includes("LinearGradient"), "the unknown tag reaches the spec");
});

test("an iPhone's screen gets an iPhone's own controls and room", async () => {
  const path = fileURLToPath(new URL("../examples/feed/Account.jsx", import.meta.url));
  const body = specFor(...(await loadScreen(path, { os: "ios" }))).app.screens.home.body;
  assert.equal(body.type, "View");
  assert.deepEqual([body.style.paddingTop, body.style.paddingBottom], [47, 34]);
  const bare = body.children.find((child) => child.text?.startsWith("This line"));
  assert.deepEqual(bare.style, { color: "#000000", fontSize: 14 });
  const labels = JSON.stringify(body).match(/"label":"[^"]*"/g);
  assert.ok(labels.includes('"label":"Email me, on"') && labels.includes('"label":"Quiet hours, off"'), labels);
});
