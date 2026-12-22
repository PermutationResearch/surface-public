// Everything that must survive a restart, in one SQLite file. Every question a
// customer can ask takes the customer's id, so no answer holds another's data.
import { createHash, randomBytes, randomUUID } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";

const TABLES = `
  PRAGMA journal_mode = WAL;
  PRAGMA foreign_keys = ON;
  PRAGMA busy_timeout = 5000;
  CREATE TABLE IF NOT EXISTS customers (
    id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, model TEXT, created INTEGER NOT NULL
  ) STRICT;
  CREATE TABLE IF NOT EXISTS keys (
    hash TEXT PRIMARY KEY, customer INTEGER NOT NULL REFERENCES customers, role TEXT NOT NULL, created INTEGER NOT NULL
  ) STRICT;
  CREATE TABLE IF NOT EXISTS phones (
    serial TEXT PRIMARY KEY, customer INTEGER NOT NULL REFERENCES customers
  ) STRICT;
  CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY, customer INTEGER NOT NULL REFERENCES customers, ref TEXT,
    goal TEXT NOT NULL, phone TEXT, serial TEXT,
    status TEXT NOT NULL, reason TEXT, result TEXT,
    max_steps INTEGER NOT NULL, max_ms INTEGER NOT NULL,
    steps INTEGER NOT NULL DEFAULT 0, spent_ms INTEGER NOT NULL DEFAULT 0,
    input_tokens INTEGER NOT NULL DEFAULT 0, output_tokens INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL DEFAULT '{}', hold_until INTEGER NOT NULL DEFAULT 0,
    created INTEGER NOT NULL, updated INTEGER NOT NULL, UNIQUE (customer, ref)
  ) STRICT;
  CREATE INDEX IF NOT EXISTS tasks_by_status ON tasks (status, created);
  CREATE TABLE IF NOT EXISTS events (
    n INTEGER PRIMARY KEY AUTOINCREMENT, task TEXT NOT NULL REFERENCES tasks, at INTEGER NOT NULL,
    kind TEXT NOT NULL, text TEXT NOT NULL, outcome TEXT
  ) STRICT;
  CREATE INDEX IF NOT EXISTS events_by_task ON events (task, n);
  CREATE TABLE IF NOT EXISTS approvals (
    id TEXT PRIMARY KEY, task TEXT NOT NULL REFERENCES tasks, proposal TEXT NOT NULL, picture BLOB,
    answer TEXT, note TEXT, created INTEGER NOT NULL, answered INTEGER
  ) STRICT;
  CREATE INDEX IF NOT EXISTS approvals_by_task ON approvals (task, created);
  CREATE TABLE IF NOT EXISTS orders (
    id TEXT PRIMARY KEY, customer INTEGER NOT NULL REFERENCES customers, ref TEXT,
    goal TEXT NOT NULL, created INTEGER NOT NULL, UNIQUE (customer, ref)
  ) STRICT;
  CREATE TABLE IF NOT EXISTS app_notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT, customer INTEGER NOT NULL REFERENCES customers, app TEXT NOT NULL,
    device TEXT, goal TEXT, text TEXT NOT NULL, created INTEGER NOT NULL, UNIQUE (customer, app, device, goal)
  ) STRICT;
`;
// How many ways that worked are kept for an app on one kind of phone, and how
// many notes the owner can write for one.
const MOST_WAYS = 5;
const MOST_NOTES = 20;

const hash = (key) => createHash("sha256").update(key).digest("hex");
// Where a task can go from, for each thing that may be asked of it.
const FROM = {
  pause: ["queued", "running", "waiting"],
  resume: ["paused", "needs_person"],
  cancel: ["queued", "running", "waiting", "paused", "needs_person"],
};
const can = (task, what) => FROM[what].includes(task.status);
const TO = { pause: "paused", resume: "queued", cancel: "cancelled" };

export class Refused extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

export function checkAccount(alias) {
  if (typeof alias !== "string" || !/^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,63}$/.test(alias)) {
    throw new Refused(400, "use a local account alias of 1 to 64 letters, digits, dots, underscores or dashes, starting with a letter or digit");
  }
  return alias;
}

