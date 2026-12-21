// src/fleet-mapper.mjs
// Turns BanSignalOrchestrator output into real fleet operations.
// Calls Surface's device endpoints and adb where available.

import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const SURFACE = process.env.SURFACE_URL || "http://127.0.0.1:8787";
const TOKEN = process.env.SURFACE_TOKEN || "";

async function surface(method, path, body) {
  const res = await fetch(`${SURFACE}${path}`, {
    method,
    headers: {
      "Content-Type": "application/json",
      ...(TOKEN ? { Authorization: `Bearer ${TOKEN}` } : {}),
    },
    body: body ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) throw new Error(`${method} ${path}: ${await res.text()}`);
  return res.json().catch(() => ({}));
}

async function adb(serial, ...args) {
  try {
    await execFileAsync("adb", ["-s", serial, ...args]);
  } catch (e) {
    console.warn(`[adb] ${serial} ${args.join(" ")}: ${e.message}`);
  }
}

const handlers = {
  pause: async (accountId, adj) => {
    console.log(`[pause] ${accountId}`);
    // Mark idle in Surface and stop further actions on its device
    await surface("POST", "/v1/devices/release", { agent: accountId });
  },

  age: async (accountId, adj) => {
    console.log(`[age] ${accountId}`);
    // Keep the device claimed but do nothing for a while
    await surface("POST", "/v1/devices/claim", { agent: accountId, seconds: 3600 });
  },

  rotate: async (accountId, adj) => {
    console.log(`[rotate] ${accountId}`, adj);
    // Release, wipe app data if we know the serial, then let the next claim get a fresh device
    await surface("POST", "/v1/devices/release", { agent: accountId });
    const serial = adj?.serial || process.env.LAST_SERIAL;
    if (serial) {
      await adb(serial, "shell", "pm", "clear", "com.instagram.android");
      await adb(serial, "shell", "pm", "clear", "com.zhiliaoapp.musically");
    }
  },

  slow_down: async (accountId, adj) => {
    const ms = adj?.suggested_delay_ms ?? 1000;
    console.log(`[slow_down] ${accountId} delay=${ms}ms`);
    await new Promise((r) => setTimeout(r, ms));
  },

  challenge: async (accountId, adj) => {
    console.log(`[challenge] ${accountId}`);
    // Hold the device and log that a human step is needed
    await surface("POST", "/v1/devices/claim", { agent: accountId, seconds: 1800 });
    console.warn(`[challenge] ${accountId} needs manual verification`);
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
    if (!handler) {
      console.warn(`[mapper] no handler for recovery_action=${action} (account=${r.account_id})`);
      continue;
    }

    try {
      await handler(r.account_id, byAccount[r.account_id]);
    } catch (err) {
      const entry = {
        accountId: r.account_id,
        action,
        error: err.message || String(err),
      };
      errors.push(entry);
      console.error(`[mapper] ${action} failed for ${r.account_id}:`, entry.error);
    }
  }

  if (errors.length) console.warn(`[mapper] ${errors.length} action error(s)`);
  return { errors };
}

export function setHandler(action, fn) {
  if (typeof fn !== "function") throw new Error("handler must be a function");
  handlers[action] = fn;
}
