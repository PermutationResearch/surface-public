// src/fleet-mapper.mjs
// Turns BanSignalOrchestrator output into fleet operations.
// Handlers are stubs — replace the bodies with real ADB, cloud-device,
// proxy-provider, or quarantine calls.

const handlers = {
  pause: async (accountId, adj) => {
    console.log(`[pause] ${accountId}`);
    // TODO: stop worker / mark account idle for N hours
  },

  age: async (accountId, adj) => {
    console.log(`[age] ${accountId}`);
    // TODO: keep session warm, issue no new actions
  },

  rotate: async (accountId, adj) => {
    console.log(`[rotate] ${accountId}`, adj);
    // TODO: quarantine device, assign fresh proxy, reset fingerprint, re-provision
  },

  slow_down: async (accountId, adj) => {
    const ms = adj?.suggested_delay_ms ?? 1000;
    console.log(`[slow_down] ${accountId} delay=${ms}ms`);
    // TODO: inject jittered delay before next action
  },

  challenge: async (accountId, adj) => {
    console.log(`[challenge] ${accountId}`);
    // TODO: raise friction, require manual step, or add verification
  },
};

/**
 * Apply recovery actions from an orchestrator payload.
 * Isolates per-account errors so one failure does not abort the batch.
 *
 * @param {object} payload - { results, adjustments } from the runner / detect endpoint
 * @returns {Promise<{ errors: Array<{accountId, action, error}> }>}
 */
export async function applyAdjustments(payload) {
  const { results = [], adjustments = [] } = payload || {};
  const byAccount = Object.fromEntries(
    adjustments.map((a) => [a.account_id, a])
  );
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

  if (errors.length) {
    console.warn(`[mapper] ${errors.length} action error(s)`);
  }

  return { errors };
}

/**
 * Optional: register or override a handler at runtime.
 */
export function setHandler(action, fn) {
  if (typeof fn !== "function") throw new Error("handler must be a function");
  handlers[action] = fn;
}
