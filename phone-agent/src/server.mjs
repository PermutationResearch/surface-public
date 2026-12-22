// The service customers call. A key belongs to one customer and is for one of
// two things: "tasks" gives and follows work, "approve" also answers for the
// owner. A program that only gives work cannot agree to its own steps.
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { checkAccount, Refused } from "./store.mjs";

const MOST = 64 * 1024;
const MOST_SOUND = 8 * 1024 * 1024;   // About four minutes.
const PAGE = new URL("commander.html", import.meta.url);
const STATUSES = ["queued", "running", "waiting", "needs_person", "paused", "done", "failed", "cancelled"];

async function readRaw(req, most) {
  const parts = [];
  let size = 0;
  for await (const part of req) {
    size += part.length;
    if (size > most) throw new Refused(413, `at most ${most / 1024} KB`);
    parts.push(part);
  }
  return Buffer.concat(parts);
}

async function readBody(req) {
  const raw = await readRaw(req, MOST);
  if (!raw.length) return {};
  let body;
  try {
    body = JSON.parse(raw.toString("utf8"));
  } catch {
    throw new Refused(400, "the body is not JSON");
  }
  if (!body || typeof body !== "object" || Array.isArray(body)) throw new Refused(400, "the body is a JSON object");
  return body;
}

function only(body, names) {
  const odd = Object.keys(body).find((name) => !names.includes(name));
  if (odd) throw new Refused(400, `there is no ${odd} here`);
}

function text(value, name, most) {
  if (typeof value !== "string" || !value.trim() || value.length > most) throw new Refused(400, `${name} is a text of 1 to ${most} characters`);
  return value.trim();
}

function whole(value, name, low, high) {
  if (!Number.isInteger(value) || value < low || value > high) throw new Refused(400, `${name} is a whole number from ${low} to ${high}`);
  return value;
}

// What a task and an order have in common.
const work = (body) => ({
  goal: text(body.goal, "goal", 4000),
  ref: body.id === undefined ? null : text(body.id, "id", 100),
  max_steps: whole(body.max_steps ?? 200, "max_steps", 1, 5000),
  max_ms: whole(body.max_minutes ?? 60, "max_minutes", 1, 1440) * 60_000,
});

export function checkTask(body) {
  only(body, ["id", "goal", "phone", "account", "max_steps", "max_minutes"]);
  return {
    ...work(body),
    account: body.account === undefined ? null : checkAccount(body.account),
    phone: body.phone === undefined ? null : text(body.phone, "phone", 64),
  };
}

function checkOrder(body) {
  only(body, ["id", "goal", "phones", "max_steps", "max_minutes"]);
  if (body.phones !== undefined && !(Array.isArray(body.phones) && body.phones.length)) throw new Refused(400, "phones is a list of phone ids");
  return { ...work(body), phones: body.phones && [...new Set(body.phones.map((phone) => text(phone, "a phone", 64)))] };
}

const date = (ms) => new Date(ms).toISOString();

function showTask(store, task) {
  const asked = task.status === "waiting" ? store.proposal(task.id) : null;
  return {
    task: task.id, id: task.ref, goal: task.goal, status: task.status, reason: task.reason, result: task.result,
    ...(task.account && { account: task.account }),
    phone: task.serial ?? task.phone, steps: task.steps, max_steps: task.max_steps,
    minutes: Math.round(task.spent_ms / 6000) / 10, max_minutes: task.max_ms / 60_000,
    tokens: { input: task.input_tokens, output: task.output_tokens },
    created: date(task.created), updated: date(task.updated),
    ...(asked && {
      approval: {
        id: asked.id, step: asked.proposal.name, app: asked.proposal.app, seen: asked.proposal.seen,
        typed: asked.proposal.typed, picture: asked.picture && `/v1/tasks/${task.id}/approvals/${asked.id}.png`,
        until: date(task.hold_until),
      },
    }),
  };
}

// A note of the owner's, or a way that worked with the goal it worked for.
const showNote = ({ id, app, device, goal, text, created }) => ({ note: id, app, ...(goal !== null && { phones: device, goal }), text, created: date(created) });

// Every phone an order went to, and how many are at each status.
function showOrder(store, order) {
  const tasks = store.tasksOf(order.id);
  const counts = {};
  for (const { status } of tasks) counts[status] = (counts[status] ?? 0) + 1;
  return {
    order: order.id, id: order.ref, goal: order.goal, created: date(order.created), counts,
    tasks: tasks.map((task) => ({ ...showTask(store, task), doing: task.doing })),
  };
}

