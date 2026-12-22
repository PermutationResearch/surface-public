// The database holds account ids and IP addresses, and this repository is public.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const host = fileURLToPath(new URL("..", import.meta.url));

test("the ban-signal database is kept away from the source", () => {
  const copy = mkdtempSync(join(tmpdir(), "ban-signals-"));
  try {
    mkdirSync(join(copy, "src"));
    const script = join(copy, "src", "ban_signal_runner.py");
    copyFileSync(join(host, "src", "ban_signal_runner.py"), script);
    const run = () => execFileSync("python3", [script, "acct-1", '{"ip":"192.0.2.1"}'], { encoding: "utf8" });
    assert.match(run(), /health_score/);
    run(); // Again, now that it is there.
    assert.deepEqual(readdirSync(join(copy, "src")), ["ban_signal_runner.py"]);
    assert.ok(existsSync(join(copy, "var", "ban_signals.db")));
  } finally {
    rmSync(copy, { recursive: true, force: true });
  }
});

test("git ignores the database, also where it used to be", () => {
  for (const path of ["var/ban_signals.db", "src/ban_signals.db", "src/ban_signals.db-journal"]) {
    assert.equal(spawnSync("git", ["check-ignore", "-q", path], { cwd: host }).status, 0, path);
  }
});
