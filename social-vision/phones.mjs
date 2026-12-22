// Real Android phones over adb: list them, read the screen, act on it.
// The same verbs the simulator offers, pointed at a device running real apps.
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";

export function findAdb(env = process.env) {
  return (
    [
      env.SOCIAL_VISION_ADB,
      ...[env.ANDROID_HOME, homedir() + "/Android/Sdk", env.LOCALAPPDATA && env.LOCALAPPDATA + "/Android/Sdk"]
        .filter(Boolean)
        .map((sdk) => sdk + "/platform-tools/adb" + (process.platform === "win32" ? ".exe" : "")),
      "/opt/homebrew/bin/adb",
      "/usr/local/bin/adb",
      homedir() + "/Library/Android/sdk/platform-tools/adb",
    ].find((path) => path && existsSync(path)) || null
  );
}

function run(adb, args, timeout = 15000) {
  return new Promise((resolve, reject) => {
    const child = spawn(adb, args, { timeout });
    const out = [];
    let size = 0;
    let err = "";
    child.on("error", reject);
    child.stdout.on("data", (part) => {
      size += part.length;
      if (size > 40_000_000) child.kill();
      else out.push(part);
    });
    child.stderr.setEncoding("utf8").on("data", (part) => (err += part));
    child.on("close", (code) =>
      code === 0
        ? resolve(Buffer.concat(out))
        : reject(Error(err.trim().slice(0, 300) || "The phone did not answer.")),
    );
  });
}

const entities = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
const decode = (text) =>
  text.replace(/&(#\d+|#x[0-9a-f]+|\w+);/gi, (all, name) =>
    name[0] !== "#"
      ? (entities[name] ?? all)
      : String.fromCodePoint(
          name[1] === "x" || name[1] === "X"
            ? parseInt(name.slice(2), 16)
            : Number(name.slice(1)),
        ),
  );

// Android's accessibility dump, reduced to what an agent can read or touch.
export function parseTree(xml) {
  const elements = [];
  const whole = createHash("sha256");
  let width = 0;
  let height = 0;
  for (const [, attrs] of xml.matchAll(/<node\b([^>]*)>/g)) {
    const a = {};
    for (const [, key, value] of attrs.matchAll(/([\w:-]+)="([^"]*)"/g))
      a[key] = decode(value);
    // Everything the screen says and where, to tell later if any of it changed.
    whole.update(JSON.stringify([a.package, a.text, a["content-desc"], a.hint, a.checked, a.focused, a.enabled, a.bounds]));
    const m = /^\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]$/.exec(a.bounds || "");
    if (!m) continue;
    const [x1, y1, x2, y2] = m.slice(1).map(Number);
    width = Math.max(width, x2);
    height = Math.max(height, y2);
    if (x2 <= x1 || y2 <= y1) continue;
    const label = (a.text || a["content-desc"] || "").trim();
    const kind = (a.class || "").split(".").pop();
    const clickable = a.clickable === "true";
    const editable = kind.includes("EditText");
    if (!label && !clickable && !editable) continue;
    elements.push({
      id: elements.length,
      label: label.slice(0, 160),
      kind,
      clickable,
      editable,
      focused: a.focused === "true",
      // What a field is for, without what was typed into it.
      purpose: [a.hint, a["content-desc"], a["resource-id"]?.split("/").pop()].filter(Boolean).join(" "),
      box: [x1, y1, x2, y2],
      x: Math.round((x1 + x2) / 2),
      y: Math.round((y1 + y2) / 2),
    });
  }
  return { width, height, elements, mark: whole.digest("hex") };
}

export function parseDevices(text) {
  return text
    .split(/\r?\n/) // adb ends its lines with \r\n on Windows
    .slice(1)
    .map((line) => /^(\S+)\s+(device|unauthorized|offline)\b(.*)$/.exec(line))
    .filter(Boolean)
    .map(([, serial, state, rest]) => ({
      serial,
      state,
      model: (/\bmodel:(\S+)/.exec(rest)?.[1] || "Android").replaceAll("_", " "),
    }));
}