export function makeServer({ store, runner, surface, voice = null, log = console.error }) {
  // The phone is told before the answer goes out, but no phone waits for another.
  async function ask(customer, tasks, what) {
    const asked = tasks.map((task) => store.ask(customer, task.id, what));
    for (const task of asked) runner.stopTask(task.id);
    if (what !== "resume") await Promise.all(asked.map((task) => runner.freeTask(task)));
    runner.poke();
    return asked;
  }

  async function route(req, url) {
    const key = /^Bearer (\S{1,200})$/.exec(req.headers.authorization ?? "")?.[1];
    const who = key && store.whose(key);
    if (!who) throw new Refused(401, "send your key as: Authorization: Bearer <key>");
    const { customer, role } = who;
    const parts = url.pathname.split("/").filter(Boolean);
    const at = (method, ...shape) =>
      req.method === method && parts.length === shape.length && shape.every((part, i) => part === null || part === parts[i]);
    const mine = () => {
      const task = store.task(customer, parts[2]);
      if (!task) throw new Refused(404, "no such task");
      return task;
    };
    const query = (name, fallback) => (url.searchParams.has(name) ? Number(url.searchParams.get(name)) : fallback);

    if (at("GET", "v1", "phones")) {
      const on = new Map((await surface.phones()).map((phone) => [phone.id, phone]));
      const held = store.held();
      const bindings = new Map(store.bindings(customer).map(({ serial, account }) => [serial, account]));
      return {
        phones: store.phonesOf(customer).map((id) => ({
          ...(bindings.has(id) && { account: bindings.get(id) }),
          id, name: on.get(id)?.name ?? null, model: on.get(id)?.model ?? null, android: on.get(id)?.android ?? null,
          on: on.get(id)?.answering === true, busy: held.has(id),
        })),
      };
    }
    if (at("POST", "v1", "voice")) {
      if (!voice) throw new Refused(501, "this computer cannot turn speech into text");
      return { text: await voice(await readRaw(req, MOST_SOUND)) };
    }
    if (at("POST", "v1", "orders")) {
      const order = checkOrder(await readBody(req));
      if (!order.phones) {
        // Not those that are off: they would do it whenever they come back.
        const on = new Set((await surface.phones()).filter((phone) => phone.answering).map((phone) => phone.id));
        order.phones = store.phonesOf(customer).filter((id) => on.has(id));
        if (!order.phones.length) throw new Refused(409, "none of your phones is on");
      }
      const made = store.addOrder(customer, order);
      runner.poke();
      return showOrder(store, made);
    }
    if (at("GET", "v1", "orders"))
      return { orders: store.orders(customer).map(({ id, ref, goal, created }) => ({ order: id, id: ref, goal, created: date(created) })) };
    if (parts[1] === "orders" && parts.length >= 3) {
      const order = store.order(customer, parts[2]);
      if (!order) throw new Refused(404, "no such order");
      if (at("GET", "v1", "orders", null)) return showOrder(store, order);
      for (const what of ["pause", "resume", "cancel"])
        if (at("POST", "v1", "orders", null, what)) {
          only(await readBody(req), []);
          await ask(customer, store.tasksOf(order.id).filter((task) => store.can(task, what)), what);
          return showOrder(store, order);
        }
    }
    if (at("GET", "v1", "notes")) return { notes: store.notes(customer).map(showNote) };
    if (at("POST", "v1", "notes")) {
      const body = await readBody(req);
      only(body, ["app", "text"]);
      return showNote(store.addNote(customer, body.app, text(body.text, "text", 500)));
    }
    if (at("DELETE", "v1", "notes", null)) {
      if (!store.dropNote(customer, Number(parts[2]))) throw new Refused(404, "no such note");
      return { deleted: Number(parts[2]) };
    }
    if (at("POST", "v1", "tasks")) {
      const task = store.addTask(customer, checkTask(await readBody(req)));
      runner.poke();
      return showTask(store, task);
    }
    if (at("GET", "v1", "tasks")) {
      const status = url.searchParams.get("status");
      if (status !== null && !STATUSES.includes(status)) throw new Refused(400, "status is one of " + STATUSES.join(", "));
      const limit = whole(query("limit", 50), "limit", 1, 200);
      return { tasks: store.tasks(customer, { status, before: url.searchParams.get("before"), limit }).map((task) => showTask(store, task)) };
    }
    if (at("GET", "v1", "tasks", null)) return showTask(store, mine());
    if (at("GET", "v1", "tasks", null, "events"))
      return { events: store.events(mine().id, whole(query("after", 0), "after", 0, Number.MAX_SAFE_INTEGER)).map((event) => ({ ...event, at: date(event.at) })) };
    for (const what of ["pause", "resume", "cancel"])
      if (at("POST", "v1", "tasks", null, what)) {
        only(await readBody(req), []);
        const [task] = await ask(customer, [mine()], what);
        return showTask(store, task);
      }
    if (parts[3] === "approvals" && parts.length === 5) {
      const task = mine();
      if (req.method === "GET" && parts[4].endsWith(".png")) {
        const asked = store.proposal(task.id);
        if (asked?.id + ".png" !== parts[4] || !asked.picture) throw new Refused(404, "no such picture");
        return Buffer.from(asked.picture);
      }
      if (req.method === "POST") {
        if (role !== "approve") throw new Refused(403, "this key cannot answer for the owner, use an approve key");
        const body = await readBody(req);
        only(body, ["approve", "note"]);
        if (typeof body.approve !== "boolean") throw new Refused(400, "approve is true or false");
        const note = body.note === undefined ? null : text(body.note, "note", 1000);
        const answered = store.answer(customer, task.id, parts[4], body.approve, note);
        runner.poke();
        return showTask(store, answered);
      }
    }
    throw new Refused(404, "there is nothing here");
  }

  return createServer(async (req, res) => {
    const send = (status, body) => {
      const picture = Buffer.isBuffer(body);
      res.writeHead(status, {
        "Content-Type": picture ? "image/png" : "application/json",
        "Cache-Control": "no-store",
        "X-Content-Type-Options": "nosniff",
      });
      res.end(picture ? body : JSON.stringify(body));
    };
    try {
      const url = new URL(req.url, "http://localhost");
      if (req.method === "GET" && url.pathname === "/") {
        // The page holds nothing: it asks for a key and sends it with each request.
        res.writeHead(200, {
          "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff",
          "Content-Security-Policy": "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src blob:; frame-ancestors 'none'",
        });
        return res.end(await readFile(PAGE));
      }
      send(200, await route(req, url));
    } catch (error) {
      if (error instanceof Refused) return send(error.status, { error: error.message });
      // A phone problem is the operator's to read, not the customer's.
      log(error);
      send(error.fatal === undefined ? 500 : 503, { error: error.fatal === undefined ? "something went wrong here" : "the phones cannot be reached now" });
    }
  });
}
