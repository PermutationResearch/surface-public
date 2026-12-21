// The service customers call. A key belongs to one customer and is for one of
// two things: "tasks" gives and follows work, "approve" also answers for the
// owner. A program that only gives work cannot agree to its own steps.
import { createServer } from "node:http";
import { checkAccount, Refused } from "./store.mjs";

const MOST = 64 * 1024;
const STATUSES = ["queued", "running", "waiting", "needs_person", "paused", "done", "failed", "cancelled"];

async function readBody(req) {
  const parts = [];
  let size = 0;
  for await (const part of req) {
    size += part.length;
    if (size > MOST) throw new Refused(413, "at most 64 KB");
    parts.push(part);
  }
  if (!size) return {};
  let body;
  try {
    body = JSON.parse(Buffer.concat(parts).toString("utf8"));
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

export function checkTask(body) {
  only(body, ["id", "goal", "phone", "account", "max_steps", "max_minutes"]);
  return {
    goal: text(body.goal, "goal", 4000),
    ref: body.id === undefined ? null : text(body.id, "id", 100),
    account: body.account === undefined ? null : checkAccount(body.account),
    phone: body.phone === undefined ? null : text(body.phone, "phone", 64),
    max_steps: whole(body.max_steps ?? 200, "max_steps", 1, 5000),
    max_ms: whole(body.max_minutes ?? 60, "max_minutes", 1, 1440) * 60_000,
  };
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

export function makeServer({ store, runner, surface, log = console.error }) {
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
        const task = store.ask(customer, mine().id, what);
        runner.stopTask(task.id);
        if (what !== "resume") await runner.freeTask(task);
        runner.poke();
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
      send(200, await route(req, new URL(req.url, "http://localhost")));
    } catch (error) {
      if (error instanceof Refused) return send(error.status, { error: error.message });
      // A phone problem is the operator's to read, not the customer's.
      log(error);
      send(error.fatal === undefined ? 500 : 503, { error: error.fatal === undefined ? "something went wrong here" : "the phones cannot be reached now" });
    }
  });
}
