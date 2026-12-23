// A small HTTP control plane over live RN sessions, so an agent (or the
// Social Vision dashboard) can mount a screen and drive it: read the spec,
// press an element, type into a field. The React tree stays alive per session;
// Surface renders each returned spec to pixels.
//
//   POST   /sessions                    { path, os? }            -> { id, spec, interactive, dialog, errors, missing }
//   GET    /sessions/:id                                         -> { spec, interactive }
//   POST   /sessions/:id/press          { target }               -> { spec, interactive }
//   POST   /sessions/:id/type           { target, text }         -> { spec, interactive }
//   POST   /sessions/:id/return                                  -> the same: the keyboard's return key
//   GET    /sessions/:id/bluetooth                               -> { state, scanning, devices }
//   POST   /sessions/:id/bluetooth      { action, ... }          -> the same, plus spec and interactive
//   DELETE /sessions/:id
//
//   POST   /v1/ban-signals/detect       { account_ids, context? } -> { status, score, results }
//   GET    /v1/ban-signals/accounts/:id                            -> account status
//
// Localhost only.
import { createServer } from "node:http";
import { randomUUID } from "node:crypto";
import { resolve, sep } from "node:path";
import { setImmediate as turn } from "node:timers/promises";
import { pathToFileURL } from "node:url";
import { loadScreen } from "./render.mjs";
import { Session } from "./session.mjs";
import { detectBanSignals, getAccountByBanSignalId, cacheAccounts } from "./ban_signal_worker.mjs";

const port = Number(process.env.SURFACE_RN_PORT) || 8792;

// What the screen shows once promises that are already settled have run, so an
// answer to a pop-up or a Bluetooth read is in the same reply that caused it.
const frame = async (session) => {
  for (let i = 0; i < 3; i++) await turn();
  const { app, ...rest } = session.spec();
  return { spec: app, ...rest };
};

async function readJson(req, limit = 100_000) {
  const len = Number(req.headers["content-length"]);
  if (len > limit) throw new Error("Request too large.");
  const chunks = [];
  let size = 0;
  // A body sent in chunks does not say how long it is.
  for await (const chunk of req) {
    size += chunk.length;
    if (size > limit) throw new Error("Request too large.");
    chunks.push(chunk);
  }
  const text = Buffer.concat(chunks).toString("utf8");
  return text ? JSON.parse(text) : {};
}

const LOCAL = ["127.0.0.1", "localhost", "[::1]"];

// Whether a web page of another site sent this. Opening a screen runs its code,
// so that is for programs and pages on this computer only.
function isForeign({ origin, "sec-fetch-site": site }) {
  if (site === "cross-site") return true;
  if (origin === undefined) return false;
  return !URL.canParse(origin) || !LOCAL.includes(new URL(origin).hostname);
}

function send(res, status, body) {
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
    "X-Content-Type-Options": "nosniff",
  });
  res.end(JSON.stringify(body));
}

export function createRnServer() {
  const ROOT = resolve(process.env.SURFACE_RN_ROOT || process.cwd());
  const sessions = new Map();

  return createServer({ requestTimeout: 15000 }, async (req, res) => {
    const hostname = (req.headers.host || "").replace(/:\d+$/, "");
    if (!LOCAL.includes(hostname) || isForeign(req.headers)) {
      return send(res, 403, { error: "Local control plane only." });
    }
    if (req.method === "POST" && req.headers["content-type"]?.split(";")[0].trim().toLowerCase() !== "application/json") {
      return send(res, 415, { error: "Send application/json." });
    }

    try {
      const url = new URL(req.url, `http://${req.headers.host || "localhost"}`);
      const pathname = url.pathname;

      // Ban-signal routes
      if (req.method === "POST" && pathname === "/v1/ban-signals/detect") {
        const body = await readJson(req);
        const result = await detectBanSignals(body);
        if (result.results) cacheAccounts(result.results);
        return send(res, 200, result);
      }

      const accountMatch = pathname.match(/^\/v1\/ban-signals\/accounts\/([^/]+)$/);
      if (req.method === "GET" && accountMatch) {
        const result = await getAccountByBanSignalId(accountMatch[1]);
        return send(res, 200, result);
      }

      // Session routes
      const parts = pathname.split("/").filter(Boolean);
      if (parts[0] !== "sessions") return send(res, 404, { error: "Unknown route." });

      if (!parts[1]) {
        if (req.method !== "POST") return send(res, 405, { error: "POST to create a session." });
        const { path, os } = await readJson(req);
        if (typeof path !== "string") return send(res, 400, { error: "Give a screen path." });

        const full = resolve(ROOT, path);
        if (full !== ROOT && !full.startsWith(ROOT + sep)) {
          return send(res, 403, { error: "Screen path is outside the allowed root." });
        }

        const [name, Component, system] = await loadScreen(full, { os });
        const id = randomUUID();
        sessions.set(id, new Session(name, Component, system));
        return send(res, 200, { id, ...(await frame(sessions.get(id))) });
      }

      const session = sessions.get(parts[1]);
      if (!session) return send(res, 404, { error: "No such session." });

      const verb = parts[2];

      if (!verb && req.method === "GET") return send(res, 200, await frame(session));
      if (verb === "bluetooth" && req.method === "GET") return send(res, 200, session.system.bluetooth.status());
      if (!verb && req.method === "DELETE") {
        sessions.delete(parts[1]);
        session.close();
        return send(res, 200, { ok: true });
      }

      if (req.method !== "POST") return send(res, 405, { error: "Use POST." });
      const body = await readJson(req);
      if (verb === "bluetooth") {
        const done = session.system.bluetooth.control(body);
        const now = await frame(session);
        return send(res, 200, { ...done, bluetooth: session.system.bluetooth.status(), ...now });
      }
      if (verb === "return") {
        session.pressReturn();
        return send(res, 200, await frame(session));
      }
      if (typeof body.target !== "string") return send(res, 400, { error: "Give a target id, testID or label." });

      if (verb === "press") {
        session.press(session.resolve(body.target));
        return send(res, 200, await frame(session));
      }
      if (verb === "type") {
        if (typeof body.text !== "string") return send(res, 400, { error: "Give text to type." });
        session.type(session.resolve(body.target, true), body.text);
        return send(res, 200, await frame(session));
      }

      return send(res, 404, { error: "Unknown action." });
    } catch (e) {
      return send(res, 400, { error: e.message || "Bad request" });
    }
  });
}

if (import.meta.url === pathToFileURL(process.argv[1] || "").href) {
  createRnServer().listen(port, "127.0.0.1", () => {
    console.log(`Surface RN host ready at http://127.0.0.1:${port}`);
    // Screens run in this process, so a bug in one screen's timer or promise
    // would end every session. Log it and carry on. Set only once listening, so
    // a server that cannot start still exits with its error.
    const report = (error) => console.error("A screen failed:", error);
    process.on("uncaughtException", report);
    process.on("unhandledRejection", report);
  });
}