const keys = {
  back: "KEYCODE_BACK",
  home: "KEYCODE_HOME",
  enter: "KEYCODE_ENTER",
  recents: "KEYCODE_APP_SWITCH",
  delete: "KEYCODE_DEL",
};
const point = (n) => {
  if (!Number.isInteger(n) || n < 0 || n > 20000) throw Error("Invalid coordinate.");
  return String(n);
};

// The adb arguments for one action. adb joins everything after `shell` into
// one command line on the phone, so typed text is quoted for that shell here.
export function command(action) {
  const a = action || {};
  if (a.type === "tap") return ["shell", "input", "tap", point(a.x), point(a.y)];
  if (a.type === "swipe") {
    const ms = a.ms ?? 250;
    if (!Number.isInteger(ms) || ms < 50 || ms > 3000) throw Error("Invalid duration.");
    return ["shell", "input", "swipe", point(a.x1), point(a.y1), point(a.x2), point(a.y2), String(ms)];
  }
  if (a.type === "key" && Object.hasOwn(keys, a.key))
    return ["shell", "input", "keyevent", keys[a.key]];
  if (a.type === "text") {
    if (typeof a.text !== "string" || !a.text || a.text.length > 500)
      throw Error("Text must be 1 to 500 characters.");
    if (!/^[\x20-\x7e]+$/.test(a.text))
      throw Error("Android's text input accepts plain ASCII only. Paste accents or emoji on the phone.");
    const quoted = a.text.replaceAll(" ", "%s").replaceAll("'", "'\\''");
    return ["shell", "input text '" + quoted + "'"];
  }
  if (a.type === "open") {
    if (typeof a.package !== "string" || !/^[A-Za-z][\w.]{1,127}$/.test(a.package))
      throw Error("Invalid app package.");
    return ["shell", "monkey", "-p", a.package, "-c", "android.intent.category.LAUNCHER", "1"];
  }
  throw Error("Unknown action. Use tap, swipe, key, text or open.");
}

export function checkSerial(serial) {
  if (typeof serial !== "string" || !/^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$/.test(serial))
    throw Error("Invalid phone id.");
  return serial;
}

export function bridge(adb = findAdb(), exec = run) {
  const need = () => {
    if (!adb) throw Error("Android tools (adb) are not installed on this Mac.");
    return adb;
  };
  const on = (serial, args, timeout) =>
    exec(need(), ["-s", checkSerial(serial), ...args], timeout);
  return {
    available: Boolean(adb),
    async list() {
      if (!adb) return [];
      return parseDevices((await exec(adb, ["devices", "-l"], 5000)).toString("utf8"));
    },
    async screenshot(serial) {
      const png = await on(serial, ["exec-out", "screencap", "-p"]);
      if (png.length < 24 || png.readUInt32BE(0) !== 0x89504e47)
        throw Error("The phone returned no screen. Unlock it and retry.");
      return png;
    },
    async tree(serial) {
      const xml = await on(serial, ["exec-out", "uiautomator", "dump", "/dev/tty"]);
      return parseTree(xml.toString("utf8"));
    },
    async act(serial, action) {
      await on(serial, command(action), 10000);
      return { ok: true };
    },
  };
}

// node phones.mjs list | tree <phone> | screen <phone> <file.png> | act <phone> '<json>'
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [verb, serial, extra] = process.argv.slice(2);
  const phones = bridge();
  try {
    let result;
    if (verb === "list") result = { adb: phones.available, phones: await phones.list() };
    else if (verb === "tree") result = await phones.tree(serial);
    else if (verb === "screen" && extra) {
      await writeFile(extra, await phones.screenshot(serial));
      result = { saved: extra };
    } else if (verb === "act" && extra) result = await phones.act(serial, JSON.parse(extra));
    else throw Error("usage: phones.mjs list | tree <phone> | screen <phone> <file.png> | act <phone> '<json>'");
    console.log(JSON.stringify(result, null, 1));
  } catch (e) {
    console.error(e.message);
    process.exit(1);
  }
}
