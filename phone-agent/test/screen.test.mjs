import { test } from "node:test";
import assert from "node:assert/strict";
import { forPerson, hitAt, isWeighty, readLines } from "../src/screen.mjs";

test("a look is read line by line, quotes and all", () => {
  const lines = readLines({ screen: "1 button \"Priya's \"best\" day\" at 540,300\n2 textbox \"code\" at 450,2300 focused\nnot a line" });
  assert.deepEqual(lines.map((l) => [l.n, l.role, l.name, l.x, l.y, l.focused]), [
    [1, "button", 'Priya\'s "best" day', 540, 300, false],
    [2, "textbox", "code", 450, 2300, true],
  ]);
});

test("buttons that cannot be taken back are weighty, rows that mention them are not", () => {
  for (const name of ["Send", "SEND MESSAGE", "Post", "Buy now", "Place order", "Delete", "Supprimer", "Réserver", "I agree", "Follow", "Like"]) assert.ok(isWeighty(name), name);
  for (const name of ["Settings", "Next", "Sender", "Postbox", "", "Priya: please send me the papers before Monday"]) assert.ok(!isWeighty(name), name);
});

test("passwords and checks for robots are for a person, talk about them is not", () => {
  assert.match(forPerson([], [{ password: true }]), /password/);
  for (const label of ["I'm not a robot", "I am not a robot", "Verify you are human", "reCAPTCHA", "Enter the 6-digit code", "Enter verification code", "Two-factor authentication", "Unusual activity detected", "Your account has been suspended"])
    assert.ok(forPerson([label], []), label);
  for (const label of ["Ana: the captcha on their site is awful", "Robot vacuum", "Enter promo code", "Account"]) assert.equal(forPerson([label], []), null, label);
});

test("a point is named by the smallest button under it", () => {
  const layer = (name, w, h, clickable) => ({ name, role: "button", label: name, clickable, frame: { x: 0, y: 0, w, h } });
  const layers = [layer("whole page", 1000, 1000, true), layer("Pay", 100, 100, true), layer("icon", 20, 20, false)];
  assert.equal(hitAt(layers, 10, 10).name, "Pay");
  assert.equal(hitAt(layers, 500, 500).name, "whole page");
  assert.equal(hitAt(layers, 5000, 10).name, "");
});
