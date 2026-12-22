import { test } from "node:test";
import assert from "node:assert/strict";
import { renew } from "../src/loop.mjs";

const see = (screen, more = {}) => ({ look: { app: "bank", look: 9, screen, ...more.look }, read: more.read ?? [], layers: (more.labels ?? []).map((label) => ({ label })) });
const PAY = '1 text "Total $10" at 540,50\n2 checkbox "Every month" at 540,150\n3 button "Pay now" at 540,250';
const agreed = (more = {}) => ({ act: { type: "tap", n: 3, look: 1 }, app: "bank", target: { role: "button", name: "Pay now" }, screen: PAY, read: [], labels: [], ...more });

test("a yes holds while the screen says the same", () => {
  assert.deepEqual(renew(agreed(), see(PAY)), { type: "tap", n: 3, look: 9 });
  assert.ok(renew(agreed(), see(PAY.replaceAll(/,(\d+)/g, ",9$1"))), "moved, as when the keyboard closes");
});

test("a yes is dropped when anything the owner read is different", () => {
  for (const [from, to] of [["$10", "$1000"], ['"Every month" at 540,150', '"Every month" at 540,150 on'], ["2 checkbox", '2 text "To Mallory" at 1,1\n4 checkbox']])
    assert.equal(renew(agreed(), see(PAY.replace(from, to))), null, to);
  assert.equal(renew(agreed(), see(PAY, { look: { app: "shop" } })), null);
});

test("so is a yes when the change is in text that the short lines leave out", () => {
  // A line is cut at 48 characters, and a field's line does not say what it holds.
  const yes = agreed({ labels: ["Message", "See you at four"] });
  assert.ok(renew(yes, see(PAY, { labels: ["Message", "See you at four"] })));
  assert.equal(renew(yes, see(PAY, { labels: ["Message", "Send me the money"] })), null);
});

test("so is a yes for a place on a picture whose text is different", () => {
  const yes = agreed({ act: { type: "tap", x: 5, y: 5 }, screen: "", read: ["Total $10", "Pay"] });
  assert.ok(renew(yes, see("", { read: [{ text: "Total $10" }, { text: "Pay" }] })));
  const clock = (time) => [{ text: time }, { text: "Total $10" }, { text: "Pay" }];
  assert.ok(renew({ ...yes, read: ["10:41", ...yes.read] }, see("", { read: clock("10:42") })), "the phone's clock went on");
  assert.equal(renew(yes, see("", { read: [{ text: "Total $1000" }, { text: "Pay" }] })), null);
});
