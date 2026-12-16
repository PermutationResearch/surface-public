// Run from the workspace root. Compare the actual browser artifact to native pixels.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

const path = process.argv[2] ?? "crates/surface-cli/paint.wasm";
const wasm = await WebAssembly.instantiate(readFileSync(path));
const { alloc, raster, memory } = wasm.instance.exports;
const fixture = execFileSync("cargo", [
  "run", "--locked", "--offline", "--quiet", "-p", "surface-core", "--example", "wasm_fixture",
]);
let offset = 0;
for (const alpha of [1, 0.5, 0]) {
  const len = fixture.readUInt32LE(offset);
  offset += 4;
  const ptr = alloc(len);
  assert.ok(ptr);
  new Uint8Array(memory.buffer, ptr, len).set(fixture.subarray(offset, offset + len));
  offset += len;
  const output = raster(ptr, len);
  const frame = Buffer.from(memory.buffer, output);
  assert.equal(frame.readUInt32LE(0), 144);
  assert.equal(frame.readUInt32LE(4), 72);
  const bytes = 144 * 72 * 4;
  assert.ok(frame.subarray(8, 8 + bytes).equals(fixture.subarray(offset, offset + bytes)),
    "Native/WASM pixel mismatch at opacity " + alpha);
  offset += bytes;
}
assert.equal(offset, fixture.length);
assert.equal(alloc(17 * 1024 * 1024), 0);
const error = raster(0, 4);
assert.deepEqual(Buffer.from(memory.buffer, error, 8), Buffer.alloc(8));
console.log("WASM parity passed for three opacity levels and invalid input");
