// Writes one screen of texts twice: as `texts.json` for uikit-texts, and as
// `app.json` for Surface, in an iPhone's typeface. Grading the second against
// the first's picture shows how far Surface's text is from Apple's.
//
//   node texts-screen.mjs <folder>
//
// The texts cover what a screen can ask of text: sizes, every weight, places
// off the pixel grid, centring, colour, wrapping, a line break, other scripts
// and emoji. No text touches another, since two texts drawn over each other
// mix differently at one pixel a unit than at three.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const folder = process.argv[2];
if (!folder) {
  console.error("usage: node texts-screen.mjs <folder>");
  process.exit(2);
}

const texts = [];
let y = 50;
// `lines` is how many lines the text takes in its width, to leave room for them.
function add(text, size, { weight = 400, x = 16, width = 358, color = "#000000", align, lines = 1 } = {}) {
  texts.push({ text, size, weight, x, y, width, color, ...(align && { align }) });
  y = Math.round((y + lines * size * 1.2 + size * 0.4 + 4) * 10) / 10;
}

for (const size of [9, 10, 12, 15, 18, 22]) add(`Size ${size} Hamburgefonstiv 0123`, size);
add("Size 28 Hamburg", 28);
add("Size 40 Ham", 40);
for (const weight of [100, 200, 300, 500, 800, 900]) add(`Weight ${weight} quick brown fox`, 15, { weight });
add("Off the grid: 16.5, +0.3", 14, { x: 16.5 });
y += 0.3;
add("Off the grid: 20.2, +0.7", 13, { x: 20.2 });
y += 0.4;
add("Centered caption", 16, { weight: 600, align: "center" });
add("A centered paragraph that runs on to a second line so both lines are centred apart", 13, { align: "center", lines: 2 });
add("Blue link text  ·  red alert", 14, { weight: 500, color: "#0a84ff" });
add("Grey secondary label, 60% ink", 12, { color: "#8e8e93" });
add("Café naïve façade – “quotes” … ½ €20", 15);
add("日本語のテキスト 한국어 Ελληνικά Кириллица", 14);
add("Smile 😀 thumbs 👍 heart ❤️", 15);
add("Supercalifragilisticexpialidocious-pneumonoultramicroscopicsilicovolcanoconiosis", 16, { lines: 2 });
add("First line\nSecond line after a break", 14, { lines: 2 });

const children = texts.map((one) => ({
  type: "Text",
  text: one.text,
  style: {
    position: "absolute",
    left: one.x,
    top: one.y,
    width: one.width,
    fontSize: one.size,
    fontWeight: String(one.weight),
    color: one.color,
    ...(one.align && { textAlign: one.align }),
  },
}));
const app = {
  name: "Texts",
  entry: "home",
  text_inset: 0,
  font: "apple",
  screens: { home: { body: { type: "View", style: { flex: 1, backgroundColor: "#ffffff" }, children } } },
};

mkdirSync(folder, { recursive: true });
writeFileSync(join(folder, "texts.json"), JSON.stringify(texts, null, 1));
writeFileSync(join(folder, "app.json"), JSON.stringify(app, null, 1));
console.log(`${texts.length} texts, the last ends near ${Math.round(y)} of 844`);
