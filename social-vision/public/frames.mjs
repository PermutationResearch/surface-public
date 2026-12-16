// Frame hashing and diversity selection by Qwen Heretic, reviewed for local use.
// Fingerprints describe visible image content only.
export function fingerprint(rgba) {
  if (rgba.length !== 288)
    throw new Error("Expected 9x8 RGBA array (288 bytes)");
  let hash = 0n;
  for (let y = 0; y < 8; y++) {
    for (let x = 0; x < 8; x++) {
      const i1 = (y * 9 + x) * 4,
        i2 = (y * 9 + x + 1) * 4;
      const l1 =
        (0.299 * rgba[i1] + 0.587 * rgba[i1 + 1] + 0.114 * rgba[i1 + 2]) | 0;
      const l2 =
        (0.299 * rgba[i2] + 0.587 * rgba[i2 + 1] + 0.114 * rgba[i2 + 2]) | 0;
      hash |= BigInt(l1 < l2) << (BigInt(y) * 8n + BigInt(x));
    }
  }
  return hash;
}

export function distance(a, b) {
  let d = BigInt.asUintN(64, a ^ b),
    count = 0;
  for (; d; d >>= 1n) if (d & 1n) count++;
  return count;
}

export function isNovel(hash, recent, threshold = 8) {
  return recent.every((h) => distance(h, hash) >= threshold);
}

export function chooseFrames(hashes, limit = 3) {
  if (!hashes.length || limit <= 0) return [];
  const selected = [0];
  // Reconsider every candidate after choosing a later frame.
  while (selected.length < limit && selected.length < hashes.length) {
    let bestIdx = 0,
      bestDist = 0;
    for (let j = 1; j < hashes.length; j++) {
      const minDist = Math.min(
        ...selected.map((s) => distance(hashes[s], hashes[j])),
      );
      if (minDist > bestDist) {
        bestDist = minDist;
        bestIdx = j;
      }
    }
    if (bestDist < 8) break;
    selected.push(bestIdx);
  }
  return selected.sort((a, b) => a - b);
}
