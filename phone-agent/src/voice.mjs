// Speech to text on this Mac. The sound goes to a small program made from
// voice.swift, which uses the speech model of macOS, and is deleted after.
import { execFile } from "node:child_process";
import { mkdir, mkdtemp, rename, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { Refused } from "./store.mjs";

const run = promisify(execFile);
const SOURCE = fileURLToPath(new URL("../voice.swift", import.meta.url));

// Made again whenever its source is newer.
export async function buildVoice(folder) {
  const program = join(folder, "voice");
  const [made, source] = await Promise.all([stat(program).catch(() => null), stat(SOURCE)]);
  if (made?.mtimeMs >= source.mtimeMs) return program;
  await mkdir(folder, { recursive: true, mode: 0o700 });
  await run("swiftc", ["-parse-as-library", "-O", SOURCE, "-o", program + ".new"]).catch((error) => {
    throw error.code === "ENOENT" ? new Refused(501, "speech needs Apple's command line tools: xcode-select --install") : error;
  });
  await rename(program + ".new", program);
  return program;
}

// macOS fetches the speech model of a language from Apple.
export const getLanguage = async (folder, language) => run(await buildVoice(folder), ["get", language]);

export function makeVoice(folder, language = "en-US") {
  let program = null;
  return async (sound) => {
    if (sound.length < 44 || sound.toString("latin1", 0, 4) !== "RIFF" || sound.toString("latin1", 8, 12) !== "WAVE") throw new Refused(400, "send the sound as a WAV file");
    program ??= buildVoice(folder);
    const made = await program.catch((error) => {
      program = null;
      throw error;
    });
    const place = await mkdtemp(join(tmpdir(), "phone-voice-"));
    try {
      const file = join(place, "said.wav");
      await writeFile(file, sound, { mode: 0o600 });
      return (await run(made, [file, language], { timeout: 60_000 })).stdout.trim();
    } catch (error) {
      // No such language here, or a macOS that is too old.
      if (error.code === 2 || error.code === 3) throw new Refused(501, error.stderr.trim());
      throw error;
    } finally {
      await rm(place, { recursive: true, force: true });
    }
  };
}
