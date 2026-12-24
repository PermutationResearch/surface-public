//! Everything that must survive a restart, in one SQLite file. Every question a
//! customer can ask takes the customer's id, so no answer holds another's data.
use crate::{
    lock,
    screen::{asks, pattern},
    step::Usage,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use regex::Regex;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row, ToSql};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fmt, fs, io,
    path::Path,
    sync::{LazyLock, Mutex},
    time::SystemTime,
};

const TABLES: &str = "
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
";
/// How many ways that worked are kept for an app on one kind of phone, and how
/// many notes the owner can write for one.
const MOST_WAYS: i64 = 5;
const MOST_NOTES: i64 = 20;
const OPEN: &str = "status NOT IN ('done', 'failed', 'cancelled')";

/// Why something was not done. With a status it is for the one who asked, who
/// did something wrong. Without, it is for the operator.
#[derive(Debug, PartialEq)]
pub struct Refused {
    pub status: Option<u16>,
    pub message: String,
}

impl Refused {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        let message = message.into();
        Refused {
            status: Some(status),
            message,
        }
    }
}

fn wrong(message: impl Into<String>) -> Refused {
    let message = message.into();
    Refused {
        status: None,
        message,
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

macro_rules! from {
    ($($error:ty),*) => {$(
        impl From<$error> for Refused {
            fn from(error: $error) -> Self {
                wrong(error.to_string())
            }
        }
    )*};
}
from!(
    rusqlite::Error,
    serde_json::Error,
    io::Error,
    getrandom::Error
);

pub type Result<T, E = Refused> = std::result::Result<T, E>;

/// Something that can be asked of a task.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Pause,
    Resume,
    Cancel,
}

impl Ask {
    pub const ALL: [Ask; 3] = [Ask::Pause, Ask::Resume, Ask::Cancel];

    pub fn name(self) -> &'static str {
        match self {
            Ask::Pause => "pause",
            Ask::Resume => "resume",
            Ask::Cancel => "cancel",
        }
    }

    /// Where a task can go from.
    fn from(self) -> &'static [&'static str] {
        match self {
            Ask::Pause => &["queued", "running", "waiting"],
            Ask::Resume => &["paused", "needs_person"],
            Ask::Cancel => &["queued", "running", "waiting", "paused", "needs_person"],
        }
    }

    fn to(self) -> &'static str {
        match self {
            Ask::Pause => "paused",
            Ask::Resume => "queued",
            Ask::Cancel => "cancelled",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Customer {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub customer: i64,
    pub reference: Option<String>,
    pub goal: String,
    pub phone: Option<String>,
    pub serial: Option<String>,
    pub account: Option<String>,
    pub status: String,
    pub reason: Option<String>,
    pub result: Option<String>,
    pub max_steps: i64,
    pub max_ms: i64,
    pub steps: i64,
    pub spent_ms: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub state: String,
    pub hold_until: i64,
    pub created: i64,
    pub updated: i64,
}

fn task(row: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get("id")?,
        customer: row.get("customer")?,
        reference: row.get("ref")?,
        goal: row.get("goal")?,
        phone: row.get("phone")?,
        serial: row.get("serial")?,
        account: row.get("account")?,
        status: row.get("status")?,
        reason: row.get("reason")?,
        result: row.get("result")?,
        max_steps: row.get("max_steps")?,
        max_ms: row.get("max_ms")?,
        steps: row.get("steps")?,
        spent_ms: row.get("spent_ms")?,
        input_tokens: row.get("input_tokens")?,
        output_tokens: row.get("output_tokens")?,
        state: row.get("state")?,
        hold_until: row.get("hold_until")?,
        created: row.get("created")?,
        updated: row.get("updated")?,
    })
}

/// What somebody wants done, checked already.
#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    pub goal: String,
    pub reference: Option<String>,
    pub max_steps: i64,
    pub max_ms: i64,
}

#[derive(Clone, Debug)]
pub struct Order {
    pub id: String,
    pub reference: Option<String>,
    pub goal: String,
    pub created: i64,
}

