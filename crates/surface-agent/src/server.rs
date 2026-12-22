//! The service customers call. A key belongs to one customer and is for one of
//! two things: "tasks" gives and follows work, "approve" also answers for the
//! owner. A program that only gives work cannot agree to its own steps.
use crate::{
    runner::Runner,
    store::{check_account, Ask, Note, Order, Refused, Result, Store, Task, Work},
    surface::Surface,
    voice::Voice,
};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{self, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const MOST: usize = 64 * 1024;
/// About four minutes.
const MOST_SOUND: usize = 8 * 1024 * 1024;
const MOST_HEAD: usize = 16 * 1024;
const MOST_AT_ONCE: usize = 256;
/// For all of a request to arrive, and for its answer to leave.
const PATIENCE: Duration = Duration::from_secs(30);
const PAGE: &str = include_str!("commander.html");
const STATUSES: [&str; 8] = [
    "queued",
    "running",
    "waiting",
    "needs_person",
    "paused",
    "done",
    "failed",
    "cancelled",
];

pub struct Server {
    pub store: Arc<Store>,
    pub runner: Arc<Runner>,
    pub surface: Arc<Surface>,
    pub voice: Option<Voice>,
    pub log: Box<dyn Fn(&str) + Send + Sync>,
}

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    key: Option<String>,
    length: usize,
    /// The part of the body that came with the head.
    start: Vec<u8>,
    waits: bool,
}

enum Answer {
    Json(Value),
    Png(Vec<u8>),
    Page,
}

fn read(stream: &mut TcpStream, buf: &mut [u8], until: Instant) -> Result<usize> {
    let left = until.saturating_duration_since(Instant::now());
    let late = || Refused::new(408, "the request took too long");
    if left.is_zero() {
        return Err(late());
    }
    stream.set_read_timeout(Some(left))?;
    match stream.read(buf).map_err(|_| late())? {
        0 => Err(Refused::new(400, "the request was cut off")),
        n => Ok(n),
    }
}

/// `%20` and `+` as what they stand for.
fn plain(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let hex = after.get(..2).and_then(|two| std::str::from_utf8(two).ok());
        let byte = hex
            .filter(|_| *first == b'%')
            .and_then(|two| u8::from_str_radix(two, 16).ok());
        rest = if byte.is_some() { &after[2..] } else { after };
        bytes.push(byte.unwrap_or(if *first == b'+' { b' ' } else { *first }));
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn read_head(stream: &mut TcpStream, until: Instant) -> Result<Request> {
    let mut raw = Vec::new();
    let bad = |why: &str| Refused::new(400, why);
    loop {
        let mut part = [0; 4096];
        let n = read(stream, &mut part, until)?;
        raw.extend_from_slice(&part[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        let end = match request.parse(&raw) {
            Ok(httparse::Status::Complete(end)) => end,
            Ok(_) if raw.len() < MOST_HEAD => continue,
            Ok(_) => return Err(Refused::new(431, "the headers are too long")),
            Err(_) => return Err(bad("this is not HTTP")),
        };
        let get = |name: &str| {
            let found = request
                .headers
                .iter()
                .find(|header| header.name.eq_ignore_ascii_case(name));
            found
                .and_then(|header| std::str::from_utf8(header.value).ok())
                .map(str::trim)
        };
        if get("transfer-encoding").is_some() {
            return Err(Refused::new(411, "send a Content-Length"));
        }
        let length = get("content-length").map_or(Ok(0), str::parse);
        let (path, query) = request
            .path
            .and_then(|path| path.split_once('?'))
            .unwrap_or((request.path.unwrap_or(""), ""));
        let pair = |pair: &str| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (plain(name), plain(value))
        };
        return Ok(Request {
            method: request.method.unwrap_or("").into(),
            path: path.into(),
            query: query
                .split('&')
                .filter(|part| !part.is_empty())
                .map(pair)
                .collect(),
            key: get("authorization")
                .and_then(|value| value.strip_prefix("Bearer "))
                .map(str::to_owned),
            length: length.map_err(|_| bad("the Content-Length is no number"))?,
            waits: get("expect").is_some_and(|value| value.eq_ignore_ascii_case("100-continue")),
            start: raw[end..].to_vec(),
        });
    }
}

/// The rest of a request, which is read only by those who want it.
struct Body<'a> {
    stream: &'a mut TcpStream,
    until: Instant,
    request: &'a mut Request,
}

impl Body<'_> {
    fn raw(&mut self, most: usize) -> Result<Vec<u8>> {
        let Request {
            length,
            start,
            waits,
            ..
        } = self.request;
        if *length > most {
            return Err(Refused::new(413, format!("at most {} KB", most / 1024)));
        }
        if *waits {
            self.stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        }
        let mut raw = std::mem::take(start);
        let mut filled = raw.len().min(*length);
        raw.resize(*length, 0);
        while filled < *length {
            filled += read(self.stream, &mut raw[filled..], self.until)?;
        }
        Ok(raw)
    }

    fn json(&mut self, names: &[&str]) -> Result<Map<String, Value>> {
        let raw = self.raw(MOST)?;
        if raw.is_empty() {
            return Ok(Map::new());
        }
        let body = match serde_json::from_slice(&raw) {
            Ok(Value::Object(body)) => body,
            Ok(_) => return Err(Refused::new(400, "the body is a JSON object")),
            Err(_) => return Err(Refused::new(400, "the body is not JSON")),
        };
        match body.keys().find(|name| !names.contains(&name.as_str())) {
            Some(odd) => Err(Refused::new(400, format!("there is no {odd} here"))),
            None => Ok(body),
        }
    }
}

