// ban_signal_worker.mjs
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const execFileAsync = promisify(execFile);
const __dirname = dirname(fileURLToPath(import.meta.url));
const PYTHON_SCRIPT = resolve(__dirname, "../src/ban_signal_runner.py");

function parseHealth(output) {
  const lines = String(output || "").trim().split("\n");
  for (const line of lines) {
    const match = line.match(/health_score:\s*([0-9.]+)/);
    if (match) return parseFloat(match[1]);
  }
  return 100;
}

function parseJson(output) {
  const lines = String(output || "").trim().split("\n");
  for (let i = lines.length - 1; i >= 0; i--) {
    const line = lines[i].trim();
    if (line.startsWith("{") || line.startsWith("[")) {
      try {
        return JSON.parse(line);
      } catch {
        // continue
      }
    }
  }
  return null;
}

const accountCache = new Map();

export function cacheAccounts(results) {
  if (!Array.isArray(results)) return;
  for (const r of results) {
    if (r.account_id) accountCache.set(r.account_id, r);
  }
}

export async function detectBanSignals(body = {}) {
  const accountIds = Array.isArray(body.account_ids) ? body.account_ids : [];
  if (accountIds.length === 0) {
    return { status: "error", message: "account_ids required", score: 100 };
  }

  const args = [...accountIds];
  if (body.context && typeof body.context === "object") {
    args.push(JSON.stringify(body.context));
  }

  try {
    const { stdout } = await execFileAsync("python3", [PYTHON_SCRIPT, ...args], {
      timeout: 15000,
      encoding: "utf8",
    });

    const score = parseHealth(stdout);
    const parsed = parseJson(stdout);

    const result = {
      status: "ok",
      score,
      results: parsed?.results || [],
    };
    cacheAccounts(result.results);
    return result;
  } catch (err) {
    const stdout = err.stdout || "";
    return {
      status: "error",
      message: err.message,
      score: parseHealth(stdout),
      results: parseJson(stdout)?.results || [],
    };
  }
}

export async function getAccountByBanSignalId(id) {
  if (accountCache.has(id)) {
    return accountCache.get(id);
  }
  const result = await detectBanSignals({ account_ids: [id] });
  const entry = result.results?.[0] || {
    account_id: id,
    health_score: result.score,
    signals: [],
    recovery_action: null,
    is_flagged: false,
  };
  accountCache.set(id, entry);
  return entry;
}
