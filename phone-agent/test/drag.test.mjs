import { test } from "node:test";
import assert from "node:assert/strict";
import { renew, resolve } from "../src/loop.mjs";
import { plan } from "./fake.mjs";

const layer = (role, name, x, y, w, h, clickable = true) => ({ role, name, label: name, clickable, frame: { x, y, w, h } });

// Moves on a screen with a volume slider, a list, and a way to pay.
const LAYERS = [
  layer("slider", "Volume", 100, 200, 800, 100),
  layer("listitem", "Milk", 0, 400, 1000, 100),
  layer("listitem", "Buy bread", 0, 500, 1000, 100),
  layer("listitem", "Eggs", 0, 600, 1000, 100),
  layer("button", "arrow", 50, 900, 100, 100),
  layer("text", "Slide to pay", 400, 900, 200, 100, false),
  layer("button", "Delete", 400, 1200, 200, 100),
  layer("text", "Photo", 0, 1400, 1000, 200, false),
];
const lines = LAYERS.map(({ role, name, frame: f }, i) => ({ n: i + 1, role, name, x: f.x + f.w / 2, y: f.y + f.h / 2 }));
const drag = (more, action = "drag", look = {}) =>
  resolve(plan(action, more), {
    lines, layers: LAYERS, look: { look: 5, width: 1000, height: 2000, ...look }, place: (x, y) => [x * 2, y * 2],
    at: (x, y) => LAYERS.find(({ frame: f }) => x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h) ?? { name: "", role: "" },
  });

test("a drag ends on a line, at a place on the picture, or part of the way along a slider", () => {
  assert.deepEqual(drag({ line: 1, text: "75%" }), {
    act: { type: "swipe", from: [500, 250], to: [700, 250], ms: 800 }, name: 'drag "Volume" to 75%', weighty: false, target: lines[0],
  });
  assert.deepEqual(drag({ line: 1, text: "100%" }).act.to, [899, 250], "still on the slider");
  assert.deepEqual(drag({ line: 1, text: "line 2" }).act.to, [500, 450]);
  // Places are the picture's, which can be smaller than the phone.
  assert.deepEqual(drag({ x: 450, y: 750, text: "50,750" }).act, { type: "swipe", from: [900, 1500], to: [100, 1500], ms: 800 });
});

test("only an item that is picked up is held first", () => {
  const move = drag({ line: 2, text: "line 4" }, "hold_drag");
  assert.deepEqual(move.act, { type: "swipe", from: [500, 450], to: [500, 650], ms: 800, hold: true });
  assert.equal(move.name, 'hold and drag "Milk" to "Eggs"');
  assert.throws(() => drag({ line: 2, text: "line 4" }, "hold_drag", { platform: "ios" }), /iPhone/);
});

test("a drag that cannot be made is refused in plain words", () => {
  for (const [more, why] of [
    [{ text: "line 2" }, /start from/],
    [{ line: 1, text: "" }, /needs its end/],
    [{ line: 1, text: "right" }, /needs its end/],
    [{ line: 1, text: "101%" }, /needs its end/],
    [{ line: 1, text: "line 99" }, /no line 99/],
    [{ x: 10, y: 10, text: "50%" }, /width is known/],
    [{ line: 1, text: "900,10" }, /outside the screen/],
  ])
    assert.throws(() => drag(more), why, JSON.stringify(more));
});

test("a drag that pays or deletes is for the owner to agree to", () => {
  // The words are neither where the arrow starts nor where it ends.
  const pay = drag({ line: 5, text: "450,475" });
  assert.equal(pay.weighty, true);
  assert.equal(pay.target.name, "Slide to pay");
  assert.equal(drag({ line: 2, text: "line 7" }, "hold_drag").weighty, true, "dropped on Delete");
  // An item only passes over the one that says to buy.
  assert.equal(drag({ line: 2, text: "line 4" }, "hold_drag").weighty, false);
});

test("a yes to a drag is dropped when the screen has moved", () => {
  const screen = '1 button "Slide to pay" at 500,950';
  const yes = { act: { type: "swipe", from: [100, 950], to: [900, 950], ms: 800 }, app: "bank", screen, read: [], labels: [] };
  const now = (screen) => ({ look: { app: "bank", look: 9, screen }, read: [], layers: [] });
  assert.deepEqual(renew(yes, now(screen)), yes.act);
  assert.equal(renew(yes, now(screen.replace("950", "700"))), null);
});
