// Run with a local still and a local clip. No tab permissions are requested.
const { chromium } = require("playwright");
const assert = require("node:assert/strict");
const [image, clip] = process.argv.slice(2);
(async () => {
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({
      viewport: { width: 1360, height: 930 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("console", (msg) => {
      if (msg.type() === "error") errors.push(msg.text());
    });
    await page.goto("http://127.0.0.1:8791");
    await page.waitForSelector("#health.good");
    await page.screenshot({ path: ".build/desktop.png" });
    await page.setInputFiles("#file", image);
    await page.waitForSelector("#all:enabled");
    await page.click("#all");
    await page.waitForFunction(
      () =>
        [...document.querySelectorAll("nav em")].every(
          (e) => !["Analyzing", "Queued"].includes(e.textContent),
        ),
      null,
      { timeout: 310000 },
    );
    for (const platform of ["Instagram", "TikTok", "YouTube", "X"]) {
      await page.click('[data-network="' + platform + '"]');
      const value = await page.inputValue("#draft");
      console.log(platform, value.length, await page.innerText("#message"));
      assert.ok(value.length);
      if (platform === "X") assert.ok(value.length <= 260);
      assert.ok((await page.textContent("#evidence")).length > 30);
    }
    const download = page.waitForEvent("download");
    await page.click("#export");
    const saved = JSON.parse(
      require("node:fs").readFileSync(await (await download).path(), "utf8"),
    );
    assert.equal(saved.length, 4);
    assert.ok(saved.every((x) => !x.frames && !x.evidence));
    await page.setViewportSize({ width: 390, height: 844 });
    assert.ok(
      await page.evaluate(() => document.documentElement.scrollWidth <= 390),
    );
    await page.setInputFiles("#file", clip);
    await page.waitForFunction(() =>
      document.getElementById("summary").textContent.includes(".mp4"),
    );
    console.log(await page.innerText("#summary"));
    await page.click("[data-mode=review]");
    await page.click("#run");
    await page.waitForSelector("#paging:visible", { timeout: 120000 });
    console.log(
      "Video critique length",
      (await page.inputValue("#draft")).length,
    );
    await page.click("#next");
    assert.equal(await page.inputValue("#draft"), saved[3].draft);
    await page.click("#clear");
    await page.waitForSelector("#intro:visible");
    // Substitute a browser-owned video stream for the desktop permission picker.
    // This tests live sampling without capturing another app or the user's screen.
    await page.evaluate(async () => {
      const frame = document.createElement("canvas");
      frame.width = 1080;
      frame.height = 600;
      const c = frame.getContext("2d");
      c.fillStyle = "white";
      c.fillRect(0, 0, 1080, 600);
      c.fillStyle = "black";
      c.font = "70px sans-serif";
      c.fillText("Fresh coffee on the patio", 20, 310);
      navigator.mediaDevices.getDisplayMedia = async () => {
        const stream = frame.captureStream(5);
        // A canvas emits fresh frames only when it is painted.
        const timer = setInterval(() => {
          if (!stream.active) clearInterval(timer);
          else c.fillRect(1, 1, 2, 2);
        }, 180);
        return stream;
      };
    });
    await page.click("#share");
    await page.waitForSelector("#watch:visible");
    await page.check("#watch");
    await page.waitForFunction(
      () => document.querySelector("#page").textContent === "1 / 3",
      null,
      { timeout: 110000 },
    );
    await page.click("#stop");
    await page.waitForSelector("#intro:visible");
    console.log(
      "MediaStream capture, watch, stop passed with private test stream",
    );
    assert.deepEqual(errors, []);
    console.log("PASS");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