fn order(row: &Row) -> rusqlite::Result<Order> {
    Ok(Order {
        id: row.get("id")?,
        reference: row.get("ref")?,
        goal: row.get("goal")?,
        created: row.get("created")?,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: i64,
    pub app: String,
    /// The kind of phone and the goal that a way worked for. A note that the
    /// owner wrote has neither.
    pub device: Option<String>,
    pub goal: Option<String>,
    pub text: String,
    pub created: i64,
}

fn note(row: &Row) -> rusqlite::Result<Note> {
    Ok(Note {
        id: row.get("id")?,
        app: row.get("app")?,
        device: row.get("device")?,
        goal: row.get("goal")?,
        text: row.get("text")?,
        created: row.get("created")?,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub n: i64,
    pub at: i64,
    pub kind: String,
    pub text: String,
    pub outcome: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Asked {
    pub id: String,
    pub proposal: Value,
    /// Whether there is a picture of the screen it is about.
    pub picture: bool,
}

pub fn check_account(alias: &str) -> Result<()> {
    static ALIAS: LazyLock<Regex> = LazyLock::new(|| pattern("^[a-zA-Z0-9][a-zA-Z0-9_.-]{0,63}$"));
    match ALIAS.is_match(alias) {
        true => Ok(()),
        false => Err(Refused::new(400, "use a local account alias of 1 to 64 letters, digits, dots, underscores or dashes, starting with a letter or digit")),
    }
}

fn hash(key: &str) -> String {
    Sha256::digest(key)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn new_id() -> Result<String> {
    let mut b = [0; 16];
    getrandom::fill(&mut b)?;
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok([
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-"))
}

pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |time| time.as_millis() as i64)
}

pub fn make_folder(folder: &Path) -> io::Result<()> {
    let mut maker = fs::DirBuilder::new();
    maker.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    maker.create(folder)
}

/// Held for as long as the program lives, however it ends.
pub fn lock_folder(folder: &Path) -> Result<Connection> {
    make_folder(folder)?;
    let db = Connection::open(folder.join("running.lock"))?;
    match db.execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE;") {
        Ok(()) => Ok(db),
        Err(_) => Err(wrong(format!(
            "Another Surface agent already works from {}.",
            folder.display()
        ))),
    }
}

type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

pub struct Store {
    db: Mutex<Connection>,
    clock: Clock,
}

/// The open database, with the time it is.
struct Db<'a> {
    db: &'a Connection,
    now: i64,
}

impl Db<'_> {
    fn all<T>(
        &self,
        sql: &str,
        values: &[&dyn ToSql],
        read: fn(&Row) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let mut statement = self.db.prepare_cached(sql)?;
        let rows = statement
            .query_map(values, read)?
            .collect::<rusqlite::Result<_>>();
        Ok(rows?)
    }

    fn one<T>(
        &self,
        sql: &str,
        values: &[&dyn ToSql],
        read: fn(&Row) -> rusqlite::Result<T>,
    ) -> Result<Option<T>> {
        Ok(self
            .db
            .prepare_cached(sql)?
            .query_row(values, read)
            .optional()?)
    }

    fn has(&self, sql: &str, values: &[&dyn ToSql]) -> Result<bool> {
        Ok(self.db.prepare_cached(sql)?.exists(values)?)
    }

    fn run(&self, sql: &str, values: &[&dyn ToSql]) -> Result<usize> {
        Ok(self.db.prepare_cached(sql)?.execute(values)?)
    }

    fn say(&self, task: &str, kind: &str, text: &str, outcome: Option<&str>) -> Result<i64> {
        self.run(
            "INSERT INTO events (task, at, kind, text, outcome) VALUES (?, ?, ?, ?, ?)",
            params![task, self.now, kind, text, outcome],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    /// Only from a status that allows it, so a pause is never overwritten by the
    /// end of the step that was going on.
    fn go(&self, id: &str, from: &[&str], to: &str, end: End) -> Result<bool> {
        let marks = vec!["?"; from.len()].join(",");
        let sql = format!("UPDATE tasks SET status = ?, reason = ?, result = ?, hold_until = ?, updated = ? WHERE id = ? AND status IN ({marks})");
        let first: &[&dyn ToSql] = params![to, end.reason, end.result, end.hold, self.now, id];
        let values = first
            .iter()
            .copied()
            .chain(from.iter().map(|status| status as &dyn ToSql));
        let moved = self
            .db
            .prepare_cached(&sql)?
            .execute(params_from_iter(values))?
            > 0;
        if moved {
            let why = end
                .reason
                .map(|reason| format!(": {reason}"))
                .unwrap_or_default();
            self.say(id, "status", &format!("{to}{why}"), None)?;
        }
        Ok(moved)
    }

    /// What was proposed has to be looked at afresh. Its picture is of no more use.
    fn withdraw(&self, id: &str) -> Result<()> {
        self.run(
            "UPDATE approvals SET answer = 'withdrawn', answered = ?, picture = NULL WHERE task = ? AND (answer IS NULL OR answer = 'yes')",
            params![self.now, id],
        )?;
        Ok(())
    }

    fn task(&self, customer: i64, id: &str) -> Result<Option<Task>> {
        self.one(
            "SELECT * FROM tasks WHERE id = ? AND customer = ?",
            params![id, customer],
            task,
        )
    }

    fn require_idle(&self, serial: &str) -> Result<()> {
        let sql = format!(
            "SELECT id FROM tasks WHERE customer = (SELECT customer FROM phones WHERE serial = ?1)
               AND (serial = ?1 OR phone = ?1) AND {OPEN}"
        );
        match self.one(&sql, params![serial], |row| row.get::<_, String>(0))? {
            Some(busy) => Err(wrong(format!(
                "{serial} still has the task {busy}. Cancel it first."
            ))),
            None => Ok(()),
        }
    }

    fn eligible(&self, task: &Task) -> Result<Vec<String>> {
        let wanted = task.serial.as_ref().or(task.phone.as_ref());
        self.all(
            "SELECT serial FROM phones WHERE customer = ?1 AND account IS ?2 AND (?3 IS NULL OR serial = ?3) ORDER BY serial",
            params![task.customer, task.account, wanted],
            |row| row.get(0),
        )
    }

    fn enqueue(
        &self,
        customer: i64,
        work: &Work,
        phone: Option<&str>,
        account: Option<&str>,
        order: Option<&str>,
    ) -> Result<Task> {
        let open = self.one(
            &format!("SELECT count(*) FROM tasks WHERE customer = ? AND {OPEN}"),
            params![customer],
            |row| row.get::<_, i64>(0),
        )?;
        if open.is_some_and(|open| open >= 1000) {
            return Err(Refused::new(429, "1000 tasks are open already"));
        }
        let id = new_id()?;
        // An order's own name for its work is not that of each task.
        let reference = work.reference.as_ref().filter(|_| order.is_none());
        self.run(
            "INSERT INTO tasks (id, customer, ref, goal, phone, account, status, max_steps, max_ms, part_of, created, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', ?7, ?8, ?9, ?10, ?10)",
            params![id, customer, reference, work.goal, phone, account, work.max_steps, work.max_ms, order, self.now],
        )?;
        self.say(&id, "status", "queued", None)?;
        self.task(customer, &id)?
            .ok_or_else(|| wrong("the task was not kept"))
    }
}

/// How a task ends, or stops for a while.
#[derive(Clone, Copy, Default)]
pub struct End<'a> {
    pub reason: Option<&'a str>,
    pub result: Option<&'a str>,
    pub hold: i64,
}

impl Store {
    pub fn open(folder: &Path) -> Result<Store> {
        Store::with_clock(folder, Box::new(now))
    }

    pub fn with_clock(folder: &Path, clock: Clock) -> Result<Store> {
        make_folder(folder)?;
        let db = Connection::open(folder.join("tasks.db"))?;
        db.set_prepared_statement_cache_capacity(100);
        db.execute_batch(TABLES)?;
        let store = Store {
            db: Mutex::new(db),
            clock,
        };
        // Existing phones and queued tasks start unbound. SQLite permits multiple
        // NULLs in a unique index, retaining the shared pool for each customer.
        store.together(|db| {
            for (table, column) in [
                ("phones", "account"),
                ("tasks", "account"),
                ("tasks", "part_of"),
            ] {
                if !db.has(
                    "SELECT 1 FROM pragma_table_info(?) WHERE name = ?",
                    params![table, column],
                )? {
                    db.db
                        .execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT"))?;
                }
            }
            db.db.execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS phones_by_account ON phones (customer, account);
                 CREATE INDEX IF NOT EXISTS tasks_by_order ON tasks (part_of);",
            )?;
            Ok(())
        })?;
        Ok(store)
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    fn with<T>(&self, work: impl FnOnce(&Db) -> Result<T>) -> Result<T> {
        let db = lock(&self.db);
        work(&Db {
            db: &db,
            now: self.now(),
        })
    }

    /// All of it happens, or none.
    fn together<T>(&self, work: impl FnOnce(&Db) -> Result<T>) -> Result<T> {
        self.with(|db| {
            db.db.execute_batch("BEGIN IMMEDIATE")?;
            let out = work(db).and_then(|out| {
                db.db.execute_batch("COMMIT")?;
                Ok(out)
            });
            if out.is_err() {
                db.db.execute_batch("ROLLBACK")?;
            }
            out
        })
    }

    pub fn say(&self, task: &str, kind: &str, text: &str, outcome: Option<&str>) -> Result<i64> {
        self.with(|db| db.say(task, kind, text, outcome))
    }

    pub fn go(&self, id: &str, from: &[&str], to: &str, end: End) -> Result<bool> {
        self.together(|db| db.go(id, from, to, end))
    }

    pub fn add_customer(&self, name: &str, model: Option<&Value>) -> Result<Customer> {
        static NAME: LazyLock<Regex> = LazyLock::new(|| pattern("^[A-Za-z0-9_ .-]{1,60}$"));
        if !NAME.is_match(name) {
            return Err(wrong(
                "A customer's name is 1 to 60 letters, digits, spaces, dots or dashes.",
            ));
        }
        self.together(|db| {
            if db.has("SELECT 1 FROM customers WHERE name = ?", params![name])? {
                return Err(wrong(format!("There already is a customer named {name}.")));
            }
            let model = model.map(Value::to_string);
            db.run(
                "INSERT INTO customers (name, model, created) VALUES (?, ?, ?)",
                params![name, model, db.now],
            )?;
            Ok(())
        })?;
        self.customer(name)
    }

    pub fn customer(&self, name: &str) -> Result<Customer> {
        let read = |row: &Row| {
            Ok(Customer {
                id: row.get(0)?,
                name: row.get(1)?,
            })
        };
        self.with(|db| {
            db.one(
                "SELECT id, name FROM customers WHERE name = ?",
                params![name],
                read,
            )
        })?
        .ok_or_else(|| wrong(format!("There is no customer named {name}.")))
    }

    pub fn model_of(&self, customer: i64) -> Result<Option<Value>> {
        let read = |row: &Row| row.get::<_, Option<String>>(0);
        let model = self.with(|db| {
            db.one(
                "SELECT model FROM customers WHERE id = ?",
                params![customer],
                read,
            )
        })?;
        Ok(model
            .flatten()
            .map(|model| serde_json::from_str(&model))
            .transpose()?)
    }

    /// Their names, each with the phones they have.
    pub fn customers(&self) -> Result<Vec<(String, Option<String>)>> {
        self.with(|db| {
            db.all(
                "SELECT name, (SELECT group_concat(serial, ', ') FROM phones WHERE customer = customers.id) FROM customers ORDER BY name",
                &[],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
    }

    /// A phone belongs to one customer: it holds that customer's accounts.
    pub fn give_phone(&self, customer: &Customer, serial: &str) -> Result<()> {
        static SERIAL: LazyLock<Regex> = LazyLock::new(|| pattern("^[A-Za-z0-9_.:-]{1,64}$"));
        if !SERIAL.is_match(serial) {
            return Err(wrong("That is not a phone's id."));
        }
        self.together(|db| {
            let sql = "SELECT name FROM phones JOIN customers ON customers.id = customer WHERE serial = ?";
            if let Some(owner) = db.one(sql, params![serial], |row| row.get::<_, String>(0))? {
                return Err(wrong(format!("{serial} belongs to {owner}. Take it back first.")));
            }
            db.run("INSERT INTO phones (serial, customer) VALUES (?, ?)", params![serial, customer.id])?;
            Ok(())
        })
    }

    pub fn take_phone(&self, serial: &str) -> Result<()> {
        self.together(|db| {
            db.require_idle(serial)?;
            if db.has(
                "SELECT 1 FROM phones WHERE serial = ? AND account IS NOT NULL",
                params![serial],
            )? {
                return Err(wrong("Unbind the account first."));
            }
            match db.run("DELETE FROM phones WHERE serial = ?", params![serial])? {
                0 => Err(wrong(format!("{serial} belongs to nobody."))),
                _ => Ok(()),
            }
        })
    }

    pub fn bind_account(&self, customer: &Customer, alias: &str, serial: &str) -> Result<()> {
        check_account(alias)?;
        self.together(|db| {
            let sql = "SELECT account FROM phones WHERE serial = ? AND customer = ?";
            let bound = db
                .one(sql, params![serial, customer.id], |row| {
                    row.get::<_, Option<String>>(0)
                })?
                .ok_or_else(|| Refused::new(404, "you have no such phone"))?;
            if bound.is_some()
                || db.has(
                    "SELECT 1 FROM phones WHERE customer = ? AND account = ?",
                    params![customer.id, alias],
                )?
            {
                return Err(Refused::new(409, "phone or account already bound"));
            }
            db.require_idle(serial)?;
            db.run(
                "UPDATE phones SET account = ? WHERE serial = ? AND customer = ?",
                params![alias, serial, customer.id],
            )?;
            Ok(())
        })
    }

    pub fn unbind_account(&self, customer: &Customer, alias: &str) -> Result<()> {
        check_account(alias)?;
        self.together(|db| {
            let sql = "SELECT serial FROM phones WHERE customer = ? AND account = ?";
            let serial = db
                .one(sql, params![customer.id, alias], |row| {
                    row.get::<_, String>(0)
                })?
                .ok_or_else(|| Refused::new(404, "you have no such account"))?;
            db.require_idle(&serial)?;
            db.run(
                "UPDATE phones SET account = NULL WHERE customer = ? AND account = ?",
                params![customer.id, alias],
            )?;
            Ok(())
        })
    }

    /// Each account with its phone.
    pub fn bindings(&self, customer: i64) -> Result<Vec<(String, String)>> {
        let sql = "SELECT account, serial FROM phones WHERE customer = ? AND account IS NOT NULL ORDER BY account";
        self.with(|db| db.all(sql, params![customer], |row| Ok((row.get(0)?, row.get(1)?))))
    }

    pub fn eligible(&self, task: &Task) -> Result<Vec<String>> {
        self.with(|db| db.eligible(task))
    }

    pub fn phones_of(&self, customer: i64) -> Result<Vec<String>> {
        let sql = "SELECT serial FROM phones WHERE customer = ? ORDER BY serial";
        self.with(|db| db.all(sql, params![customer], |row| row.get(0)))
    }

    /// Only the hash is kept, so the key is seen once.
    pub fn add_key(&self, customer: &Customer, role: &str) -> Result<String> {
        if !["tasks", "approve"].contains(&role) {
            return Err(wrong("A key is for tasks or approve."));
        }
        let mut secret = [0; 32];
        getrandom::fill(&mut secret)?;
        let key = format!("pa_{role}_{}", URL_SAFE_NO_PAD.encode(secret));
        self.with(|db| {
            db.run(
                "INSERT INTO keys (hash, customer, role, created) VALUES (?, ?, ?, ?)",
                params![hash(&key), customer.id, role, db.now],
            )
        })?;
        Ok(key)
    }

    pub fn drop_keys(&self, customer: &Customer, role: &str) -> Result<usize> {
        self.with(|db| {
            db.run(
                "DELETE FROM keys WHERE customer = ? AND role = ?",
                params![customer.id, role],
            )
        })
    }

    /// The customer a key belongs to, and what it is for.
    pub fn whose(&self, key: &str) -> Result<Option<(i64, String)>> {
        let sql = "SELECT customer, role FROM keys WHERE hash = ?";
        self.with(|db| {
            db.one(sql, params![hash(key)], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
        })
    }

    pub fn add_task(
        &self,
        customer: i64,
        work: &Work,
        phone: Option<&str>,
        account: Option<&str>,
    ) -> Result<Task> {
        account.map(check_account).transpose()?;
        self.together(|db| {
            if let Some(reference) = &work.reference {
                let sql = "SELECT * FROM tasks WHERE customer = ? AND ref = ?";
                if let Some(known) = db.one(sql, params![customer, reference], task)? {
                    // Account-only requests acquire a phone at enqueue time. Retrying the
                    // same request must return its original task even after completion.
                    let same_phone =
                        known.phone.as_deref() == phone || (account.is_some() && phone.is_none());
                    if known.goal != work.goal || known.account.as_deref() != account || !same_phone
                    {
                        return Err(Refused::new(409, "another task already has this id"));
                    }
                    return Ok(known);
                }
            }
            let mut phone = phone.map(str::to_owned);
            if let Some(serial) = &phone {
                let sql = "SELECT account FROM phones WHERE serial = ? AND customer = ?";
                let bound = db
                    .one(sql, params![serial, customer], |row| {
                        row.get::<_, Option<String>>(0)
                    })?
                    .ok_or_else(|| Refused::new(404, "you have no such phone"))?;
                if bound.as_deref() != account {
                    return Err(Refused::new(409, "the phone and account do not match"));
                }
            } else if let Some(account) = account {
                let sql = "SELECT serial FROM phones WHERE customer = ? AND account = ?";
                let serial = db.one(sql, params![customer, account], |row| row.get(0))?;
                phone = Some(serial.ok_or_else(|| Refused::new(404, "you have no such account"))?);
            }
            db.enqueue(customer, work, phone.as_deref(), account, None)
        })
    }

    /// One goal for many phones: a task of its own for each, all or none. In the
    /// goal, `{phone}` is the name of the phone it goes to.
    pub fn add_order(&self, customer: i64, work: &Work, phones: &[String]) -> Result<Order> {
        self.together(|db| {
            if let Some(reference) = &work.reference {
                let sql = "SELECT * FROM orders WHERE customer = ? AND ref = ?";
                if let Some(known) = db.one(sql, params![customer, reference], order)? {
                    return match known.goal == work.goal {
                        true => Ok(known),
                        false => Err(Refused::new(409, "another order already has this id")),
                    };
                }
            }
            let id = new_id()?;
            db.run(
                "INSERT INTO orders (id, customer, ref, goal, created) VALUES (?, ?, ?, ?, ?)",
                params![id, customer, work.reference, work.goal, db.now],
            )?;
            for phone in phones {
                let sql = "SELECT account FROM phones WHERE serial = ? AND customer = ?";
                let account = db
                    .one(sql, params![phone, customer], |row| {
                        row.get::<_, Option<String>>(0)
                    })?
                    .ok_or_else(|| Refused::new(404, format!("you have no phone {phone}")))?;
                let own = Work {
                    goal: work.goal.replace("{phone}", phone),
                    ..work.clone()
                };
                db.enqueue(customer, &own, Some(phone), account.as_deref(), Some(&id))?;
            }
            Ok(Order {
                id,
                reference: work.reference.clone(),
                goal: work.goal.clone(),
                created: db.now,
            })
        })
    }

    pub fn order(&self, customer: i64, id: &str) -> Result<Option<Order>> {
        self.with(|db| {
            db.one(
                "SELECT * FROM orders WHERE id = ? AND customer = ?",
                params![id, customer],
                order,
            )
        })
    }

    pub fn orders(&self, customer: i64) -> Result<Vec<Order>> {
        self.with(|db| {
            db.all(
                "SELECT * FROM orders WHERE customer = ? ORDER BY rowid DESC LIMIT 20",
                params![customer],
                order,
            )
        })
    }

    /// With the last step of each, for whoever watches them all.
    pub fn tasks_of(&self, order: &str) -> Result<Vec<(Task, Option<String>)>> {
        self.with(|db| {
            db.all(
                "SELECT *, (SELECT text FROM events WHERE task = tasks.id AND kind = 'step' ORDER BY n DESC LIMIT 1) AS doing FROM tasks WHERE part_of = ? ORDER BY phone",
                params![order],
                |row| Ok((task(row)?, row.get("doing")?)),
            )
        })
    }

    pub fn task(&self, customer: i64, id: &str) -> Result<Option<Task>> {
        self.with(|db| db.task(customer, id))
    }

    pub fn tasks(
        &self,
        customer: i64,
        status: Option<&str>,
        before: Option<&str>,
        limit: i64,
    ) -> Result<Vec<Task>> {
        self.with(|db| {
            db.all(
                "SELECT * FROM tasks WHERE customer = ?1 AND (?2 IS NULL OR status = ?2) AND (?3 IS NULL OR rowid < (SELECT rowid FROM tasks WHERE id = ?3 AND customer = ?1)) ORDER BY rowid DESC LIMIT ?4",
                params![customer, status, before, limit],
                task,
            )
        })
    }

    pub fn events(&self, task: &str, after: i64, limit: i64) -> Result<Vec<Event>> {
        self.with(|db| {
            db.all(
                "SELECT n, at, kind, text, outcome FROM events WHERE task = ? AND n > ? ORDER BY n LIMIT ?",
                params![task, after, limit],
                event,
            )
        })
    }

    pub fn ask(&self, customer: i64, id: &str, what: Ask) -> Result<Task> {
        self.together(|db| {
            let task = db.task(customer, id)?.ok_or_else(no_task)?;
            if !db.go(id, what.from(), what.to(), End::default())? {
                return Err(Refused::new(
                    409,
                    format!("a task that is {} cannot {}", task.status, what.name()),
                ));
            }
            db.withdraw(id)?;
            db.task(customer, id)?.ok_or_else(no_task)
        })
    }

    /// The same of every task of an order that it can still be asked of. Others
    /// have ended or gone on by themselves, which must not keep it from these.
    pub fn ask_order(&self, order: &str, what: Ask) -> Result<Vec<Task>> {
        self.together(|db| {
            let sql = "SELECT * FROM tasks WHERE part_of = ? ORDER BY phone";
            let mut asked = Vec::new();
            for task in db.all(sql, params![order], task)? {
                if db.go(&task.id, what.from(), what.to(), End::default())? {
                    db.withdraw(&task.id)?;
                    asked.push(task);
                }
            }
            Ok(asked)
        })
    }

    /// Nobody answered in time. False when somebody just did.
    pub fn expire(&self, id: &str) -> Result<bool> {
        self.together(|db| {
            let end = End {
                reason: Some("Nobody answered in time, so the step was not made."),
                ..End::default()
            };
            let expired = db.go(id, &["waiting"], "paused", end)?;
            if expired {
                db.withdraw(id)?;
            }
            Ok(expired)
        })
    }

    pub fn running(&self) -> Result<Vec<Task>> {
        self.with(|db| db.all("SELECT * FROM tasks WHERE status = 'running'", &[], task))
    }

    // What the model is told while an app is in front. The owner writes a note,
    // for every phone. A way that worked is kept by the runner, for the kind of
    // phone it worked on, as the same app has other menus on another.
    pub fn add_note(&self, customer: i64, app: &str, text: &str) -> Result<Note> {
        static APP: LazyLock<Regex> =
            LazyLock::new(|| pattern(r"^[A-Za-z][A-Za-z0-9_-]*(\.[A-Za-z0-9_-]+)+$"));
        if !APP.is_match(app) || app.len() > 200 {
            return Err(Refused::new(
                400,
                "app is a package name, such as com.whatsapp",
            ));
        }
        self.together(|db| {
            let sql =
                "SELECT count(*) FROM app_notes WHERE customer = ? AND app = ? AND goal IS NULL";
            let count = db.one(sql, params![customer, app], |row| row.get::<_, i64>(0))?;
            if count.is_some_and(|count| count >= MOST_NOTES) {
                return Err(Refused::new(
                    409,
                    format!("{app} has {MOST_NOTES} notes already, delete one first"),
                ));
            }
            db.run(
                "INSERT INTO app_notes (customer, app, text, created) VALUES (?, ?, ?, ?)",
                params![customer, app, text, db.now],
            )?;
            db.one(
                "SELECT * FROM app_notes WHERE id = last_insert_rowid()",
                &[],
                note,
            )?
            .ok_or_else(|| wrong("the note was not kept"))
        })
    }

    pub fn notes(&self, customer: i64) -> Result<Vec<Note>> {
        self.with(|db| {
            db.all(
                "SELECT * FROM app_notes WHERE customer = ? ORDER BY app, id",
                params![customer],
                note,
            )
        })
    }

    pub fn notes_for(&self, customer: i64, app: &str, device: Option<&str>) -> Result<Vec<Note>> {
        let sql = "SELECT * FROM app_notes WHERE customer = ? AND app = ? AND (goal IS NULL OR device = ?) ORDER BY id";
        self.with(|db| db.all(sql, params![customer, app, device], note))
    }

    pub fn drop_note(&self, customer: i64, id: i64) -> Result<bool> {
        self.with(|db| {
            Ok(db.run(
                "DELETE FROM app_notes WHERE id = ? AND customer = ?",
                params![id, customer],
            )? > 0)
        })
    }

    /// `ways` are apps, each with what was done in it.
    pub fn learn(
        &self,
        customer: i64,
        device: &str,
        goal: &str,
        ways: &[(String, String)],
    ) -> Result<()> {
        self.together(|db| {
            for (app, text) in ways {
                db.run(
                    "DELETE FROM app_notes WHERE customer = ? AND app = ? AND device = ? AND goal = ?",
                    params![customer, app, device, goal],
                )?;
                db.run(
                    "INSERT INTO app_notes (customer, app, device, goal, text, created) VALUES (?, ?, ?, ?, ?, ?)",
                    params![customer, app, device, goal, text, db.now],
                )?;
                db.run(
                    "DELETE FROM app_notes WHERE customer = ?1 AND app = ?2 AND device = ?3 AND goal IS NOT NULL AND id NOT IN
                       (SELECT id FROM app_notes WHERE customer = ?1 AND app = ?2 AND device = ?3 AND goal IS NOT NULL ORDER BY id DESC LIMIT ?4)",
                    params![customer, app, device, MOST_WAYS],
                )?;
            }
            Ok(())
        })
    }

    // For the runner, which works for every customer.
    pub fn get(&self, id: &str) -> Result<Task> {
        self.with(|db| db.one("SELECT * FROM tasks WHERE id = ?", params![id], task))?
            .ok_or_else(no_task)
    }

    pub fn queued(&self) -> Result<Vec<Task>> {
        self.with(|db| {
            db.all(
                "SELECT * FROM tasks WHERE status = 'queued'
                 ORDER BY (SELECT count(*) FROM tasks AS t WHERE t.customer = tasks.customer AND t.status = 'running'), created, rowid",
                &[],
                task,
            )
        })
    }

    pub fn held(&self) -> Result<HashSet<String>> {
        let sql = "SELECT serial FROM tasks WHERE serial IS NOT NULL AND (status = 'running' OR hold_until > ?)";
        self.with(|db| {
            Ok(db
                .all(sql, params![db.now], |row| row.get(0))?
                .into_iter()
                .collect())
        })
    }

    pub fn holding(&self) -> Result<Vec<Task>> {
        self.with(|db| db.all("SELECT * FROM tasks WHERE status IN ('waiting', 'needs_person') AND hold_until > 0", &[], task))
    }

    pub fn let_go(&self, id: &str) -> Result<()> {
        self.with(|db| db.run("UPDATE tasks SET hold_until = 0 WHERE id = ?", params![id]))?;
        Ok(())
    }

    pub fn start(&self, id: &str, serial: &str) -> Result<bool> {
        self.together(|db| {
            // A binding can change while Surface is asked for the phone.
            let queued = db.one(
                "SELECT * FROM tasks WHERE id = ? AND status = 'queued'",
                params![id],
                task,
            )?;
            let Some(task) = queued else { return Ok(false) };
            if !db.eligible(&task)?.iter().any(|phone| phone == serial) {
                return Ok(false);
            }
            db.run(
                "UPDATE tasks SET serial = ? WHERE id = ?",
                params![serial, id],
            )?;
            db.go(id, &["queued"], "running", End::default())
        })
    }

    pub fn stuck(&self, id: &str, reason: &str) -> Result<()> {
        let sql =
            "UPDATE tasks SET reason = ?1 WHERE id = ?2 AND status = 'queued' AND reason IS NOT ?1";
        self.with(|db| db.run(sql, params![reason, id]))?;
        Ok(())
    }

    /// When this task last stopped for exactly this reason.
    pub fn last_stop(&self, id: &str, reason: &str) -> Result<Option<i64>> {
        let sql = "SELECT MAX(at) FROM events WHERE task = ? AND kind = 'status' AND text = 'needs_person: ' || ?";
        self.with(|db| db.one(sql, params![id, reason], |row| row.get(0)))
            .map(Option::flatten)
    }

    /// Pause what is left of the order this task is part of, once so many of its
    /// phones wait for a person with a reason that starts in one of these ways.
    /// Gives back the tasks that were paused.
    pub fn pause_rest(&self, id: &str, warnings: &[&str], enough: usize) -> Result<Vec<Task>> {
        self.together(|db| {
            let sql =
                "SELECT * FROM tasks WHERE part_of = (SELECT part_of FROM tasks WHERE id = ?)";
            let all = db.all(sql, params![id], task)?;
            let warned = all.iter().filter(|task| {
                let reason = task.reason.as_deref().unwrap_or_default();
                task.status == "needs_person" && warnings.iter().any(|way| reason.starts_with(way))
            });
            let count = warned.count();
            let mut paused = Vec::new();
            if count < enough {
                return Ok(paused);
            }
            let reason = format!(
                "Paused, as {count} phones of this order got a warning. Look at those first."
            );
            for task in all {
                let end = End {
                    reason: Some(&reason),
                    ..End::default()
                };
                if db.go(&task.id, Ask::Pause.from(), "paused", end)? {
                    db.withdraw(&task.id)?;
                    paused.push(task);
                }
            }
            Ok(paused)
        })
    }

    /// The tasks a stopped program left behind go on from their last step.
    pub fn recover(&self) -> Result<()> {
        self.together(|db| {
            let left = db.all(
                "SELECT id FROM tasks WHERE status = 'running'",
                &[],
                |row| row.get::<_, String>(0),
            )?;
            // As kept by versions that did not remove them.
            db.run("UPDATE approvals SET picture = NULL WHERE answer IS NOT NULL AND picture IS NOT NULL", &[])?;
            for id in left {
                let end = End {
                    reason: Some("the program was restarted"),
                    ..End::default()
                };
                db.go(&id, &["running"], "queued", end)?;
            }
            Ok(())
        })
    }

    pub fn past(&self, id: &str) -> Result<Vec<Event>> {
        let sql = "SELECT n, at, kind, text, outcome FROM events WHERE task = ? AND kind IN ('step', 'owner') ORDER BY n DESC LIMIT 30";
        let mut past = self.with(|db| db.all(sql, params![id], event))?;
        past.reverse();
        Ok(past)
    }

    pub fn outcome(&self, n: i64, outcome: &str) -> Result<()> {
        self.with(|db| {
            db.run(
                "UPDATE events SET outcome = ? WHERE n = ?",
                params![outcome, n],
            )
        })?;
        Ok(())
    }

    pub fn spend(&self, id: &str, state: &str, usage: Usage, ms: f64, steps: i64) -> Result<()> {
        self.with(|db| {
            db.run(
                "UPDATE tasks SET state = ?, input_tokens = input_tokens + ?, output_tokens = output_tokens + ?, spent_ms = spent_ms + ?, steps = steps + ?, updated = ? WHERE id = ?",
                params![state, usage.input, usage.output, ms.round() as i64, steps, db.now, id],
            )
        })?;
        Ok(())
    }

    pub fn propose(
        &self,
        id: &str,
        proposal: &Value,
        picture: Option<&[u8]>,
        hold: i64,
    ) -> Result<bool> {
        self.together(|db| {
            let asks = asks(proposal);
            let end = End { reason: Some(&asks), hold, ..End::default() };
            if !db.go(id, &["running"], "waiting", end)? {
                return Ok(false);
            }
            db.run(
                "INSERT INTO approvals (id, task, proposal, picture, created) VALUES (?, ?, ?, ?, ?)",
                params![new_id()?, id, proposal.to_string(), picture, db.now],
            )?;
            Ok(true)
        })
    }

    pub fn proposal(&self, task: &str) -> Result<Option<Asked>> {
        let sql = "SELECT id, proposal, picture IS NOT NULL FROM approvals WHERE task = ? AND answer IS NULL";
        let read = |row: &Row| Ok((row.get(0)?, row.get::<_, String>(1)?, row.get(2)?));
        let found = self.with(|db| db.one(sql, params![task], read))?;
        found
            .map(|(id, proposal, picture)| {
                Ok(Asked {
                    id,
                    proposal: serde_json::from_str(&proposal)?,
                    picture,
                })
            })
            .transpose()
    }

    /// The picture of what is asked now.
    pub fn picture(&self, task: &str, approval: &str) -> Result<Option<Vec<u8>>> {
        let sql = "SELECT picture FROM approvals WHERE task = ? AND id = ? AND answer IS NULL";
        self.with(|db| db.one(sql, params![task, approval], |row| row.get(0)))
            .map(Option::flatten)
    }

    pub fn answer(
        &self,
        customer: i64,
        task: &str,
        id: &str,
        yes: bool,
        note: Option<&str>,
    ) -> Result<Task> {
        self.together(|db| {
            let nothing = || Refused::new(404, "no such approval");
            db.task(customer, task)?.ok_or_else(nothing)?;
            let sql = "SELECT proposal, answer FROM approvals WHERE id = ? AND task = ?";
            let read = |row: &Row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?));
            let (proposal, answered) = db.one(sql, params![id, task], read)?.ok_or_else(nothing)?;
            if answered.is_some() || !db.go(task, &["waiting"], "queued", End::default())? {
                return Err(Refused::new(409, "this was answered or withdrawn already"));
            }
            db.run(
                "UPDATE approvals SET answer = ?, note = ?, answered = ?, picture = NULL WHERE id = ?",
                params![if yes { "yes" } else { "no" }, note, db.now, id],
            )?;
            let proposal: Value = serde_json::from_str(&proposal)?;
            let name = asks(&proposal);
            let said = if yes {
                "they agreed"
            } else {
                "they said no, do not do it"
            };
            let also = note
                .map(|note| format!(", and said: {note}"))
                .unwrap_or_default();
            db.say(
                task,
                "owner",
                &format!("the owner was asked about: {name}"),
                Some(&format!("{said}{also}")),
            )?;
            db.task(customer, task)?.ok_or_else(no_task)
        })
    }

    /// A yes counts once. It is used up before the phone is touched, so that a
    /// crash in between can lose the step but never do it twice.
    pub fn approved(&self, task: &str) -> Result<Option<(String, Value)>> {
        let sql = "SELECT id, proposal FROM approvals WHERE task = ? AND answer = 'yes'";
        let found = self.with(|db| {
            db.one(sql, params![task], |row| {
                Ok((row.get(0)?, row.get::<_, String>(1)?))
            })
        })?;
        found
            .map(|(id, proposal)| Ok((id, serde_json::from_str(&proposal)?)))
            .transpose()
    }

    pub fn use_up(&self, id: &str) -> Result<bool> {
        let sql = "UPDATE approvals SET answer = 'used' WHERE id = ? AND answer = 'yes'";
        self.with(|db| Ok(db.run(sql, params![id])? > 0))
    }
}

fn no_task() -> Refused {
    Refused::new(404, "no such task")
}

fn event(row: &Row) -> rusqlite::Result<Event> {
    Ok(Event {
        n: row.get(0)?,
        at: row.get(1)?,
        kind: row.get(2)?,
        text: row.get(3)?,
        outcome: row.get(4)?,
    })
}
