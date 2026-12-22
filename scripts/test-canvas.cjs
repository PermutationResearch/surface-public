// Run with Playwright and its Chromium browser installed. Uses a private server.
const { chromium } = require("playwright");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { mkdtempSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { createInterface } = require("node:readline");
const assert = require("node:assert/strict");

async function smoke() {
  const dir = mkdtempSync(join(tmpdir(), "surface-canvas-"));
  const token = "isolated-test-control-credential";
  const server = spawn(process.argv[2] || "./target/release/surface",
    ["serve", "--bind", "127.0.0.1:0"], {
      env: { ...process.env, SURFACE_TOKEN: token, SURFACE_OPTCHAT_URL: "", SURFACE_OPTCHAT_DIR: dir }
    });
  let browser;
  try {
    const stderr = createInterface({ input: server.stderr });
    const line = await Promise.race([
      once(stderr, "line").then(([line]) => line),
      once(server, "exit").then(() => { throw Error("Server exited before startup"); })
    ]);
    const url = line.match(/http:\/\/127\.0\.0\.1:\d+\/canvas/)?.[0];
    assert.ok(url, line);
    browser = await chromium.launch();
    const page = await browser.newPage();
    page.setDefaultTimeout(6000);
    const errors = [];
    const paths = [];
    page.on("pageerror", error => errors.push(error.message));
    page.on("response", response => {
      paths.push(new URL(response.url()).pathname);
      if (!response.ok()) errors.push(response.status() + " " + response.url());
    });
    await page.goto(url);
    await page.fill("#token", token);
    await page.click("#connect button");
    await page.click("#new");
    await page.check("#make-example");
    await page.click("#make .main");
    const row = page.locator("#left .row", { hasText: "CondoDesk 1" });
    await row.click();
    await page.waitForFunction(() => document.querySelector(".phone canvas").width > 100);
    await page.locator("#left").getByText("ticket-list").waitFor();
    await page.click("[data-tab=activity]");
    await page.locator("#detail").getByText("Tapping Send").waitFor({ timeout: 30000 });
    await page.waitForFunction(() => playing.size === 0);
    assert.equal(await page.evaluate(() => current().failed), false);
    await page.getByRole("button", { name: "Show the full log" }).click();
    await page.getByRole("button", { name: "Show summaries" }).click();
    await page.click("[data-tab=notes]");
    await page.fill("#detail textarea", "Make it taller");
    await page.locator("#detail").getByRole("button", { name: "Send", exact: true }).click();
    await page.locator("#detail").getByText("Make it taller").waitFor();
    await page.click("[data-tab=design]");
    await page.getByRole("button", { name: "Close", exact: true }).click();
    await page.getByText("No simulators open").waitFor();
    assert.ok(paths.includes("/paint.wasm"));
    assert.ok(paths.some(path => path.endsWith("/stamps")));
    assert.ok(!paths.some(path => path.endsWith("/screenshot.png")));
    assert.deepEqual(errors, []);
    await page.close();
    await turned(await browser.newPage(), url, token);
    console.log("The page passed sign-in, painting, the example, memory, comments, closing and a turned phone");
  } finally {
    await browser?.close();
    if (server.exitCode === null && server.pid) {
      const stopped = once(server, "exit");
      server.kill();
      await stopped;
    }
    rmSync(dir, { recursive: true, force: true });
  }
}
// A made-up phone, which turns while it is shown.
async function turned(page, url, token) {
  page.setDefaultTimeout(6000);
  const phone = { id: "p", name: "Phone", model: "M", android: "14", platform: "android", power: "on", stopped: "", answering: true, width: 1080, height: 2400, density: 2.625, app: "org.chat", actions: 0, open_notes: 0 };
  const sent = [];
  await page.route(/\/v1\/devices/, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/v1/devices") return route.fulfill({ json: { devices: [phone], problem: "" } });
    if (path.endsWith("/actions")) {
      sent.push(route.request().postDataJSON());
      return route.fulfill({ json: { ok: true, detail: "" } });
    }
    return route.fulfill({ status: 404, json: { detail: "not here" } });
  });
  await page.goto(new URL("/", url).href); // every phone, not only simulated ones
  await page.fill("#token", token);
  await page.click("#connect button");
  await page.locator("#left .row", { hasText: "Phone" }).click();
  await page.evaluate(() => { setMode("control"); window.before = phones.get("p").live; });
  const screen = page.locator(".phone .screen");
  const tapped = async () => {
    const { width, height } = await screen.boundingBox();
    const count = sent.length;
    await screen.click({ position: { x: width / 2, y: height / 2 } });
    for (let i = 0; i < 100 && sent.length === count; i++) await page.waitForTimeout(20);
    const { type, x, y } = sent.at(-1) ?? {};
    assert.equal(type, "tap");
    return { wide: width > height, x, y };
  };
  const near = (spot, x, y) => assert.ok(Math.abs(spot.x - x) < 20 && Math.abs(spot.y - y) < 20, JSON.stringify(spot));
  let spot = await tapped();
  assert.equal(spot.wide, false);
  near(spot, 540, 1200);
  Object.assign(phone, { width: 2400, height: 1080 });
  await page.waitForFunction(() => phones.get("p").data.width === 2400);
  spot = await tapped();
  assert.equal(spot.wide, true, "the phone is drawn as it is held");
  near(spot, 1200, 540);
  assert.ok(await page.evaluate(() => before.stopped && phones.get("p").live !== before), "the video starts again in the new shape");
}
smoke().catch(error => { console.error(error); process.exitCode = 1; });
