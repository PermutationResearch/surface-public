// Turns Android's own list of what is on the screen into the list of texts the
// grader takes with --texts.
//
//   adb shell uiautomator dump /sdcard/ui.xml && adb pull /sdcard/ui.xml
//   node texts-android.mjs ui.xml 0,180 3 > phone-texts.json
//
// The second argument is where the box starts in the phone's picture and the
// third how many of its pixels make one unit, as for the grader.
import { readFileSync } from "node:fs";

const [file, at = "0,0", scaleText = "3"] = process.argv.slice(2);
if (!file) {
  console.error("usage: texts-android.mjs <ui.xml> [x,y] [scale]");
  process.exit(1);
}
const [left, top] = at.split(",").map(Number);
const scale = Number(scaleText);
const plain = (text) =>
  text
    .replace(/&#(\d+);/g, (_all, code) => String.fromCodePoint(Number(code)))
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");

const texts = [];
for (const [node] of readFileSync(file, "utf8").matchAll(/<node\b[^>]*>/g)) {
  const text = /\btext="([^"]*)"/.exec(node)?.[1];
  const bounds = /\bbounds="\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]"/.exec(node);
  if (!text || !bounds) continue;
  const [x1, y1, x2, y2] = bounds.slice(1).map(Number);
  const box = { x: (x1 - left) / scale, y: (y1 - top) / scale, w: (x2 - x1) / scale, h: (y2 - y1) / scale };
  // Only what is inside the 390 x 844 box is the screen being graded.
  if (box.x < 0 || box.y < 0 || box.x + box.w > 390 || box.y + box.h > 844) continue;
  texts.push({ text: plain(text), ...box });
}
console.log(JSON.stringify(texts, null, 2));
