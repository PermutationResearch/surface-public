// The phone wall in a browser, with pretend phones. Run with Playwright available.
// A touch must reach only the phone whose screen is shown.
const { chromium } = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const pages = path.resolve(__dirname, "../social-vision/public");
const base = "http://wall.test";
const kinds = { ".html": "text/html", ".mjs": "text/javascript", ".css": "text/css" };
const picture = (color) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="400"><rect width="200" height="400" fill="${color}"/></svg>`;

(async () => {
  const browser = await chromium.launch({ channel: process.env.CHROME_CHANNEL });
  try {
    const page = await browser.newPage({ viewport: { width: 1200, height: 900 } });
    page.setDefaultTimeout(10000);
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    const acts = [];
    // Screens that are asked for while their phone is held come when it is let go.
    const held = { A: [], B: [] };
    const slow = new Set();
    const letGo = (serial) => {
      slow.delete(serial);
      for (const send of held[serial].splice(0)) send();
    };
    await page.route("**/*", async (route) => {
      const { pathname } = new URL(route.request().url());
      if (pathname === "/phones/list") {
        const phones = ["A", "B"].map((serial) => ({ serial, state: "device", model: serial }));
        return route.fulfill({ json: { adb: true, phones } });
      }
      const [, serial, what] = /^\/phones\/([AB])\/(.+)$/.exec(pathname) ?? [];
      if (what === "act") {
        acts.push([serial, route.request().postDataJSON()]);
        return route.fulfill({ json: {} });
      }
      if (what === "screen.png") {
        if (slow.has(serial)) await new Promise((send) => held[serial].push(send));
        return route.fulfill({ contentType: "image/svg+xml", headers: { "Cache-Control": "no-store" }, body: picture(serial === "A" ? "red" : "blue") });
      }
      const file = path.join(pages, pathname === "/phones" ? "phones.html" : path.basename(pathname));
      if (!fs.existsSync(file)) return route.fulfill({ status: 404, body: "" });
      return route.fulfill({ contentType: kinds[path.extname(file)], body: fs.readFileSync(file) });
    });

    await page.goto(base + "/phones");
    const shown = () => page.waitForFunction(() => document.getElementById("live").naturalWidth === 200);
    const touch = async () => {
      for (const kind of ["pointerdown", "pointerup"])
        await page.locator("#live").dispatchEvent(kind, { clientX: 1, clientY: 1, pointerId: 1 });
      // Time for the touch to reach a phone, if it does.
      await page.waitForTimeout(300);
    };
    await page.evaluate(() => (document.getElementById("live").setPointerCapture = () => {}));

    await page.click('[data-serial="A"]');
    await shown();
    await touch();
    assert.deepEqual(acts.map(([serial]) => serial), ["A"], "the shown phone is touched");

    // A's next screen is on its way when B is chosen, and B's takes a while.
    slow.add("A").add("B");
    while (!held.A.length) await page.waitForTimeout(50);
    await page.click('[data-serial="B"]');
    await touch();
    letGo("A");
    await page.waitForTimeout(300);
    await touch();
    assert.equal(acts.length, 1, "A's screen is not touched as if it were B's");

    letGo("B");
    await shown();
    await touch();
    assert.deepEqual(acts.map(([serial]) => serial), ["A", "B"]);
    assert.deepEqual(errors, []);
    console.log("PASS");
  } finally {
    await browser.close();
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
