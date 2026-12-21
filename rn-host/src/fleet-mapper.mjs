// src/worker.mjs
// Per-device tick + concurrent fleet runner.
// A slow device no longer blocks the others.

import { report } from "./device-agent.mjs";
import { applyAdjustments } from "./fleet-mapper.mjs";

const DEFAULT_TIMEOUT_MS = 15_000;
const DEFAULT_CONCURRENCY = 5;

function withTimeout(promise, ms, label) {
  let timer;
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(
      () => reject(new Error(`${label} timed out after ${ms}ms`)),
      ms
    );
  });
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer));
}

/**
 * One tick for a single device + its accounts.
 * Returns { ok, payload?, errors?, error? }.
 */
export async function tick(deviceId, accountIds, { timeoutMs = DEFAULT_TIMEOUT_MS } = {}) {
  if (!deviceId) throw new Error("deviceId required");
  if (!Array.isArray(accountIds) || accountIds.length === 0) {
    throw new Error("accountIds required");
  }

  try {
    const payload = await withTimeout(
      report(deviceId, accountIds),
      timeoutMs,
      `report:${deviceId}`
    );

    const { errors = [] } = await applyAdjustments(payload);

    if (errors.length) {
      console.warn(`[tick] ${deviceId} had ${errors.length} action error(s)`, errors);
    }

    return { ok: true, payload, errors };
  } catch (err) {
    console.error(`[tick] ${deviceId} failed:`, err.message);
    return { ok: false, error: err.message };
  }
}

/**
 * Run many devices concurrently.
 * concurrency limits how many ticks are in flight at once.
 *
 * fleet = [{ id, accountIds }, ...]
 */
export async function runFleet(fleet, opts = {}) {
  if (!Array.isArray(fleet) || fleet.length === 0) return [];

  const concurrency = Math.max(1, opts.concurrency ?? DEFAULT_CONCURRENCY);
  const results = new Array(fleet.length);
  let nextIndex = 0;

  async function worker() {
    while (nextIndex < fleet.length) {
      const idx = nextIndex++;
      const device = fleet[idx];
      if (!device?.id || !Array.isArray(device.accountIds)) {
        results[idx] = { deviceId: device?.id, ok: false, error: "invalid device entry" };
        continue;
      }
      const result = await tick(device.id, device.accountIds, opts);
      results[idx] = { deviceId: device.id, ...result };
    }
  }

  const workers = Array.from(
    { length: Math.min(concurrency, fleet.length) },
    () => worker()
  );
  await Promise.all(workers);
  return results;
}

// Direct run for quick testing
const isMain = process.argv[1] && import.meta.url.endsWith(process.argv[1].replace(/\\/g, "/"));
if (isMain) {
  const fleet = [
    { id: "emulator-5554", accountIds: ["acc123"] },
    { id: "127.0.0.1:5555", accountIds: ["acc456"] },
  ];

  runFleet(fleet, { concurrency: 5 })
    .then((results) => console.log(JSON.stringify(results, null, 2)))
    .catch((err) => {
      console.error(err);
      process.exit(1);
    });
}
