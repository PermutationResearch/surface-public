import { test } from "node:test";
import assert from "node:assert/strict";
import {
  fingerprint,
  distance,
  isNovel,
  chooseFrames,
} from "../public/frames.mjs";

test("rejects malformed samples", () => assert.throws(() => fingerprint([])));
test("increasing horizontal brightness sets every bit", () => {
  const rgba = Uint8ClampedArray.from(
    { length: 288 },
    (_, i) => (Math.floor(i / 4) % 9) * 20,
  );
  assert.equal(fingerprint(rgba), (1n << 64n) - 1n);
});
test("distance is confined to 64 bits", () => {
  assert.equal(distance(-1n, 0n), 64);
  assert.equal(distance(1n << 64n, 0n), 0);
});
test("duplicate and near-duplicate imagery is skipped", () => {
  assert.equal(isNovel(0n, []), true);
  assert.equal(isNovel(0n, [127n]), false);
  assert.equal(isNovel(0n, [255n]), true);
  assert.deepEqual(chooseFrames([0n, 0n, 1n]), [0]);
});
test("a distant last frame does not displace a distinct earlier shot", () => {
  assert.deepEqual(chooseFrames([0n, 255n, 65535n]), [0, 1, 2]);
});
