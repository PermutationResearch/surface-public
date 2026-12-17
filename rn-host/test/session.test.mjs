import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

// The thread in Reply.jsx, with the keyboard up for the field it opens with.
const reply = async (os = "ios") => new Session(...(await loadScreen(example("feed/Reply.jsx"), { os })));
const labels = (spec) => spec.interactive.map((e) => e.label);

test("with the keyboard up, a press in a list only hides it, and one beside it works", async () => {
  const session = await reply();
  assert.deepEqual(session.spec().keyboard, { y: 509, h: 335, return: "done" });
  assert.ok(session.spec().interactive.find((e) => e.field).focused);

  assert.ok(labels(session.press(session.resolve("Send 0"))).includes("Send 1"));
  assert.notEqual(session.spec().keyboard, null);

  const hid = session.press(session.resolve("Liked 0 times"));
  assert.equal(hid.keyboard, null);
  assert.match(hid.note, /Press again/);
  const liked = session.press(session.resolve("Liked 0 times"));
  assert.ok(labels(liked).includes("Liked 1 times"));
  assert.equal(liked.note, null);
  session.close();
});

test("typing takes the focus and return gives it up, keeping the text", async () => {
  const session = await reply();
  session.press(session.resolve("Liked 0 times"));
  const field = session.spec().interactive.find((e) => e.field).id;
  const typed = session.type(field, "Hello");
  assert.equal(typed.app.focus, field);
  assert.equal(typed.keyboard.h, 335);
  const after = session.pressReturn();
  assert.equal(after.keyboard, null);
  assert.match(JSON.stringify(after.app), /"text":"Hello"/);
  assert.throws(() => session.pressReturn(), /no field has the focus/);
  session.close();
});

test("only an iPhone has the keyboard", async () => {
  const session = await reply("android");
  const spec = session.spec();
  assert.equal(spec.keyboard, null);
  assert.ok(labels(session.press(session.resolve("Liked 0 times"))).includes("Liked 1 times"));
  session.close();
});

test("a screen hears of the keyboard, and can move the focus and put it away", async (t) => {
  const folder = mkdtempSync(join(tmpdir(), "surface-rn-"));
  t.after(() => rmSync(folder, { recursive: true }));
  const path = join(folder, "Keys.jsx");
  writeFileSync(path, `import { useEffect, useRef, useState } from "react";
import { AppRegistry, Button, Keyboard, Text, TextInput, View } from "react-native";
function Keys() {
  const [seen, setSeen] = useState([]);
  const [there, setThere] = useState(true);
  const code = useRef(null);
  const note = (what) => setSeen((all) => [...all, what]);
  useEffect(() => {
    const all = ["keyboardWillShow", "keyboardDidHide"].map((name) =>
      Keyboard.addListener(name, (event) => note(name + " " + event.endCoordinates.screenY)));
    return () => all.forEach((one) => one.remove());
  }, []);
  return (
    <View>
      <TextInput testID="name" onFocus={() => note("in")} onBlur={() => note("out")} onChangeText={() => {}}
        onSubmitEditing={({ nativeEvent }) => { note("sent " + nativeEvent.text); code.current.focus(); }} />
      {there && <TextInput testID="code" ref={code} keyboardType="number-pad" onChangeText={() => {}} />}
      <Button title="Done" onPress={() => Keyboard.dismiss()} />
      <Button title="Remove" onPress={() => setThere(false)} />
      <Text testID="seen">{seen.join(", ")}</Text>
    </View>
  );
}
AppRegistry.registerComponent("Keys", () => Keys);`);
  const session = new Session(...(await loadScreen(path, { os: "ios" })));
  const name = () => session.spec().interactive[0].id;
  const seen = (spec) => spec.app.screens.home.body.children.at(-1).text;

  session.type(name(), "Ana");
  const moved = session.pressReturn();
  assert.deepEqual(moved.keyboard, { y: 536, h: 308, return: "none" });
  assert.throws(() => session.pressReturn(), /no return key/);
  const done = session.press(session.resolve("Done"));
  assert.equal(done.keyboard, null);
  assert.equal(
    seen(done),
    "in, keyboardWillShow 509, sent Ana, out, keyboardWillShow 536, keyboardDidHide 844",
  );
  // A field that goes away while it has the focus takes the keyboard with it.
  session.press(session.spec().interactive[1].id);
  assert.equal(session.press(session.resolve("Remove")).keyboard, null);
  assert.equal(session.spec().keyboard, null);
  session.close();
});
