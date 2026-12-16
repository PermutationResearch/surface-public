#!/usr/bin/env node
// Draws the feed example's line icons as PNG files, so it needs no icon set.
//
//   node scripts/make-icons.mjs examples/feed/icons
//
// Shapes are given on a 24-unit grid and painted with a few samples per pixel
// for smooth edges.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { deflateSync } from "node:zlib";

const SIZE = 72;
const UNIT = SIZE / 24;
const SAMPLES = 4;
const STROKE = 1.7;
const INK = [17, 17, 17];
const RED = [237, 73, 86];

const closed = (points) => [...points, points[0]];

function cubic(p0, p1, p2, p3, steps = 20) {
  const at = (t, i) =>
    (1 - t) ** 3 * p0[i] + 3 * (1 - t) ** 2 * t * p1[i] + 3 * (1 - t) * t ** 2 * p2[i] + t ** 3 * p3[i];
  return Array.from({ length: steps + 1 }, (_, n) => [at(n / steps, 0), at(n / steps, 1)]);
}

// Angles in degrees, clockwise from the right, as the screen's y axis points down.
function arc(cx, cy, r, from, to, steps = 48) {
  return Array.from({ length: steps + 1 }, (_, n) => {
    const angle = ((from + ((to - from) * n) / steps) * Math.PI) / 180;
    return [cx + r * Math.cos(angle), cy + r * Math.sin(angle)];
  });
}

function roundedSquare(min, max, r) {
  return closed([
    ...arc(max - r, min + r, r, -90, 0, 8),
    ...arc(max - r, max - r, r, 0, 90, 8),
    ...arc(min + r, max - r, r, 90, 180, 8),
    ...arc(min + r, min + r, r, 180, 270, 8),
  ]);
}

const heart = [
  ...cubic([12, 7.4], [10.4, 4.4], [5.2, 4.6], [4.3, 8.6]),
  ...cubic([4.3, 8.6], [3.5, 12.4], [7.2, 15.8], [12, 20]),
  ...cubic([12, 20], [16.8, 15.8], [20.5, 12.4], [19.7, 8.6]),
  ...cubic([19.7, 8.6], [18.8, 4.6], [13.6, 4.4], [12, 7.4]),
];
const house = closed([
  [3.8, 10.8], [12, 3.6], [20.2, 10.8], [20.2, 20.4], [14.6, 20.4],
  [14.6, 14.6], [9.4, 14.6], [9.4, 20.4], [3.8, 20.4],
]);
const frame = roundedSquare(3.6, 20.4, 5);

// Each icon: lines to stroke, outlines to fill, and round dots.
const ICONS = {
  heart: { lines: [heart] },
  "heart-red": { lines: [heart], fills: [heart], color: RED },
  comment: { lines: [closed([...arc(12, 11.6, 8.1, 160, 470), [4.4, 20.2]])] },
  send: { lines: [closed([[21, 3], [14.3, 20.6], [10.4, 13.6], [3.4, 9.7]]), [[21, 3], [10.4, 13.6]]] },
  bookmark: { lines: [closed([[6.5, 3.8], [17.5, 3.8], [17.5, 20.4], [12, 16], [6.5, 20.4]])] },
  more: { dots: [[5.5, 12, 1.6], [12, 12, 1.6], [18.5, 12, 1.6]] },
  home: { lines: [house], fills: [house] },
  search: { lines: [arc(10.6, 10.6, 6.6, 0, 360), [[15.4, 15.4], [20.4, 20.4]]] },
  plus: { lines: [frame, [[12, 8], [12, 16]], [[8, 12], [16, 12]]] },
  play: { lines: [frame, closed([[10, 8.6], [15.6, 12], [10, 15.4]])] },
};

function distanceToSegment(x, y, [ax, ay], [bx, by]) {
  const [dx, dy] = [bx - ax, by - ay];
  const length = dx * dx + dy * dy;
  const t = length ? Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / length)) : 0;
  return Math.hypot(x - ax - t * dx, y - ay - t * dy);
}

function insideOutline(x, y, points) {
  let inside = false;
  for (let i = 0, j = points.length - 1; i < points.length; j = i++) {
    const [[ax, ay], [bx, by]] = [points[i], points[j]];
    if (ay > y !== by > y && x < ((bx - ax) * (y - ay)) / (by - ay) + ax) inside = !inside;
  }
  return inside;
}

function covers(x, y, { lines = [], fills = [], dots = [] }) {
  return (
    dots.some(([cx, cy, r]) => Math.hypot(x - cx, y - cy) <= r) ||
    fills.some((points) => insideOutline(x, y, points)) ||
    lines.some((points) =>
      points.slice(1).some((point, i) => distanceToSegment(x, y, points[i], point) <= STROKE / 2),
    )
  );
}

function draw(icon) {
  const [r, g, b] = icon.color || INK;
  const rows = [];
  for (let py = 0; py < SIZE; py++) {
    const row = [0]; // PNG filter type: none
    for (let px = 0; px < SIZE; px++) {
      let hits = 0;
      for (let sy = 0; sy < SAMPLES; sy++) {
        for (let sx = 0; sx < SAMPLES; sx++) {
          const x = (px + (sx + 0.5) / SAMPLES) / UNIT;
          const y = (py + (sy + 0.5) / SAMPLES) / UNIT;
          if (covers(x, y, icon)) hits++;
        }
      }
      row.push(r, g, b, Math.round((255 * hits) / SAMPLES ** 2));
    }
    rows.push(Buffer.from(row));
  }
  return Buffer.concat(rows);
}

function crc32(bytes) {
  let crc = ~0;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
  }
  return ~crc >>> 0;
}

function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data]);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE(crc32(body), body.length + 4);
  return out;
}

function png(pixels) {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(SIZE, 0);
  header.writeUInt32BE(SIZE, 4);
  header.set([8, 6, 0, 0, 0], 8); // 8 bits per channel, RGBA
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(pixels)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

const folder = process.argv[2];
if (!folder) {
  console.error("usage: make-icons.mjs <folder>");
  process.exit(1);
}
mkdirSync(folder, { recursive: true });
for (const [name, icon] of Object.entries(ICONS)) {
  writeFileSync(join(folder, `${name}.png`), png(draw(icon)));
}
console.log(`${Object.keys(ICONS).length} icons written to ${folder}`);
