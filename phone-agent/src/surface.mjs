// The phones, as Surface's own service offers them.
import { readFile } from "node:fs/promises";
import { Failure } from "./http.mjs";

// Surface turns away the 65th request it is asked at once. The rest are for
// whoever else uses it, such as its own page.
const AT_ONCE = 48;

// Lets so many go on together, and the others in the order they came.
export function turns(most) {
  let free = most;
  const line = [];
  const leave = () => {
    const next = line.shift();
    if (next) next();
    else free += 1;
  };
  return async (work, signal) => {
    if (free > 0) free -= 1;
    else
      await new Promise((go, fail) => {
        const mine = () => {
          signal?.removeEventListener("abort", stop);
          go();
        };
        const stop = () => {
          line.splice(line.indexOf(mine), 1);
          fail(signal.reason);
        };
        signal?.throwIfAborted();
        signal?.addEventListener("abort", stop, { once: true });
        line.push(mine);
      });
    try {
      return await work();
    } finally {
      leave();
    }
  };
}

export function connect({ url = "http://127.0.0.1:8787", token, tokenFile }) {
  const turn = turns(AT_ONCE);
  const call = (method, path, body, how = {}) => turn(() => send(method, path, body, how), how.signal);
  async function send(method, path, body, { signal, timeout = 60_000, raw = false }) {
    const key = token ?? (await readFile(tokenFile, "utf8").catch(() => {
      throw new Failure(`Surface's token is not in ${tokenFile}`);
    })).trim();
    let reply;
    try {
      reply = await fetch(url + path, {
        method,
        headers: { Authorization: "Bearer " + key, "Content-Type": "application/json" },
        redirect: "error",
        signal: AbortSignal.any([AbortSignal.timeout(timeout), ...(signal ? [signal] : [])]),
        ...(body && { body: JSON.stringify(body) }),
      });
      if (reply.ok) return raw ? Buffer.from(await reply.arrayBuffer()) : await reply.json();
    } catch (error) {
      signal?.throwIfAborted();
      throw new Failure(`Surface did not answer: ${error.cause?.code ?? error.name}`);
    }
    const why = (await reply.text()).slice(0, 300);
    // Apps can forbid pictures of a screen, as banks do.
    if (raw && reply.status === 400 && why.includes("no picture")) return null;
    throw new Failure(`Surface answered ${reply.status}: ${why}`);
  }
  const phone = (serial) => "/v1/devices/" + encodeURIComponent(serial);
  return {
    phones: async (signal) => (await call("GET", "/v1/devices", null, { signal })).devices,
    claim: (serial, agent, seconds, signal) =>
      call("POST", "/v1/devices/claim", { id: serial, agent, seconds }, { signal }),
    release: (serial, agent) => call("POST", phone(serial) + "/release", { agent }, { timeout: 5000 }),
    look: (serial, signal) => call("GET", phone(serial) + "/look", null, { signal }),
    tree: async (serial, signal) => (await call("GET", phone(serial) + "/tree", null, { signal })).layers,
    // Null when the app forbids it.
    async picture(serial, signal) {
      const png = await call("GET", phone(serial) + "/screenshot.png", null, { signal, raw: true });
      if (!png) return null;
      if (png.length < 24 || png.readUInt32BE(0) !== 0x89504e47) throw new Failure("Surface sent no picture");
      return { png, width: png.readUInt32BE(16), height: png.readUInt32BE(20) };
    },
    act: (serial, agent, actions, signal) =>
      call("POST", phone(serial) + "/actions", { agent, actions }, { signal, timeout: 120_000 }),
  };
}
