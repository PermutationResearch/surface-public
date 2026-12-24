// The page of `surface agent serve`, in Chromium. A small server answers in place
// of the agent, so no phone and no model is used. Run with Playwright installed.
const { chromium } = require("playwright");
const { createServer } = require("node:http");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const assert = require("node:assert/strict");

const PAGE = readFileSync(join(__dirname, "../crates/surface-agent/src/commander.html"));
const HOLD = 1200; // as in the page

async function test() {
  let answers = [], refuse = false, status = "waiting", asked = 1;
  const task = () => ({ task: "t1", phone: "Shop_1", status, updated: 1, tokens: { input: 1, output: 1 },
    approval: status === "waiting" ? { id: "a" + asked, step: "Pay $40", app: "Shop", near: [], typed: [] } : undefined });
  const order = () => ({ order: "o1", goal: "Buy it", tasks: [task()] });
  const server = createServer((request, reply) => {
    const send = (code, body) => { reply.writeHead(code, { "content-type": "application/json" }); reply.end(JSON.stringify(body)); };
    if (request.url === "/") { reply.writeHead(200, { "content-type": "text/html" }); return reply.end(PAGE); }
    if (request.url === "/v1/phones") return send(200, { phones: [{ id: "Shop_1", on: true }], at_once: 1 });
    if (request.url === "/v1/orders") return send(200, { orders: [{ order: "o1" }] });
    if (request.url === "/v1/orders/o1") return send(200, order());
    if (request.url.includes("/approvals/")) {
      let body = "";
      return request.on("data", (part) => { body += part; }).on("end", () => {
        answers.push([request.url, JSON.parse(body).approve, request.headers.authorization]);
        if (refuse) return send(503, { error: "try later" });
        status = "running"; send(200, task());
      });
    }
    send(404, { error: "no " + request.url });
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const browser = await chromium.launch({ args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"] });
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.setDefaultTimeout(6000);
    const button = page.locator("button.hold"), sleep = (ms) => page.waitForTimeout(ms);
    const held = () => button.evaluate((it) => Number(it.style.getPropertyValue("--held")));
    // Without waiting for the page to look by itself, which a hold can outrun.
    const shown = async () => {
      await page.evaluate(() => window.eval("refresh()"));
      assert.equal(await page.evaluate(() => window.eval("asked")), "a" + asked);
    };
    // Each case starts with a new question.
    const ask = async () => {
      answers = []; status = "waiting"; asked += 1;
      await shown();
    };
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    await page.fill("#tasks", "tasks-key"); await page.fill("#approve", "approve-key");
    await page.click("#enter button");
    await button.waitFor();

    // Nothing short of a full hold agrees.
    await ask();
    await button.click();
    await button.dblclick();
    await sleep(EMPTY_AFTER);
    assert.deepEqual([answers, await held()], [[], 0], "taps do not agree");

    const { x, y, width, height } = await button.boundingBox();
    const middle = [x + width / 2, y + height / 2];
    await page.mouse.move(...middle); await page.mouse.down();
    await sleep(HOLD / 2);
    const half = await held();
    assert.ok(half > 0.3 && half < 0.8, `half full in half the time, not ${half}`);
    assert.equal(await button.textContent(), "Keep holding…");
    await page.mouse.up();
    await sleep(EMPTY_AFTER);
    assert.deepEqual([answers, await held(), await button.textContent()], [[], 0, "Hold to agree"], "let go too soon");

    await page.mouse.down(); await sleep(300);
    await page.mouse.move(x + width + 80, y); await sleep(HOLD + 300);
    assert.deepEqual([answers, await held()], [[], 0], "slid off the button");
    await page.mouse.up();

    await page.mouse.move(...middle); await page.mouse.down({ button: "right" }); await sleep(HOLD + 300);
    await page.mouse.up({ button: "right" });
    assert.deepEqual(answers, [], "the other mouse button");

    // Short presses do not add up.
    for (let i = 0; i < 15; i++) { await page.mouse.down(); await sleep(100); await page.mouse.up(); await sleep(100); }
    await sleep(EMPTY_AFTER);
    assert.deepEqual(answers, [], "short presses add up");

    // A question that is replaced under the finger is not agreed to.
    await page.mouse.down(); await sleep(200);
    answers = []; asked += 1;
    await shown();
    await sleep(HOLD + 300); await page.mouse.up();
    assert.deepEqual(answers, [], "agreed to a question that was not read");

    // A full hold agrees once, with the approve key, however long it lasts.
    await page.mouse.down(); await sleep(HOLD + 1500); await page.mouse.up();
    assert.deepEqual(answers, [[`/v1/tasks/t1/approvals/a${asked}`, true, "Bearer approve-key"]]);
    assert.equal(await button.count(), 0);

    // The keyboard holds too, and its repeats count for nothing.
    await ask();
    await button.focus();
    await page.keyboard.press("Enter"); await sleep(EMPTY_AFTER);
    assert.deepEqual(answers, [], "one key press");
    await page.keyboard.down(" "); await page.keyboard.down(" "); await sleep(HOLD + 400); await page.keyboard.up(" ");
    assert.equal(answers.length, 1, "a held key");

    // A screen reader sends clicks alone: the second one agrees.
    await ask();
    await button.evaluate((it) => it.click());
    assert.deepEqual([answers, await button.textContent()], [[], "Press again to agree"]);
    await button.evaluate((it) => it.click()); await sleep(300);
    assert.equal(answers.length, 1, "pressed twice by a screen reader");

    // An answer that did not arrive can be given again.
    await ask();
    refuse = true;
    await button.hover(); await page.mouse.down(); await sleep(HOLD + 400); await page.mouse.up();
    await page.locator("#problem", { hasText: "try later" }).waitFor();
    assert.deepEqual([await button.isEnabled(), await held(), await button.textContent()], [true, 0, "Hold to agree"]);
    refuse = false;

    // Saying no takes one press.
    answers = [];
    await page.getByRole("button", { name: "Do not do it" }).click(); await sleep(200);
    assert.deepEqual(answers.map(([, approve]) => approve), [false]);

    // What is going on stays in sight until it is over.
    const work = page.locator("#work");
    await ask();
    await page.locator("#work.asks", { hasText: "1 phone asks you" }).waitFor();
    await page.getByRole("button", { name: "Do not do it" }).click();
    await page.locator("#work:not(.asks)", { hasText: "1 phone at work" }).waitFor();
    status = "done"; await work.waitFor({ state: "hidden" });

    // The bars follow the sound: Chromium's own test microphone beeps.
    assert.equal(await page.locator("#level").isVisible(), false);
    await page.click("#talk");
    await page.locator("#level").waitFor();
    const seen = new Set();
    for (let i = 0; i < 30; i++) { seen.add(await page.locator("#level i").nth(4).evaluate((bar) => bar.style.getPropertyValue("--loud"))); await sleep(60); }
    assert.ok(seen.size > 3, `the bars stand still: ${[...seen]}`);
    await page.click("#talk");
    await page.locator("#level").waitFor({ state: "hidden" });
    assert.deepEqual(errors, []);
  } finally {
    await browser.close(); server.close(); server.closeAllConnections();
  }
  console.log("commander page: ok");
}
const EMPTY_AFTER = 700; // longer than an empty button takes to look empty
test().catch((error) => { console.error(error); process.exitCode = 1; });
