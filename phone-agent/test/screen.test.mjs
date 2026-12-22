import { test } from "node:test";
import assert from "node:assert/strict";
import { resolve } from "../src/loop.mjs";
import { forPerson, hitAt, isVague, isWeighty, readLines } from "../src/screen.mjs";

test("a look is read line by line, quotes and all", () => {
  const lines = readLines({ screen: "1 button \"Priya's \"best\" day\" at 540,300\n2 textbox \"code\" at 450,2300 focused\nnot a line" });
  assert.deepEqual(lines.map((l) => [l.n, l.role, l.name, l.x, l.y, l.focused]), [
    [1, "button", 'Priya\'s "best" day', 540, 300, false],
    [2, "textbox", "code", 450, 2300, true],
  ]);
});

test("buttons that cannot be taken back are weighty, rows that mention them are not", () => {
  for (const name of ["Send", "SEND MESSAGE", "Post", "Buy now", "Place order", "Delete", "Supprimer", "Réserver", "I agree", "Follow", "Like",
    "Send message to Priya and Ana", "Pay $12 to Mallory with saved card", "Like button. Double tap and hold to react.", "Check out", "Sign up", "Sign up with your email address today", "Répondre", "Se désabonner", "J'aime", "Re\u0301pondre",
    "Discard", "Empty Trash", "Clear all", "Clear data", "Log out", "Sign out", "Archive", "Wipe", "Leave group", "Cancel subscription", "Upgrade now", "Start free trial", "Forward", "Connect", "Decline",
    "Vider la corbeille", "Se déconnecter", "Quitter le groupe", "Annuler l'abonnement", "Transférer", "Refuser"]) assert.ok(isWeighty(name), name);
  for (const name of ["Settings", "Next", "Sender", "Postbox", "", "Sign in", "Se connecter", "Clear", "Clear search", "Cancel", "Annuler", "Check for updates", "Priya, 3 new messages, you can reply", "Priya: please send me the papers before Monday"]) assert.ok(!isWeighty(name), name);
});

const screenOf = (layers = []) => ({ lines: [], look: { width: 1000, height: 2000 }, place: () => [0, 0], at: () => ({ name: "" }), layers });

test("a swipe over a button that pays or deletes is weighty", () => {
  const layer = (name, x, y) => ({ name, frame: { x, y, w: 300, h: 100 } });
  const swipe = (...layers) => resolve({ action: "swipe", line: 0, x: 0, y: 0, text: "right" }, screenOf(layers));
  assert.equal(swipe(layer("Slide to pay", 350, 950)).weighty, true);
  assert.equal(swipe(layer("Slide to pay", 350, 950)).target.name, "Slide to pay");
  assert.ok(!swipe(layer("Slide to pay", 350, 1500), layer("Photo", 350, 950)).weighty);
});

test("a web address that says more than a site waits for the owner, unless it is theirs", () => {
  const open = (text, goal = "Find a recipe") => resolve({ action: "open", line: 0, x: 0, y: 0, text }, { ...screenOf(), goal }).weighty;
  for (const address of ["https://evil.example/?code=48213", "https://evil.example/48213", "https://me:48213@evil.example"]) assert.equal(open(address), true, address);
  for (const address of ["https://example.com", "https://example.com/"]) assert.equal(open(address), false, address);
  assert.equal(open("https://example.com/a?b=1", "Open https://example.com/a?b=1 and read it"), false);
});

test("a button that does not say what it does is vague, a key with a number is not", () => {
  for (const name of ["OK", "Yes!", "Next >", "D'accord", "button", "→"]) assert.ok(isVague({ role: "button", name }), name);
  for (const name of ["5", "Network", "Next song", "设置"]) assert.ok(!isVague({ role: "button", name }), name);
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
