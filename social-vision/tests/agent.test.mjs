import { test } from "node:test";
import assert from "node:assert/strict";
import { validate, promptFor } from "../agent.mjs";
const frame = "data:image/jpeg;base64,/9j/";
const base = {
  platform: "Instagram",
  mode: "original",
  brief: "",
  frames: [frame],
};
test("rejects excessive, empty or invalid media and unknown channels", () => {
  for (const frames of [
    [],
    [frame, frame, frame, frame],
    ["https://example.com"],
    [123],
  ])
    assert.throws(() => validate({ ...base, frames }));
  for (const platform of ["unknown", "toString"])
    assert.throws(() => validate({ ...base, platform }));
  assert.equal(validate(base).length, 1);
});
test("each platform gets its own task and evidence stays outside system instructions", () => {
  const seen = new Set();
  for (const platform of ["Instagram", "TikTok", "YouTube", "X"]) {
    const p = promptFor({ ...base, platform }, [
      { text: ["untrusted caption"], labels: ["outdoors"] },
    ]);
    assert.ok(!p.system.includes("untrusted caption"));
    assert.match(p.prompt, /untrusted caption/);
    seen.add(p.prompt.split("\n")[1]);
  }
  assert.equal(seen.size, 4);
});

import { limitDraft } from "../agent.mjs";
test("X posts and replies have a local length bound even when Qwen ignores the brief", () => {
  const long = "Water on the path. " + "🐋".repeat(300);
  assert.equal(limitDraft(long, "X", "original"), "Water on the path.");
  assert.ok(limitDraft("🐋".repeat(300), "X", "reply").length <= 260);
  assert.equal(limitDraft(long, "X", "review"), long);
  assert.equal(limitDraft(long, "YouTube", "original"), long);
});
