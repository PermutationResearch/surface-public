import { test } from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { buildVoice, makeVoice } from "../src/voice.mjs";

const run = promisify(execFile);

test("only a WAV file is taken", async () => {
  await assert.rejects(makeVoice("nowhere")(Buffer.alloc(100)), { status: 400 });
});

test("macOS writes down what is said, and nothing for silence", async (t) => {
  if (process.platform !== "darwin") return t.skip("needs macOS");
  const folder = await mkdtemp(join(tmpdir(), "voice-test-"));
  t.after(() => rm(folder, { recursive: true, force: true }));
  const ready = await run(await buildVoice(folder), ["list"]).catch(() => null);
  if (!ready?.stdout.split("\n").includes("en-US")) return t.skip("needs macOS 26 with its English speech model");
  const voice = makeVoice(folder);
  const say = async (text) => {
    const file = join(folder, "said.wav");
    await run("say", ["-v", "Samantha", "-o", file, "--data-format=LEI16@16000", text]);
    return voice(await readFile(file));
  };
  assert.match(await say("Open the settings and turn on dark mode."), /open the settings and turn on dark mode/i);
  assert.equal(await say("[[slnc 1500]]"), "");
  await assert.rejects(makeVoice(folder, "xx-XX")(await readFile(join(folder, "said.wav"))), { status: 501 });
});
