import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { analyze, ready } from "./agent.mjs";
import { bridge } from "./phones.mjs";
import { answer, journal, step } from "./phone-agent.mjs";

const port = Number(process.env.SOCIAL_VISION_PORT) || 8791;
const host = "127.0.0.1:" + port;
const files = new Map([
  ["/", "index.html"],
  ["/app.mjs", "app.mjs"],
  ["/performance.mjs", "performance.mjs"],
  ["/art.mjs","art.mjs"],
  ["/board.mjs","board.mjs"],
  ["/frames.mjs", "frames.mjs"],
  ["/style.css", "style.css"],
  ["/phones", "phones.html"],
  ["/wall.mjs", "wall.mjs"],
  ["/post.mjs", "post.mjs"],
]);
import { photos, photo } from "./public/art.mjs";
for(const key of photos) files.set(photo(key),photo(key).slice(1));
const types = { png: "image/png", jpg:"image/jpeg", html: "text/html", mjs: "text/javascript", css: "text/css" };
const maxBody = 12_100_000;
let busy = false;
const phones = bridge();
const phoneRoute = /^\/phones\/([A-Za-z0-9._:-]{1,64})\/(screen\.png|tree|act|step|answer)(?:\?\d{1,16})?$/;
const stepping = new Set();
const shots = new Map();
// Several tiles and tabs may ask for the same screen at once. Share one capture.
function shot(serial) {
  const last = shots.get(serial);
  if (last && Date.now() - last.at < 700) return last.png;
  const png = phones.screenshot(serial);
  shots.set(serial, { at: Date.now(), png });
  png.catch(() => shots.delete(serial));
  return png;
}
async function readJson(req, limit) {
  if (!(Number(req.headers["content-length"]) <= limit)) throw Error("Request too large.");
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  return JSON.parse(Buffer.concat(chunks).toString("utf8"));
}

const server = createServer(
  { requestTimeout: 15000, headersTimeout: 5000 },
  async (req, res) => {
    const send = (status, body, mime = "application/json") => {
      res.writeHead(status, {
        "Content-Type": mime + "; charset=utf-8",
        "Cache-Control": "no-store",
        "X-Content-Type-Options": "nosniff",
        "Cross-Origin-Resource-Policy": "same-origin",
        "Content-Security-Policy":
          "default-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'none'",
      });
      res.end(typeof body === "string" || Buffer.isBuffer(body) ? body : JSON.stringify(body));
    };
    // Landing HTML carries no user data. Chrome can open it from an external link.
    const landing = req.method === "GET" && req.url === "/";
    if (req.headers.host !== host) return send(403, { error: "Invalid host." });
    if (
      !landing &&
      ((req.headers.origin && req.headers.origin !== "http://" + host) ||
        (req.headers["sec-fetch-site"] &&
          !["none", "same-origin"].includes(req.headers["sec-fetch-site"])))
    )
      return send(403, { error: "Local dashboard only." });
    if (req.method === "GET" && files.has(req.url)) {
      const file = files.get(req.url);
      try {
        return send(
          200,
          await readFile(new URL("./public/" + file, import.meta.url)),
          types[file.split(".").pop()],
        );
      } catch {
        return send(500, { error: "Dashboard file missing." });
      }
    }
    if (req.method === "GET" && req.url === "/status")
      return send(200, await ready());
    if (req.method === "GET" && req.url === "/phones/list") {
      try {
        return send(200, { adb: phones.available, phones: await phones.list() });
      } catch (e) {
        return send(502, { error: e.message });
      }
    }
    const phone = phoneRoute.exec(req.url);
    if (!phone && (req.method !== "POST" || req.url !== "/analyze"))
      return send(404, { error: "Unknown route." });
    if (
      req.method === "POST" &&
      (req.headers.origin !== "http://" + host ||
        req.headers["content-type"] !== "application/json")
    )
      return send(403, { error: "Use the local dashboard." });
    if (phone) {
      const [, serial, what] = phone;
      const reading = what === "screen.png" || what === "tree";
      if (req.method !== (reading ? "GET" : "POST"))
        return send(404, { error: "Unknown route." });
      const steps = what === "step" || what === "answer";
      if (steps && stepping.has(serial))
        return send(429, { error: "An agent step is already running on this phone." });
      if (steps) stepping.add(serial);
      const controller = new AbortController();
      res.on("close", () => controller.abort());
      try {
        if (what === "screen.png") return send(200, await shot(serial), "image/png");
        if (what === "tree") return send(200, await phones.tree(serial));
        const input = await readJson(req, 20000);
        if (what === "act") {
          const done = await phones.act(serial, input);
          // Typed text can be private, so the log keeps its length only.
          journal(serial, input.type === "text" ? "you: typed " + input.text.length + " characters" : "you: " + JSON.stringify(input));
          return send(200, done);
        }
        const { log, ...result } = await (what === "step" ? step : answer)(phones, serial, input, controller.signal);
        journal(serial, what === "step" ? "agent (goal: " + input.goal + "): " + log : "you were asked, " + (input.yes ? "yes: " : "no: ") + log);
        return send(200, result);
      } catch (e) {
        if (!res.destroyed)
          send(phones.available ? 400 : 503, {
            error: e instanceof SyntaxError ? "Invalid JSON." : e.message,
          });
        return;
      } finally {
        if (steps) stepping.delete(serial);
      }
    }
    if (busy)
      return send(429, { error: "The local model is busy. Retry shortly." });
    if (!(Number(req.headers["content-length"]) <= maxBody))
      return send(413, { error: "Too much media." });
    busy = true;
    const controller = new AbortController();
    res.on("close", () => controller.abort());
    try {
      const chunks = [];
      for await (const chunk of req) chunks.push(chunk);
      const input = JSON.parse(Buffer.concat(chunks).toString("utf8"));
      send(200, await analyze(input, controller.signal));
    } catch (e) {
      if (!res.destroyed)
        send(400, {
          error: e instanceof SyntaxError ? "Invalid JSON." : e.message,
        });
    } finally {
      busy = false;
    }
  },
);
server.listen(port, "127.0.0.1", () =>
  console.log("Social Vision is ready at http://" + host),
);
