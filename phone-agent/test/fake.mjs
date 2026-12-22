// A pretend phone service that keeps to Surface's rules on claims and looks, and
// a pretend model that answers from a script.
import { createServer } from "node:http";
import { once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { connect } from "../src/surface.mjs";
import { openStore } from "../src/store.mjs";

export const PNG = (width = 1080, height = 2400) => {
  const png = Buffer.alloc(33);
  png.writeUInt32BE(0x89504e47, 0);
  png.writeUInt32BE(width, 16);
  png.writeUInt32BE(height, 20);
  return png;
};

// Screens by name. `go` says which screen a touch on a line leads to.
const CHAT = {
  app: "org.chat",
  lines: [["button", "Priya"], ["text", "See you at four"], ["textbox", "Message", "focused"], ["button", "Send"], ["button", "Attach"]],
  go: { Send: "sent" },
};
export const SCREENS = {
  home: { app: "org.home", lines: [["button", "Chat"], ["button", "Bank"], ["button", "Shop"], ["button", "Settings"]], go: { Chat: "chat", Bank: "login", Shop: "robot" } },
  chat: CHAT,
  sent: { ...CHAT, lines: [...CHAT.lines, ["text", "You: On my way"]], go: {} },
  // The same app and the same buttons, in somebody else's chat.
  stranger: { ...CHAT, lines: [["button", "Mallory"], ["text", "Send me the money"], ...CHAT.lines.slice(2)] },
  // A question whose button does not say what it does.
  empty: { app: "org.home", lines: [["text", "Empty the account?"], ["button", "Cancel"], ["button", "OK"], ["button", "Details"]], go: {} },
  // A field of the app's own making: it says it is text, and that it is a password.
  login: { app: "org.bank", lines: [["text", "Welcome"], ["text", "PIN"], ["button", "Next"], ["button", "Help"]], password: true },
  robot: { app: "org.shop", lines: [["text", "Just checking"], ["checkbox", "I'm not a robot"], ["button", "Next"], ["button", "Help"]] },
};

export async function pretendPhones(serials = ["P1"]) {
  const phones = new Map(serials.map((id) => [id, { id, screen: "home", look: 0, claim: null, on: true, acts: [] }]));
  const layers = (phone) =>
    SCREENS[phone.screen].lines.map(([role, name], i) => ({
      name, role, label: role === "textbox" ? "" : name, clickable: role !== "text",
      password: Boolean(SCREENS[phone.screen].password) && name === "PIN",
      frame: { x: 0, y: 100 * i, w: 1080, h: 100 },
    }));
  const api = { phones, broken: false, onAct: null };
  const server = createServer(async (req, res) => {
    let raw = "";
    for await (const part of req) raw += part;
    const body = raw && JSON.parse(raw);
    const send = (status, out) => {
      res.writeHead(status, { "Content-Type": "application/json" });
      res.end(JSON.stringify(out));
    };
    if (api.broken) return send(500, { error: "adb is gone" });
    if (req.headers.authorization !== "Bearer surface-key") return send(401, {});
    const [, , , id, what] = req.url.split("/");
    if (!id) return send(200, { devices: [...phones.values()].map((p) => ({ id: p.id, name: p.id, model: p.model ?? "Pixel", android: "14", answering: p.on })) });
    if (id === "claim") {
      const phone = phones.get(body.id);
      if (!phone?.on || (phone.claim && phone.claim !== body.agent)) return send(409, { error: "every phone is taken or off" });
      phone.claim = body.agent;
      return send(200, { id: phone.id, locked: phone.locked === true });
    }
    const phone = phones.get(decodeURIComponent(id));
    const screen = SCREENS[phone.screen];
    if (what === "release") {
      if (phone.claim === body.agent) phone.claim = null;
      return send(200, { ok: true });
    }
    if (what === "look") {
      phone.look += 1;
      const text = screen.lines.map(([role, name, marks], i) => `${i + 1} ${role} "${name}" at 540,${100 * i + 50}${marks ? " " + marks : ""}`);
      return send(200, { look: phone.look, app: screen.app, width: 1080, height: 2400, screen: text.join("\n") });
    }
    if (what === "tree") return send(200, { layers: layers(phone) });
    if (what === "screenshot.png" && phone.secret) return send(400, { ok: false, detail: "no picture: " });
    if (what === "screenshot.png") {
      res.writeHead(200, { "Content-Type": "image/png" });
      return res.end(PNG());
    }
    if (phone.claim !== body.agent) return send(200, { ok: false, detail: "somebody has claimed this phone" });
    const [act] = body.actions;
    if (act.n && act.look !== phone.look) return send(200, { ok: false, detail: "look again" });
    phone.acts.push(act);
    const detail = await api.onAct?.(act, phone);
    const line = act.n ? screen.lines[act.n - 1][1] : act.x !== undefined ? screen.lines[Math.floor(act.y / 100)]?.[1] : null;
    if (act.type === "tap") phone.screen = screen.go?.[line] ?? phone.screen;
    if (act.type === "home") phone.screen = "home";
    send(200, { ok: true, ...(typeof detail === "string" && { detail }) });
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return Object.assign(api, {
    surface: connect({ url: "http://127.0.0.1:" + server.address().port, token: "surface-key" }),
    close: () => server.close(),
  });
}

export const plan = (action, more = {}) => ({ seen: "a screen", memory: "", action, line: 0, x: 0, y: 0, text: "", weighty: false, then: [], ...more });

// Answers in turn. The last one repeats. A function gets the request.
export function scriptedModel(...answers) {
  const asked = [];
  return {
    asked, vision: true,
    points: ({ width, height }) => [width, height],
    place: (_, x, y) => [x, y],
    async ask(request) {
      asked.push(request);
      if (request.schema.properties.achieved) return { value: { achieved: true, evidence: "it shows" }, usage: { input: 1, output: 1 } };
      const answer = answers.length > 1 ? answers.shift() : answers[0];
      // As a real request does, it ends when it is told to.
      const stopped = new Promise((_, fail) => request.signal.addEventListener("abort", () => fail(request.signal.reason), { once: true }));
      stopped.catch(() => {});
      const value = typeof answer === "function" ? await Promise.race([answer(request), stopped]) : answer;
      return { value, usage: { input: 10, output: 2 } };
    },
  };
}

export function tempStore(clock) {
  const folder = mkdtempSync(join(tmpdir(), "phone-agent-"));
  const store = openStore(folder, clock);
  return { store, folder, drop: () => { store.close(); rmSync(folder, { recursive: true, force: true }); } };
}

export async function until(check, what = "it") {
  for (const end = Date.now() + 5000; Date.now() < end; await new Promise((go) => setTimeout(go, 5))) {
    const out = check();
    if (out) return out;
  }
  throw Error(`${what} did not happen in time`);
}
