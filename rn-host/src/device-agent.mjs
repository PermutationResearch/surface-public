// device-agent.mjs
// Runs on (or next to) each device. Collects metadata and posts it to the existing endpoint.

import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);

async function collectContext(deviceId) {
  // Replace these stubs with whatever your fleet actually exposes
  // (ADB props, cloud-device API, local proxy sidecar, etc.)
  const ip = process.env.DEVICE_IP || "127.0.0.1";
  const fingerprint = process.env.DEVICE_FP || `fp_${deviceId}`;
  const tls_ja3 = process.env.TLS_JA3 || null;
  const user_agent = process.env.USER_AGENT || null;

  return {
    ip,
    fingerprint,
    tls_ja3,
    user_agent,
    // add is_proxy, ip_risk_score, action_count_1h, etc. when available
  };
}

export async function report(deviceId, accountIds, extra = {}) {
  const context = { ...(await collectContext(deviceId)), ...extra };
  const body = { account_ids: accountIds, context };

  const res = await fetch("http://127.0.0.1:8792/v1/ban-signals/detect", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!res.ok) throw new Error(await res.text());
  return res.json(); // { status, score, results, adjustments? }
}
