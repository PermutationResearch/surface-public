// src/fleet-mapper.mjs
// Turns a device report into Surface claim/release actions.

const SURFACE = process.env.SURFACE_URL || "http://127.0.0.1:8787";

async function surface(method, path, body) {
  const res = await fetch(`${SURFACE}${path}`, {
    method,
    headers: { "Content-Type": "application/json" },
    body: body ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) {
    const text = await res.text().catch(() => "");
    throw new Error(`${method} ${path} → ${res.status} ${text}`);
  }
  return res.json().catch(() => ({}));
}

const handlers = {
  pause: async (accountId) => {
    await surface("POST", "/v1/devices/release", { agent: accountId });
  },

  age: async (accountId) => {
    await surface("POST", "/v1/devices/claim", {
      agent: accountId,
      seconds: 3600,
    });
  },

  rotate: async (accountId, adj) => {
    await surface("POST", "/v1/devices/release", { agent: accountId });
    if (adj?.serial) {
      try {
        const { execFile } = await import("node:child_process");
        const { promisify } = await import("node:util");
        const exec = promisify(execFile);
        await exec("adb", ["-s", adj.serial, "shell", "pm", "clear", "com.android.chrome"], {
          timeout: 8000,
        });
      } catch {
        /* best-effort */
      }
    }
  },

  slow_down: async (accountId, adj) => {
    const ms = Number(adj?.suggested_delay_ms) || 1500;
    await new Promise((r) => setTimeout(r, Math.min(ms, 10_000)));
  },

  challenge: async (accountId) => {
    await surface("POST", "/v1/devices/claim", {
      agent: accountId,
      seconds: 1800,
    });
    console.warn(`[challenge] ${accountId} needs a human step — phone held for 30 min`);
  },
};

/**
 * payload = {
 *   deviceId,
 *   accounts: [{ id, action, ...extra }],
 *   ...
 * }
 *
 * Returns { errors: [{ accountId, action, error }] }
 */
export async function applyAdjustments(payload) {
  const errors = [];
  const accounts = payload?.accounts || [];

  for (const account of accounts) {
    const action = account.action;
    const handler = handlers[action];
    if (!handler) continue;

    try {
      await handler(account.id, account);
    } catch (err) {
      errors.push({
        accountId: account.id,
        action,
        error: err.message,
      });
    }
  }

  return { errors };
}
