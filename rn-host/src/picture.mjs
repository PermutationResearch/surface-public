// A picture file's own width and height, read from its header. React Native
// gives a bundled picture these as its base size, so the layout needs them.
import { readFileSync } from "node:fs";

const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
// JPEG frame headers: every "start of frame" marker carries the size. The
// three left out share the range but hold tables, not a frame.
const isFrame = (marker) =>
  marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc;

function pngSize(bytes) {
  if (bytes.length < 24 || bytes.toString("latin1", 12, 16) !== "IHDR") return null;
  return { width: bytes.readUInt32BE(16), height: bytes.readUInt32BE(20) };
}

function jpegSize(bytes) {
  let at = 2;
  while (at + 9 <= bytes.length) {
    if (bytes[at] !== 0xff) return null;
    const marker = bytes[at + 1];
    // Fill bytes and markers that stand alone have no length to skip.
    if (marker === 0xff) at += 1;
    else if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd8)) at += 2;
    else if (isFrame(marker)) {
      return { width: bytes.readUInt16BE(at + 7), height: bytes.readUInt16BE(at + 5) };
    } else at += 2 + bytes.readUInt16BE(at + 2);
  }
  return null;
}

// Null for a file that is not a readable PNG or JPEG.
export function sizeOfPicture(bytes) {
  const size = PNG.every((byte, index) => bytes[index] === byte)
    ? pngSize(bytes)
    : bytes[0] === 0xff && bytes[1] === 0xd8
      ? jpegSize(bytes)
      : null;
  return size && size.width > 0 && size.height > 0 ? size : null;
}

export function sizeOfPictureFile(path) {
  try {
    return sizeOfPicture(readFileSync(path));
  } catch {
    return null;
  }
}