fn text(value: Option<&Value>, name: &str, most: usize) -> Result<String> {
    let text = value
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty() && text.chars().count() <= most);
    let text = text
        .ok_or_else(|| Refused::new(400, format!("{name} is a text of 1 to {most} characters")))?;
    Ok(text.trim().to_owned())
}

fn whole(value: Option<i64>, name: &str, low: i64, high: i64) -> Result<i64> {
    let value = value.filter(|value| (low..=high).contains(value));
    value.ok_or_else(|| {
        Refused::new(
            400,
            format!("{name} is a whole number from {low} to {high}"),
        )
    })
}

/// What a task and an order have in common.
fn work(body: &Map<String, Value>) -> Result<Work> {
    let number = |name: &str, usual: i64, high: i64| {
        let value = body.get(name).filter(|value| !value.is_null());
        whole(value.map_or(Some(usual), Value::as_i64), name, 1, high)
    };
    Ok(Work {
        goal: text(body.get("goal"), "goal", 4000)?,
        reference: body
            .get("id")
            .map(|id| text(Some(id), "id", 100))
            .transpose()?,
        max_steps: number("max_steps", 200, 5000)?,
        max_ms: number("max_minutes", 60, 1440)? * 60_000,
    })
}

/// As JSON does it: `2026-12-22T09:30:00.000Z`.
pub fn date(ms: i64) -> String {
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Counted from the first of March, so that a leap day is the last of a year.
    let z = days + 719_468;
    let (era, day) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (day, month) = (
        day - (153 * month + 2) / 5 + 1,
        if month < 10 { month + 3 } else { month - 9 },
    );
    let year = year + era * 400 + i64::from(month <= 2);
    let (seconds, ms) = (rest / 1000, rest % 1000);
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
}

/// A note of the owner's, or a way that worked with the goal it worked for.
fn show_note(note: &Note) -> Value {
    let mut shown =
        json!({"note": note.id, "app": note.app, "text": note.text, "created": date(note.created)});
    if let Some(goal) = &note.goal {
        shown["phones"] = json!(note.device);
        shown["goal"] = goal.as_str().into();
    }
    shown
}

fn nothing(what: &str) -> Refused {
    Refused::new(404, format!("no such {what}"))
}

impl Server {
    fn show_task(&self, task: &Task) -> Result<Value> {
        let mut shown = json!({
            "task": task.id, "id": task.reference, "goal": task.goal, "status": task.status,
            "reason": task.reason, "result": task.result, "phone": task.serial.as_ref().or(task.phone.as_ref()),
            "steps": task.steps, "max_steps": task.max_steps,
            "minutes": (task.spent_ms as f64 / 6000.0).round() / 10.0, "max_minutes": task.max_ms / 60_000,
            "tokens": {"input": task.input_tokens, "output": task.output_tokens},
            "created": date(task.created), "updated": date(task.updated),
        });
        if let Some(account) = &task.account {
            shown["account"] = account.as_str().into();
        }
        let asked = if task.status == "waiting" {
            self.store.proposal(&task.id)?
        } else {
            None
        };
        if let Some(asked) = asked {
            let proposal = &asked.proposal;
            let picture = asked
                .picture
                .map(|_| format!("/v1/tasks/{}/approvals/{}.png", task.id, asked.id));
            shown["approval"] = json!({
                "id": asked.id, "step": proposal["name"], "app": proposal["app"], "seen": proposal["seen"],
                "typed": proposal["typed"], "picture": picture, "until": date(task.hold_until),
            });
        }
        if ["failed", "needs_person"].contains(&&*task.status) && self.runner.has_ending(&task.id) {
            shown["ending"] = format!("/v1/tasks/{}/ending.png", task.id).into();
        }
        Ok(shown)
    }

