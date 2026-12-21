```javascript
// device-agent.mjs
// Collects real device metadata (via adb when a serial is present) and posts it.

import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);

async function adbProp(serial, prop) {
  try {
    const { stdout } = await execFileAsync("adb", [
      "-s", serial, "shell", "getprop", prop,
    ]);
    return stdout.trim() || null;
  } catch {
    return null;
  }
}

async function collectContext(deviceId) {
  const isEmulator = deviceId.startsWith("emulator-");

  const [model, brand, device, androidVersion, hardware, qemu] = await Promise.all([
    adbProp(deviceId, "ro.product.model"),
    adbProp(deviceId, "ro.product.brand"),
    adbProp(deviceId, "ro.product.device"),
    adbProp(deviceId, "ro.build.version.release"),
    adbProp(deviceId, "ro.hardware"),
    adbProp(deviceId, "ro.kernel.qemu"),
  ]);

  const ip = process.env.DEVICE_IP || "127.0.0.1";
  const fingerprint =
    process.env.DEVICE_FP ||
    [brand, device, model, androidVersion].filter(Boolean).join("/") ||
    `fp_${deviceId}`;

  return {
    ip,
    fingerprint,
    model,
    brand,
    device,
    android_version: androidVersion,
    hardware,
    is_emulator: isEmulator || qemu === "1",
    tls_ja3: process.env.TLS_JA3 || null,
    user_agent: process.env.USER_AGENT || null,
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
  return res.json();
}
```