export function openStore(folder, clock = Date.now) {
  mkdirSync(folder, { recursive: true, mode: 0o700 });
  const db = new DatabaseSync(join(folder, "tasks.db"));
  db.exec(TABLES);
  const cache = new Map();
  const sql = (text) => {
    if (!cache.has(text)) cache.set(text, db.prepare(text));
    return cache.get(text);
  };
  const all = (text, ...values) => sql(text).all(...values);
  const one = (text, ...values) => sql(text).get(...values);
  const run = (text, ...values) => sql(text).run(...values).changes;
  function together(work) {
    db.exec("BEGIN IMMEDIATE");
    try {
      const out = work();
      db.exec("COMMIT");
      return out;
    } catch (error) {
      db.exec("ROLLBACK");
      throw error;
    }
  }
  // Existing phones and queued tasks start unbound. SQLite permits multiple
  // NULLs in a unique index, retaining the shared pool for each customer.
  together(() => {
    for (const table of ["phones", "tasks"]) {
      if (!one("SELECT 1 FROM pragma_table_info(?) WHERE name = 'account'", table)) {
        db.exec(`ALTER TABLE ${table} ADD COLUMN account TEXT`);
      }
    }
    db.exec("CREATE UNIQUE INDEX IF NOT EXISTS phones_by_account ON phones (customer, account)");
    if (!one("SELECT 1 FROM pragma_table_info('tasks') WHERE name = 'part_of'")) db.exec("ALTER TABLE tasks ADD COLUMN part_of TEXT");
    db.exec("CREATE INDEX IF NOT EXISTS tasks_by_order ON tasks (part_of)");
  });
  function requireIdle(serial) {
    const busy = one(
      `SELECT id FROM tasks WHERE customer = (SELECT customer FROM phones WHERE serial = ?)
         AND (serial = ? OR phone = ?) AND status NOT IN ('done', 'failed', 'cancelled')`,
      serial, serial, serial,
    );
    if (busy) throw Error(`${serial} still has the task ${busy.id}. Cancel it first.`);
  }
  function eligible(task) {
    const wanted = task.serial ?? task.phone;
    return all(
      "SELECT serial FROM phones WHERE customer = ? AND account IS ? AND (? IS NULL OR serial = ?) ORDER BY serial",
      task.customer, task.account, wanted, wanted,
    ).map((row) => row.serial);
  }
  const say = (task, kind, text, outcome = null) =>
    sql("INSERT INTO events (task, at, kind, text, outcome) VALUES (?, ?, ?, ?, ?)").run(task, clock(), kind, text, outcome).lastInsertRowid;
  const marks = (list) => list.map(() => "?").join(",");
  // Only from a status that allows it, so a pause is never overwritten by the
  // end of the step that was going on.
  function move(id, from, to, { reason = null, result = null, hold = 0 } = {}) {
    const moved = run(
      `UPDATE tasks SET status = ?, reason = ?, result = ?, hold_until = ?, updated = ? WHERE id = ? AND status IN (${marks(from)})`,
      to, reason, result, hold, clock(), id, ...from,
    );
    if (moved) say(id, "status", to + (reason ? ": " + reason : ""));
    return moved > 0;
  }

  function enqueue(customer, { goal, phone, account, ref = null, max_steps, max_ms, order = null }) {
    const { open } = one("SELECT count(*) AS open FROM tasks WHERE customer = ? AND status NOT IN ('done', 'failed', 'cancelled')", customer);
    if (open >= 1000) throw new Refused(429, "1000 tasks are open already");
    const id = randomUUID();
    run(
      "INSERT INTO tasks (id, customer, ref, goal, phone, account, status, max_steps, max_ms, part_of, created, updated) VALUES (?, ?, ?, ?, ?, ?, 'queued', ?, ?, ?, ?, ?)",
      id, customer, ref, goal, phone, account, max_steps, max_ms, order, clock(), clock(),
    );
    say(id, "status", "queued");
    return one("SELECT * FROM tasks WHERE id = ?", id);
  }

  return {
    close: () => db.close(),
    say,
    move,

    addCustomer(name, model = null) {
      if (!/^[\w .-]{1,60}$/.test(name ?? "")) throw Error("A customer's name is 1 to 60 letters, digits, spaces, dots or dashes.");
      if (one("SELECT id FROM customers WHERE name = ?", name)) throw Error(`There already is a customer named ${name}.`);
      run("INSERT INTO customers (name, model, created) VALUES (?, ?, ?)", name, model && JSON.stringify(model), clock());
      return this.customer(name);
    },
    customer(name) {
      const found = one("SELECT * FROM customers WHERE name = ?", name ?? "");
      if (!found) throw Error(`There is no customer named ${name}.`);
      return { ...found, model: found.model && JSON.parse(found.model) };
    },
    modelOf(id) {
      const { model } = one("SELECT model FROM customers WHERE id = ?", id);
      return model && JSON.parse(model);
    },
    customers: () =>
      all("SELECT name, (SELECT group_concat(serial, ', ') FROM phones WHERE customer = customers.id) AS phones FROM customers ORDER BY name"),
    // A phone belongs to one customer: it holds that customer's accounts.
    givePhone(customer, serial) {
      if (!/^[\w.:-]{1,64}$/.test(serial ?? "")) throw Error("That is not a phone's id.");
      const owner = one("SELECT name FROM phones JOIN customers ON customers.id = customer WHERE serial = ?", serial);
      if (owner) throw Error(`${serial} belongs to ${owner.name}. Take it back first.`);
      run("INSERT INTO phones (serial, customer) VALUES (?, ?)", serial, customer.id);
    },
    takePhone(serial) {
      return together(() => {
        requireIdle(serial);
        if (one("SELECT 1 FROM phones WHERE serial = ? AND account IS NOT NULL", serial)) throw Error("Unbind the account first.");
        if (!run("DELETE FROM phones WHERE serial = ?", serial)) throw Error(`${serial} belongs to nobody.`);
      });
    },
    bindAccount(customer, alias, serial) {
      checkAccount(alias);
      return together(() => {
        const phone = one("SELECT account FROM phones WHERE serial = ? AND customer = ?", serial, customer.id);
        if (!phone) throw new Refused(404, "you have no such phone");
        if (phone.account || one("SELECT 1 FROM phones WHERE customer = ? AND account = ?", customer.id, alias)) {
          throw new Refused(409, "phone or account already bound");
        }
        requireIdle(serial);
        run("UPDATE phones SET account = ? WHERE serial = ? AND customer = ?", alias, serial, customer.id);
      });
    },
    unbindAccount(customer, alias) {
      checkAccount(alias);
      return together(() => {
        const phone = one("SELECT serial FROM phones WHERE customer = ? AND account = ?", customer.id, alias);
        if (!phone) throw new Refused(404, "you have no such account");
        requireIdle(phone.serial);
        run("UPDATE phones SET account = NULL WHERE customer = ? AND account = ?", customer.id, alias);
      });
    },
    bindings: (customer) => all("SELECT account, serial FROM phones WHERE customer = ? AND account IS NOT NULL ORDER BY account", customer),
    eligible,
    phonesOf: (customer) => all("SELECT serial FROM phones WHERE customer = ? ORDER BY serial", customer).map((row) => row.serial),

    // Only the hash is kept, so the key is seen once.
    addKey(customer, role) {
      if (!["tasks", "approve"].includes(role)) throw Error("A key is for tasks or approve.");
      const key = `pa_${role}_${randomBytes(32).toString("base64url")}`;
      run("INSERT INTO keys (hash, customer, role, created) VALUES (?, ?, ?, ?)", hash(key), customer.id, role, clock());
      return key;
    },
    dropKeys: (customer, role) => run("DELETE FROM keys WHERE customer = ? AND role = ?", customer.id, role),
    whose: (key) => one("SELECT customer, role FROM keys WHERE hash = ?", hash(key)),

    addTask(customer, { goal, phone = null, account = null, ref = null, max_steps, max_ms }) {
      return together(() => {
        if (account !== null) checkAccount(account);
        const known = ref && one("SELECT * FROM tasks WHERE customer = ? AND ref = ?", customer, ref);
        if (known) {
          // Account-only requests acquire a phone at enqueue time. Retrying the
          // same request must return its original task even after completion.
          const samePhone = known.phone === phone || (account !== null && phone === null);
          if (known.goal !== goal || known.account !== account || !samePhone) {
            throw new Refused(409, "another task already has this id");
          }
          return known;
        }
        if (phone !== null) {
          const requested = one("SELECT account FROM phones WHERE serial = ? AND customer = ?", phone, customer);
          if (!requested) throw new Refused(404, "you have no such phone");
          if (requested.account !== account) throw new Refused(409, "the phone and account do not match");
        } else if (account !== null) {
          const bound = one("SELECT serial FROM phones WHERE customer = ? AND account = ?", customer, account);
          if (!bound) throw new Refused(404, "you have no such account");
          phone = bound.serial;
        }
        return enqueue(customer, { goal, phone, account, ref, max_steps, max_ms });
      });
    },
    // One goal for many phones: a task of its own for each, all or none.
    addOrder(customer, { goal, ref = null, phones, max_steps, max_ms }) {
      return together(() => {
        const known = ref && one("SELECT * FROM orders WHERE customer = ? AND ref = ?", customer, ref);
        if (known) {
          if (known.goal !== goal) throw new Refused(409, "another order already has this id");
          return known;
        }
        const id = randomUUID();
        run("INSERT INTO orders (id, customer, ref, goal, created) VALUES (?, ?, ?, ?, ?)", id, customer, ref, goal, clock());
        for (const phone of phones) {
          const mine = one("SELECT account FROM phones WHERE serial = ? AND customer = ?", phone, customer);
          if (!mine) throw new Refused(404, `you have no phone ${phone}`);
          enqueue(customer, { goal, phone, account: mine.account, max_steps, max_ms, order: id });
        }
        return this.order(customer, id);
      });
    },
    order: (customer, id) => one("SELECT * FROM orders WHERE id = ? AND customer = ?", id, customer),
    orders: (customer, limit = 20) => all("SELECT * FROM orders WHERE customer = ? ORDER BY rowid DESC LIMIT ?", customer, limit),
    // With the last step of each, for whoever watches them all.
    tasksOf: (order) =>
      all("SELECT *, (SELECT text FROM events WHERE task = tasks.id AND kind = 'step' ORDER BY n DESC LIMIT 1) AS doing FROM tasks WHERE part_of = ? ORDER BY phone", order),
    task: (customer, id) => one("SELECT * FROM tasks WHERE id = ? AND customer = ?", id, customer),
    tasks: (customer, { status = null, before = null, limit = 50 }) =>
      all(
        "SELECT * FROM tasks WHERE customer = ?1 AND (?2 IS NULL OR status = ?2) AND (?3 IS NULL OR rowid < (SELECT rowid FROM tasks WHERE id = ?3 AND customer = ?1)) ORDER BY rowid DESC LIMIT ?4",
        customer, status, before, limit,
      ),
    events: (task, after = 0, limit = 200) =>
      all("SELECT n, at, kind, text, outcome FROM events WHERE task = ? AND n > ? ORDER BY n LIMIT ?", task, after, limit),
    can,
    ask(customer, id, what) {
      return together(() => {
        const task = this.task(customer, id);
        if (!task) throw new Refused(404, "no such task");
        if (!move(id, FROM[what], TO[what])) throw new Refused(409, `a task that is ${task.status} cannot ${what}`);
        // What was proposed has to be looked at afresh.
        run("UPDATE approvals SET answer = 'withdrawn', answered = ? WHERE task = ? AND (answer IS NULL OR answer = 'yes')", clock(), id);
        return this.task(customer, id);
      });
    },

    // What the model is told while an app is in front. The owner writes a note,
    // for every phone. A way that worked is kept by the runner, for the kind of
    // phone it worked on, as the same app has other menus on another.
    addNote(customer, app, text) {
      if (typeof app !== "string" || !/^[A-Za-z][\w-]*(\.[\w-]+)+$/.test(app) || app.length > 200) throw new Refused(400, "app is a package name, such as com.whatsapp");
      return together(() => {
        const { count } = one("SELECT count(*) AS count FROM app_notes WHERE customer = ? AND app = ? AND goal IS NULL", customer, app);
        if (count >= MOST_NOTES) throw new Refused(409, `${app} has ${MOST_NOTES} notes already, delete one first`);
        run("INSERT INTO app_notes (customer, app, text, created) VALUES (?, ?, ?, ?)", customer, app, text, clock());
        return one("SELECT * FROM app_notes WHERE id = last_insert_rowid()");
      });
    },
    notes: (customer) => all("SELECT * FROM app_notes WHERE customer = ? ORDER BY app, id", customer),
    notesFor: (customer, app, device) =>
      all("SELECT goal, text FROM app_notes WHERE customer = ? AND app = ? AND (goal IS NULL OR device = ?) ORDER BY id", customer, app, device),
    dropNote: (customer, id) => run("DELETE FROM app_notes WHERE id = ? AND customer = ?", id, customer) > 0,
    learn(customer, device, goal, ways) {
      together(() => {
        for (const [app, text] of ways) {
          run("DELETE FROM app_notes WHERE customer = ? AND app = ? AND device = ? AND goal = ?", customer, app, device, goal);
          run("INSERT INTO app_notes (customer, app, device, goal, text, created) VALUES (?, ?, ?, ?, ?, ?)", customer, app, device, goal, text, clock());
          run(
            `DELETE FROM app_notes WHERE customer = ?1 AND app = ?2 AND device = ?3 AND goal IS NOT NULL AND id NOT IN
               (SELECT id FROM app_notes WHERE customer = ?1 AND app = ?2 AND device = ?3 AND goal IS NOT NULL ORDER BY id DESC LIMIT ?4)`,
            customer, app, device, MOST_WAYS,
          );
        }
      });
    },

    // For the runner, which works for every customer.
    get: (id) => one("SELECT * FROM tasks WHERE id = ?", id),
    queued: () =>
      all(`SELECT * FROM tasks WHERE status = 'queued'
           ORDER BY (SELECT count(*) FROM tasks AS t WHERE t.customer = tasks.customer AND t.status = 'running'), created, rowid`),
    held: () =>
      new Set(all("SELECT serial FROM tasks WHERE serial IS NOT NULL AND (status = 'running' OR hold_until > ?)", clock()).map((row) => row.serial)),
    holding: () => all("SELECT * FROM tasks WHERE status IN ('waiting', 'needs_person') AND hold_until > 0"),
    letGo: (id) => run("UPDATE tasks SET hold_until = 0 WHERE id = ?", id),
    start: (id, serial) =>
      together(() => {
        // A CLI binding can change while the asynchronous Surface claim is pending.
        const task = one("SELECT * FROM tasks WHERE id = ? AND status = 'queued'", id);
        if (!task || !eligible(task).includes(serial)) return false;
        run("UPDATE tasks SET serial = ? WHERE id = ?", serial, id);
        return move(id, ["queued"], "running");
      }),
    stuck: (id, reason) => run("UPDATE tasks SET reason = ? WHERE id = ? AND status = 'queued' AND reason IS NOT ?", reason, id, reason),
    // The tasks a stopped program left behind go on from their last step.
    recover: () => all("SELECT id FROM tasks WHERE status = 'running'").map(({ id }) => move(id, ["running"], "queued", { reason: "the program was restarted" })).length,
    past: (id, limit = 30) =>
      all("SELECT kind, text, outcome FROM events WHERE task = ? AND kind IN ('step', 'owner') ORDER BY n DESC LIMIT ?", id, limit).reverse(),
    outcome: (n, outcome) => run("UPDATE events SET outcome = ? WHERE n = ?", outcome, n),
    spend: (id, { state, usage, ms, steps }) =>
      run(
        "UPDATE tasks SET state = ?, input_tokens = input_tokens + ?, output_tokens = output_tokens + ?, spent_ms = spent_ms + ?, steps = steps + ?, updated = ? WHERE id = ?",
        JSON.stringify(state), usage.input, usage.output, Math.round(ms), steps, clock(), id,
      ),

    propose(id, proposal, picture, hold) {
      return together(() => {
        if (!move(id, ["running"], "waiting", { reason: proposal.name, hold })) return false;
        run("INSERT INTO approvals (id, task, proposal, picture, created) VALUES (?, ?, ?, ?, ?)", randomUUID(), id, JSON.stringify(proposal), picture, clock());
        return true;
      });
    },
    proposal(task) {
      const row = one("SELECT * FROM approvals WHERE task = ? AND answer IS NULL", task);
      return row && { ...row, proposal: JSON.parse(row.proposal) };
    },
    answer(customer, task, id, yes, note) {
      return together(() => {
        const row = this.task(customer, task) && one("SELECT * FROM approvals WHERE id = ? AND task = ?", id, task);
        if (!row) throw new Refused(404, "no such approval");
        if (row.answer || !move(task, ["waiting"], "queued")) throw new Refused(409, "this was answered or withdrawn already");
        run("UPDATE approvals SET answer = ?, note = ?, answered = ? WHERE id = ?", yes ? "yes" : "no", note, clock(), id);
        const { name } = JSON.parse(row.proposal);
        say(task, "owner", `the owner was asked about: ${name}`, (yes ? "they agreed" : "they said no, do not do it") + (note ? ", and said: " + note : ""));
        return this.task(customer, task);
      });
    },
    // A yes counts once. It is used up before the phone is touched, so that a
    // crash in between can lose the step but never do it twice.
    approved(task) {
      const row = one("SELECT id, proposal FROM approvals WHERE task = ? AND answer = 'yes'", task);
      return row && { id: row.id, ...JSON.parse(row.proposal) };
    },
    useUp: (id) => run("UPDATE approvals SET answer = 'used' WHERE id = ? AND answer = 'yes'", id) > 0,
  };
}

// Held for as long as the program lives, however it ends.
export function lockFolder(folder) {
  mkdirSync(folder, { recursive: true, mode: 0o700 });
  const db = new DatabaseSync(join(folder, "running.lock"));
  try {
    db.exec("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE;");
  } catch {
    db.close();
    throw Error(`Another phone-agent already works from ${folder}.`);
  }
  return () => db.close();
}
