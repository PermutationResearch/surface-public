// src/fleet-mapper.mjs
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const SURFACE = process.env.SURFACE_URL || "http://127.0.0.1:8787";

async function adb(serial, args) {
  await execFileAsync("adb", ["-s", serial, ...args]);
}

async function surface(method, path, body) {
  const res = await fetch(`${SURFACE}${path}`, {
    method,
    headers: { "Content-Type": "application/json" },
    body: body ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json().catch(() => ({}));
}

const handlers = {
  pause: async (accountId, adj) => {
    // release the device so nothing else claims it
    await surface("POST", "/v1/devices/release", { agent: accountId });
  },

  age: async (accountId) => {
    // just leave it idle; the next tick will see it again later
    console.log(`[age] ${accountId} left idle`);
  },

  rotate: async (accountId, adj) => {
    const serial = adj?.serial;
    if (serial) {
      // clear Chrome data
      await adb(serial, ["shell", "pm", "clear", "com.android.chrome"]);
    }
    await surface("POST", "/v1/devices/release", { agent: accountId });
    // claim a fresh one on the next tick
  },

  slow_down: async (accountId, adj) => {
    const ms = adj?.suggested_delay_ms ?? 5000;
    await new Promise((r) => setTimeout(r, ms));
  },

  challenge: async (accountId) => {
    console.log(`[challenge] ${accountId} needs manual step`);
  },
};

export async function applyAdjustments(payload) {
  const { results = [], adjustments = [] } = payload || {};
  const byAccount = Object.fromEntries(adjustments.map((a) => [a.account_id, a]));
  const errors = [];

  for (const r of results) {
    const action = r.recovery_action;
    if (!action || action === "none") continue;
    const handler = handlers[action];
    if (!handler) continue;
    try {
      await handler(r.account_id, byAccount[r.account_id]);
    } catch (err) {
      errors.push({ accountId: r.account_id, action, error: err.message });
    }
  }
  return { errors };
}
