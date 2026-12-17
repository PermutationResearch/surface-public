// A bundled picture's own size, and what the layout does with it.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { sizeOfPicture, sizeOfPictureFile } from "../src/picture.mjs";
import { loadScreen } from "../src/render.mjs";
import { Session } from "../src/session.mjs";

const path = (file) => fileURLToPath(new URL(file, import.meta.url));
const open = async (name) => new Session(...(await loadScreen(path(`fixtures/${name}.jsx`))));

test("a PNG and a JPEG give their own width and height", () => {
  assert.deepEqual(sizeOfPictureFile(path("fixtures/parts/dot.png")), { width: 1, height: 1 });
  assert.deepEqual(sizeOfPictureFile(path("../examples/feed/photos/lake.jpg")), {
    width: 1080,
    height: 720,
  });
  assert.deepEqual(sizeOfPictureFile(path("../examples/feed/icons/heart.png")), {
    width: 72,
    height: 72,
  });
});

test("a file that is not a picture, or is cut short, has no size", () => {
  assert.equal(sizeOfPicture(Buffer.from("not a picture at all, just words")), null);
  assert.equal(sizeOfPicture(readFileSync(path("fixtures/parts/dot.png")).subarray(0, 20)), null);
  assert.equal(sizeOfPicture(readFileSync(path("../examples/feed/photos/lake.jpg")).subarray(0, 12)), null);
  assert.equal(sizeOfPictureFile(path("fixtures/parts/missing.png")), null);
});

test("a bundled picture is laid out at its own size and the style goes on top", async () => {
  const [bare, wide, sized, remote] = (await open("PictureSizes")).spec().app.screens.home.body
    .children;
  assert.deepEqual(bare.style, { width: 1, height: 1 });
  // The picture's own height stays, and Surface works the width out from it.
  assert.deepEqual(wide.style, { width: "100%", height: 1, aspectRatio: 1 });
  assert.deepEqual(sized.style, { width: 24, height: 24 });
  assert.equal(remote.style, undefined);
});

test("a React Native screen asks for text with no room around it", async () => {
  assert.equal((await open("PictureSizes")).spec().app.text_inset, 0);
});

test("an iPhone's screen asks for an iPhone's typeface, and no other does", async () => {
  const font = async (os) =>
    new Session(...(await loadScreen(path("fixtures/PictureSizes.jsx"), { os }))).spec().app.font;
  assert.equal(await font("ios"), "apple");
  assert.equal(await font("android"), undefined);
  assert.equal(await font(), undefined);
});

test("an iPhone's screen asks to be drawn on an iPhone's pixels, and no other does", async () => {
  const pixels = async (os) =>
    new Session(...(await loadScreen(path("fixtures/PictureSizes.jsx"), { os }))).spec().app.pixels;
  assert.equal(await pixels("ios"), 3);
  assert.equal(await pixels("android"), undefined);
  assert.equal(await pixels(), undefined);
});