    /// Every phone an order went to, and how many are at each status.
    fn show_order(&self, order: &Order) -> Result<Value> {
        let mut counts = BTreeMap::new();
        let mut tasks = Vec::new();
        for (task, doing) in self.store.tasks_of(&order.id)? {
            let mut shown = self.show_task(&task)?;
            shown["doing"] = json!(doing);
            tasks.push(shown);
            *counts.entry(task.status).or_insert(0) += 1;
        }
        Ok(json!({
            "order": order.id, "id": order.reference, "goal": order.goal, "created": date(order.created),
            "counts": counts, "tasks": tasks,
        }))
    }

    /// Until the listener fails, which it does not in normal life.
    pub fn serve(self: Arc<Self>, listener: &TcpListener) {
        let places = Arc::new(());
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // Only this loop hands out places, and each goes back with its thread.
            let place = Arc::clone(&places);
            let full = Arc::strong_count(&places) > MOST_AT_ONCE + 1;
            let server = Arc::clone(&self);
            let answered = thread::Builder::new().spawn(move || {
                let _place = place;
                let _ = stream.set_write_timeout(Some(PATIENCE));
                let answer = match full {
                    true => Err(Refused::new(503, "too many requests at once")),
                    false => server.answer(&mut stream),
                };
                let _ = server.send(&mut stream, answer);
            });
            if let Err(why) = answered {
                (self.log)(&format!("a request was dropped: {why}"));
            }
        }
    }

    fn send(&self, stream: &mut TcpStream, answer: Result<Answer>) -> io::Result<()> {
        let failed = answer.is_err();
        let (status, kind, more, body) = match answer {
            Ok(Answer::Json(value)) => (200, "application/json", "", value.to_string().into_bytes()),
            Ok(Answer::Png(png)) => (200, "image/png", "", png),
            // The page holds nothing: it asks for a key and sends it with each request.
            Ok(Answer::Page) => (
                200,
                "text/html; charset=utf-8",
                "Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src blob:; frame-ancestors 'none'\r\n",
                PAGE.into(),
            ),
            Err(Refused { status, message }) => {
                // What went wrong here is the operator's to read, not the customer's.
                let shown = status.map_or("something went wrong here", |_| &message);
                if status.is_none() {
                    (self.log)(&message);
                }
                let body = json!({ "error": shown }).to_string();
                (status.unwrap_or(500), "application/json", "", body.into_bytes())
            }
        };
        let head = format!(
            "HTTP/1.1 {status} {}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n{more}Connection: close\r\n\r\n",
            if failed { "Refused" } else { "OK" },
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(&body)?;
        if failed {
            // What is left of a request that was turned away is read, so that the
            // answer is not lost with the connection.
            stream.shutdown(Shutdown::Write)?;
            let until = Instant::now() + Duration::from_millis(500);
            while read(stream, &mut [0; 8192], until).is_ok() {}
        }
        Ok(())
    }

    fn answer(&self, stream: &mut TcpStream) -> Result<Answer> {
        let until = Instant::now() + PATIENCE;
        let mut request = read_head(stream, until)?;
        if request.method == "GET" && request.path == "/" {
            return Ok(Answer::Page);
        }
        let key = request.key.as_deref().filter(|key| key.len() <= 200);
        let who = key.map(|key| self.store.whose(key)).transpose()?.flatten();
        let (customer, role) =
            who.ok_or_else(|| Refused::new(401, "send your key as: Authorization: Bearer <key>"))?;
        let (method, path) = (request.method.clone(), request.path.clone());
        let query = std::mem::take(&mut request.query);
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let body = Body {
            stream,
            until,
            request: &mut request,
        };
        self.route(customer, &role, &method, &parts, &query, body)
    }

    fn phones(&self) -> Result<Vec<crate::surface::Phone>> {
        self.surface.phones().map_err(|why| {
            (self.log)(&why.to_string());
            Refused::new(503, "the phones cannot be reached now")
        })
    }

    /// The phone is told before the answer goes out, but no phone waits for another.
    fn ask(&self, customer: i64, tasks: &[Task], what: Ask) -> Result<()> {
        let asked: Vec<Task> = tasks
            .iter()
            .map(|task| self.store.ask(customer, &task.id, what))
            .collect::<Result<_>>()?;
        asked
            .iter()
            .for_each(|task| self.runner.stop_task(&task.id));
        if what != Ask::Resume {
            thread::scope(|scope| {
                for task in &asked {
                    scope.spawn(|| self.runner.free_task(task));
                }
            });
        }
        self.runner.poke();
        Ok(())
    }

    fn route(
        &self,
        customer: i64,
        role: &str,
        method: &str,
        parts: &[&str],
        query: &HashMap<String, String>,
        mut body: Body,
    ) -> Result<Answer> {
        let store = &*self.store;
        let task = |id: &str| store.task(customer, id)?.ok_or_else(|| nothing("task"));
        let number = |name: &str, usual: i64| {
            query
                .get(name)
                .map_or(Some(usual), |value| value.parse().ok())
        };
        let what = |name: &str| Ask::ALL.into_iter().find(|ask| ask.name() == name);
        let ["v1", parts @ ..] = parts else {
            return Err(Refused::new(404, "there is nothing here"));
        };
        Ok(Answer::Json(match (method, parts) {
            ("GET", ["phones"]) => {
                let on: HashMap<String, _> = self
                    .phones()?
                    .into_iter()
                    .map(|phone| (phone.id.clone(), phone))
                    .collect();
                let held = store.held()?;
                let bindings: HashMap<String, String> = store
                    .bindings(customer)?
                    .into_iter()
                    .map(|(account, serial)| (serial, account))
                    .collect();
                let show = |id: &String| {
                    let phone = on.get(id).cloned().unwrap_or_default();
                    let mut shown = json!({
                        "id": id, "name": phone.name, "model": phone.model, "android": phone.android,
                        "on": phone.answering, "busy": held.contains(id),
                    });
                    if let Some(account) = bindings.get(id) {
                        shown["account"] = account.as_str().into();
                    }
                    shown
                };
                let phones: Vec<_> = store.phones_of(customer)?.iter().map(show).collect();
                json!({"phones": phones, "at_once": self.runner.at_once()})
            }
            ("POST", ["voice"]) => {
                let voice = self.voice.as_ref();
                let voice = voice.ok_or_else(|| {
                    Refused::new(501, "this computer cannot turn speech into text")
                })?;
                json!({"text": voice.write_down(&body.raw(MOST_SOUND)?)?})
            }
            ("POST", ["orders"]) => {
                let body = body.json(&["id", "goal", "phones", "max_steps", "max_minutes"])?;
                let work = work(&body)?;
                let phones = match body.get("phones") {
                    Some(Value::Array(phones)) if !phones.is_empty() => {
                        let mut seen = HashSet::new();
                        let phones: Vec<String> = phones
                            .iter()
                            .map(|phone| text(Some(phone), "a phone", 64))
                            .collect::<Result<_>>()?;
                        phones
                            .into_iter()
                            .filter(|phone| seen.insert(phone.clone()))
                            .collect()
                    }
                    Some(_) => return Err(Refused::new(400, "phones is a list of phone ids")),
                    None => {
                        // Not those that are off: they would do it whenever they come back.
                        let on: HashSet<String> = self
                            .phones()?
                            .into_iter()
                            .filter(|phone| phone.answering)
                            .map(|phone| phone.id)
                            .collect();
                        let mut mine = store.phones_of(customer)?;
                        mine.retain(|phone| on.contains(phone));
                        if mine.is_empty() {
                            return Err(Refused::new(409, "none of your phones is on"));
                        }
                        mine
                    }
                };
                let made = store.add_order(customer, &work, &phones)?;
                self.runner.poke();
                self.show_order(&made)?
            }
            ("GET", ["orders"]) => {
                let show = |order: &Order| json!({"order": order.id, "id": order.reference, "goal": order.goal, "created": date(order.created)});
                json!({"orders": store.orders(customer)?.iter().map(show).collect::<Vec<_>>()})
            }
            (_, ["orders", id, rest @ ..]) => {
                let order = store.order(customer, id)?.ok_or_else(|| nothing("order"))?;
                match (method, rest) {
                    ("GET", []) => {}
                    ("POST", [name]) => {
                        let what =
                            what(name).ok_or_else(|| Refused::new(404, "there is nothing here"))?;
                        body.json(&[])?;
                        let mut tasks: Vec<Task> = store
                            .tasks_of(&order.id)?
                            .into_iter()
                            .map(|(task, _)| task)
                            .collect();
                        tasks.retain(|task| what.can(task));
                        self.ask(customer, &tasks, what)?;
                    }
                    _ => return Err(Refused::new(404, "there is nothing here")),
                }
                self.show_order(&order)?
            }
            ("GET", ["notes"]) => {
                json!({"notes": store.notes(customer)?.iter().map(show_note).collect::<Vec<_>>()})
            }
            ("POST", ["notes"]) => {
                let body = body.json(&["app", "text"])?;
                let words = text(body.get("text"), "text", 500)?;
                let app = body.get("app").and_then(Value::as_str).unwrap_or_default();
                show_note(&store.add_note(customer, app, &words)?)
            }
            ("DELETE", ["notes", id]) => {
                let id = id.parse().map_err(|_| nothing("note"))?;
                if !store.drop_note(customer, id)? {
                    return Err(nothing("note"));
                }
                json!({ "deleted": id })
            }
            ("POST", ["tasks"]) => {
                let body =
                    body.json(&["id", "goal", "phone", "account", "max_steps", "max_minutes"])?;
                let work = work(&body)?;
                let account = body
                    .get("account")
                    .map(|alias| alias.as_str().unwrap_or_default());
                account.map(check_account).transpose()?;
                let phone = body
                    .get("phone")
                    .map(|phone| text(Some(phone), "phone", 64))
                    .transpose()?;
                let task = store.add_task(customer, &work, phone.as_deref(), account)?;
                self.runner.poke();
                self.show_task(&task)?
            }
            ("GET", ["tasks"]) => {
                let status = query.get("status").map(String::as_str);
                if status.is_some_and(|status| !STATUSES.contains(&status)) {
                    return Err(Refused::new(
                        400,
                        format!("status is one of {}", STATUSES.join(", ")),
                    ));
                }
                let limit = whole(number("limit", 50), "limit", 1, 200)?;
                let tasks = store.tasks(
                    customer,
                    status,
                    query.get("before").map(String::as_str),
                    limit,
                )?;
                let shown: Vec<Value> = tasks
                    .iter()
                    .map(|task| self.show_task(task))
                    .collect::<Result<_>>()?;
                json!({ "tasks": shown })
            }
            ("GET", ["tasks", id]) => self.show_task(&task(id)?)?,
            ("GET", ["tasks", id, "events"]) => {
                let id = task(id)?.id;
                let after = whole(number("after", 0), "after", 0, i64::MAX)?;
                let show = |event: &crate::store::Event| json!({"n": event.n, "at": date(event.at), "kind": event.kind, "text": event.text, "outcome": event.outcome});
                json!({"events": store.events(&id, after, 200)?.iter().map(show).collect::<Vec<_>>()})
            }
            ("POST", ["tasks", id, name]) if what(name).is_some() => {
                body.json(&[])?;
                let task = task(id)?;
                self.ask(
                    customer,
                    std::slice::from_ref(&task),
                    what(name).unwrap_or(Ask::Pause),
                )?;
                self.show_task(&store.get(&task.id)?)?
            }
            ("GET", ["tasks", id, "ending.png"]) => {
                let picture = self.runner.ending(&task(id)?.id).map_err(|why| {
                    (self.log)(&why.to_string());
                    Refused::new(503, "the phones cannot be reached now")
                })?;
                return picture.map(Answer::Png).ok_or_else(|| nothing("picture"));
            }
            ("GET", ["tasks", id, "approvals", file]) => {
                let asked = store.proposal(&task(id)?.id)?;
                let asked = asked.filter(|asked| file.strip_suffix(".png") == Some(&asked.id));
                return asked
                    .and_then(|asked| asked.picture)
                    .map(Answer::Png)
                    .ok_or_else(|| nothing("picture"));
            }
            ("POST", ["tasks", id, "approvals", approval]) => {
                let task = task(id)?;
                if role != "approve" {
                    return Err(Refused::new(
                        403,
                        "this key cannot answer for the owner, use an approve key",
                    ));
                }
                let body = body.json(&["approve", "note"])?;
                let yes = body.get("approve").and_then(Value::as_bool);
                let yes = yes.ok_or_else(|| Refused::new(400, "approve is true or false"))?;
                let note = body
                    .get("note")
                    .map(|note| text(Some(note), "note", 1000))
                    .transpose()?;
                let answered = store.answer(customer, &task.id, approval, yes, note.as_deref())?;
                self.runner.poke();
                self.show_task(&answered)?
            }
            _ => return Err(Refused::new(404, "there is nothing here")),
        }))
    }
}
