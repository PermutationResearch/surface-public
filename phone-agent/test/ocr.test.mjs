import { test } from "node:test";
import assert from "node:assert/strict";
import { readSpots } from "../src/ocr.mjs";
import { step } from "../src/loop.mjs";
import { PNG, plan, scriptedModel } from "./fake.mjs";

const spot = (...at) => at.map((n) => `<|LOC_${n}|>`).join("");

test("PaddleOCR's corners become places on the picture", () => {
  // As the model wrote it for a picture of an inbox, 1170 by 2532.
  const answer = `Messages${spot(39, 70, 470, 70, 470, 107, 39, 107)}\n09:41${spot(869, 191, 956, 191, 956, 204, 869, 204)}\nno place\n\n</s>`;
  assert.deepEqual(readSpots(answer, { width: 1170, height: 2532 }), [
    { text: "Messages", x: 298, y: 224 },
    { text: "09:41", x: 1068, y: 500 },
    { text: "no place" },
  ]);
});

const bare = (over = {}) => {
  const acts = [];
  return {
    acts,
    context: {
      task: { goal: "Start the game" }, past: [], state: {}, serial: "P1", agent: "a", signal: new AbortController().signal, begin: () => true,
      surface: {
        look: async () => ({ look: 1, app: "org.game", width: 1080, height: 2400, screen: "" }),
        picture: async () => ({ png: PNG(), width: 1080, height: 2400 }),
        tree: async () => [],
        act: async (serial, agent, [act]) => (acts.push(act), { ok: true }),
      },
      ocr: async () => [{ text: "Play", x: 540, y: 1200 }],
      ...over,
    },
  };
};

test("a model that cannot see works a screen that lists nothing from its text", async () => {
  const model = { ...scriptedModel(plan("tap", { x: 540, y: 1200 })), vision: false };
  const { acts, context } = bare({ model });
  assert.equal((await step(context)).outcome, "done");
  assert.deepEqual(acts, [{ type: "tap", x: 540, y: 1200 }]);
  assert.match(model.asked[0].prompt, /"Play" at 540,1200/);
  assert.equal(model.asked[0].image, null);
});

test("a model that cannot see gets the text read off the picture at every step", async () => {
  const model = { ...scriptedModel(plan("back")), vision: false };
  let reads = 0;
  const { context } = bare({ model, ocr: async () => (reads++, [{ text: "14:00", x: 720, y: 1084 }]) });
  const lines = "1 button \"Book\" at 540,2000\n2 button \"Home\" at 100,100\n3 text \"Total\" at 100,1800\n4 text \"Cabin\" at 100,800";
  context.surface.look = async () => ({ look: 1, app: "org.cabin", width: 1080, height: 2400, screen: lines });
  await step(context);
  assert.equal(reads, 1);
  assert.match(model.asked[0].prompt, /"14:00" at 720,1084/);
  const seeing = bare({ model: scriptedModel(plan("back")), ocr: async () => (reads++, []) });
  seeing.context.surface.look = context.surface.look;
  await step(seeing.context);
  assert.equal(reads, 1, "a model that sees reads for itself");
  context.ocr = async () => { throw Error("down"); };
  assert.equal((await step(context)).outcome, "done", "the lines are enough when the reader is down");
});

test("a check for robots is seen in the picture's text too", async () => {
  const model = scriptedModel(plan("tap", { x: 1, y: 1 }));
  const { acts, context } = bare({ model, ocr: async () => [{ text: "I'm not a robot", x: 5, y: 5 }] });
  assert.equal((await step(context)).status, "needs_person");
  assert.equal(acts.length + model.asked.length, 0);
});

test("only a model that sees goes on when the reader is down", async () => {
  const ocr = async () => { throw Error("down"); };
  const seeing = bare({ model: scriptedModel(plan("back")), ocr });
  assert.equal((await step(seeing.context)).outcome, "done");
  const blind = bare({ model: { ...scriptedModel(plan("back")), vision: false }, ocr });
  await assert.rejects(step(blind.context), /down/);
});

test("a button that is only drawn is judged by the text under the finger", async () => {
  const { acts, context } = bare({ model: scriptedModel(plan("tap", { x: 560, y: 2040 })), ocr: async () => [{ text: "Book the cabin", x: 584, y: 2042 }, { text: "Total", x: 111, y: 1781 }] });
  const out = await step(context);
  assert.equal(out.proposal.name, 'tap "Book the cabin" at 560,2040');
  assert.equal(acts.length, 0);
});
