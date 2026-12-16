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
    console.log("The page passed sign-in, painting, the example, memory, comments and closing");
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
smoke().catch(error => { console.error(error); process.exitCode = 1; });
