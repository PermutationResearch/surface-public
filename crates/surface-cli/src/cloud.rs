//! Android phones on E2B. Each is a machine of its own, copied from an image in
//! which Android already runs. E2B keeps the list: every phone carries its name
//! and its port here as a label, and nothing without that label is touched.
//!
//! A phone that nobody uses is paused with all that is on it. E2B does that by
//! itself when Surface stops telling it to wait, so a crash here costs little.
use crate::{
    server::{ApiError, Response, Result as Reply},
    tunnel::{Door, Tunnel},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env,
    net::TcpListener,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    thread::{self, sleep},
    time::{Duration, Instant},
};
use surface_agent::{stop::Stop, web};
use surface_android::{adb::Adb, Phones};

/// The label that says a machine is a phone of Surface's.
const LABEL: &str = "surface";
const PHONE: &str = "cloud-phone";
/// Where `scripts/cloud-phones/e2b-relay.js` listens in the machine.
const RELAY: u16 = 9000;
const LOOK: Duration = Duration::from_secs(30);
/// A pause takes about four seconds for each gigabyte.
const SLOW: Duration = Duration::from_secs(180);
const START_LIMIT: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Off,
    Starting,
    On,
    Stopping,
    Removing,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::Off => "off",
            State::Starting => "starting",
            State::On => "on",
            State::Stopping => "stopping",
            State::Removing => "removing",
        }
    }

    /// Whether E2B runs it, or soon will, for money.
    fn runs(self) -> bool {
        self != State::Off
    }
}

struct Entry {
    /// None until E2B has made it.
    id: Option<String>,
    port: u16,
    state: State,
    problem: Option<String>,
    tunnel: Option<Tunnel>,
    /// When E2B was last told to keep it running.
    kept: Instant,
    /// When it was paused from here. E2B can call it running for a moment after.
    paused: Option<Instant>,
}

impl Entry {
    fn new(id: Option<String>, port: u16, state: State) -> Entry {
        Entry {
            id,
            port,
            state,
            problem: None,
            tunnel: None,
            kept: Instant::now(),
            paused: None,
        }
    }

    fn serial(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }
}

pub struct Settings {
    pub key: String,
    /// The template or snapshot that a new phone is a copy of.
    pub image: String,
    /// How many may run at once.
    pub most: usize,
    /// How long one runs after its last use.
    pub idle: Duration,
    pub url: String,
    /// The ports here that the phones are given, from this one on.
    pub first_port: u16,
    /// Where a machine's relay is reached: `{id}` is filled in. A test has its own.
    pub door: fn(&str) -> (String, u16, bool),
}

impl Settings {
    /// None when `SURFACE_CLOUD_IMAGE` is not set, as cloud phones cost money.
    pub fn from_env() -> Result<Option<Settings>, String> {
        let get = |name: &str| env::var(name).ok().filter(|value| !value.is_empty());
        let Some(image) = get("SURFACE_CLOUD_IMAGE") else {
            return Ok(None);
        };
        let number = |name: &str, usual: u64, most: u64| match get(name) {
            None => Ok(usual),
            Some(text) => text
                .parse()
                .ok()
                .filter(|n| (1..=most).contains(n))
                .ok_or_else(|| format!("{name} is a number from 1 to {most}")),
        };
        Ok(Some(Settings {
            key: get("E2B_API_KEY").ok_or("SURFACE_CLOUD_IMAGE needs E2B_API_KEY too")?,
            image,
            most: number("SURFACE_CLOUD_PHONES", 3, 100)? as usize,
            idle: Duration::from_secs(60 * number("SURFACE_CLOUD_IDLE_MINUTES", 30, 60)?),
            url: "https://api.e2b.app".into(),
            first_port: 5701,
            door: |id| (format!("{RELAY}-{id}.e2b.app"), 443, true),
        }))
    }
}

#[derive(Default)]
struct List {
    phones: BTreeMap<String, Entry>,
    /// Whether E2B has told what there is. No phone is made before.
    known: bool,
    problem: Option<String>,
}

pub struct Cloud {
    with: Settings,
    adb: Adb,
    phones: Arc<Phones>,
    list: Mutex<List>,
}

fn valid(name: &str) -> bool {
    (1..=40).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
}

/// Whether a port here can be had. A program that is being started can hold on to
/// one that was just closed, for a moment.
fn free(port: u16) -> bool {
    (0..20).any(|n| {
        sleep(Duration::from_millis(if n == 0 { 0 } else { 50 }));
        TcpListener::bind(("127.0.0.1", port)).is_ok()
    })
}

impl Cloud {
    pub fn new(with: Settings, adb: Adb, phones: Arc<Phones>) -> Arc<Cloud> {
        Arc::new(Cloud {
            with,
            adb,
            phones,
            list: Mutex::default(),
        })
    }

    /// Keeps the list true, and the phones that are used running.
    pub fn watch(self: &Arc<Self>) {
        let me: Weak<Self> = Arc::downgrade(self);
        thread::spawn(move || {
            while let Some(cloud) = me.upgrade() {
                cloud.tick();
                drop(cloud);
                sleep(LOOK);
            }
        });
    }

    pub fn tick(self: &Arc<Self>) {
        let seen = self.look();
        let mut list = self.list();
        list.problem = seen.err();
        if list.problem.is_none() {
            list.known = true;
        }
        drop(list);
        self.keep_used();
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, (u16, String)> {
        let body = body.map(|body| body.to_string());
        let reply = web::send(&web::Request {
            method,
            url: &format!("{}{path}", self.with.url),
            headers: &[
                ("X-API-KEY", self.with.key.clone()),
                ("Content-Type", "application/json".into()),
            ],
            body: body.as_deref().map(str::as_bytes),
            timeout: SLOW,
            stop: &Stop::default(),
        })
        .map_err(|why| {
            let why = why.unwrap_or_default();
            (0, format!("E2B did not answer: {why}"))
        })?;
        let told: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        if reply.ok() {
            return Ok(told);
        }
        let why = told["message"].as_str().unwrap_or("no reason given");
        let why = match reply.status {
            401 => "E2B refused the key in E2B_API_KEY".into(),
            status => format!("E2B answered {status}: {why}"),
        };
        Err((reply.status, why))
    }

    /// What E2B has. Phones that Surface finds running are taken up again.
    fn look(self: &Arc<Self>) -> Result<(), String> {
        let path =
            format!("/v2/sandboxes?metadata={LABEL}%3D{PHONE}&state=running,paused&limit=100");
        // A phone made or changed while E2B answers is not in the answer.
        let before: Vec<(String, Option<String>, State)> = {
            let list = self.list();
            let short = |(name, e): (&String, &Entry)| (name.clone(), e.id.clone(), e.state);
            list.phones.iter().map(short).collect()
        };
        let told = self.ask("GET", &path, None).map_err(|(_, why)| why)?;
        let told = told.as_array().ok_or("E2B gave an answer without a list")?;
        let mut found = BTreeMap::new();
        for machine in told {
            let label = &machine["metadata"];
            let port = label["port"].as_str().and_then(|port| port.parse().ok());
            let (Some(id), Some(name), Some(port)) =
                (machine["sandboxID"].as_str(), label["name"].as_str(), port)
            else {
                continue;
            };
            if label[LABEL] == PHONE && valid(name) {
                let on = machine["state"] == "running";
                found.insert(name.to_owned(), (id.to_owned(), port, on));
            }
        }
        let mut resume = Vec::new();
        let mut gone = Vec::new();
        let mut list = self.list();
        let same = |list: &List, name: &str| {
            let old = before.iter().find(|(known, ..)| known == name);
            match (old, list.phones.get(name)) {
                (None, None) => true,
                (Some((_, id, state)), Some(now)) => {
                    *id == now.id && *state == now.state && matches!(state, State::On | State::Off)
                }
                _ => false,
            }
        };
        for (name, (id, port, on)) in &found {
            if !same(&list, name) {
                continue;
            }
            let entry = list
                .phones
                .entry(name.clone())
                .or_insert_with(|| Entry::new(Some(id.clone()), *port, State::Off));
            match (entry.state, on) {
                // One whose start failed stays as it is, until it is asked for.
                (State::Off, true)
                    if entry.problem.is_none()
                        && entry.paused.is_none_or(|at| at.elapsed() > LOOK * 2) =>
                {
                    entry.state = State::Starting;
                    resume.push(name.clone());
                }
                (State::On, false) => {
                    entry.state = State::Off;
                    gone.push((entry.serial(), entry.tunnel.take()));
                }
                _ => {}
            }
        }
        let lost: Vec<String> = before
            .iter()
            .map(|(name, ..)| name)
            .filter(|name| !found.contains_key(*name) && same(&list, name))
            .cloned()
            .collect();
        for name in lost {
            if let Some(entry) = list.phones.remove(&name) {
                gone.push((entry.serial(), entry.tunnel));
            }
        }
        drop(list);
        for (serial, _tunnel) in gone {
            self.let_go(&serial);
        }
        for name in resume {
            self.bring_up(name);
        }
        Ok(())
    }

    /// Tells E2B to wait with the pause of each phone that was used since it was
    /// last told, and calls `adb` back to one that it lost.
    fn keep_used(&self) {
        let on: Vec<(String, String, String, Instant)> = {
            let list = self.list();
            let on = list.phones.iter().filter(|(_, e)| e.state == State::On);
            on.filter_map(|(name, e)| Some((name.clone(), e.id.clone()?, e.serial(), e.kept)))
                .collect()
        };
        for (name, id, serial, kept) in on {
            let Some(phone) = self.phones.get(&serial) else {
                let _ = self.adb.connect(&serial);
                continue;
            };
            let now = phone.summary();
            let used = now["idle_ms"].as_u64();
            let used = used.is_some_and(|ms| Duration::from_millis(ms) < kept.elapsed());
            if !used && now["claimed_by"].is_null() {
                continue;
            }
            let asked = Instant::now();
            let ask = json!({"timeout": self.with.idle.as_secs()});
            let told = self.ask("POST", &format!("/sandboxes/{id}/timeout"), Some(ask));
            if let Some(entry) = self.list().phones.get_mut(&name) {
                match told {
                    Ok(_) => (entry.kept, entry.problem) = (asked, None),
                    Err((_, why)) => entry.problem = Some(why),
                }
            }
        }
    }

    /// Start a phone by name, which is made first when there is none.
    pub fn start(self: &Arc<Self>, name: &str) -> Result<(), String> {
        if !valid(name) {
            return Err("a name has up to 40 letters, numbers, - and _".into());
        }
        let mut list = self.list();
        if !list.known {
            let why = list.problem.clone();
            return Err(why.unwrap_or_else(|| "E2B has not said yet which phones there are".into()));
        }
        match list.phones.get(name).map(|entry| entry.state) {
            Some(State::On | State::Starting) => return Ok(()),
            Some(State::Stopping | State::Removing) => {
                return Err(format!("{name} is being stopped"))
            }
            _ => {}
        }
        let running = list.phones.values().filter(|e| e.state.runs()).count();
        if running >= self.with.most {
            return Err(format!(
                "{running} cloud phones run already, and SURFACE_CLOUD_PHONES allows {}. Stop one first",
                self.with.most
            ));
        }
        if let Some(entry) = list.phones.get_mut(name) {
            (entry.state, entry.problem) = (State::Starting, None);
        } else {
            let taken: Vec<u16> = list.phones.values().map(|entry| entry.port).collect();
            let port = (self.with.first_port..self.with.first_port + 1000)
                .filter(|port| !taken.contains(port))
                .find(|port| TcpListener::bind(("127.0.0.1", *port)).is_ok())
                .ok_or("there is no free port for it")?;
            let entry = Entry::new(None, port, State::Starting);
            list.phones.insert(name.into(), entry);
        }
        drop(list);
        self.bring_up(name.into());
        Ok(())
    }

    /// For one that is marked as starting.
    fn bring_up(self: &Arc<Self>, name: String) {
        let me = Arc::clone(self);
        thread::spawn(move || {
            let port = me.list().phones.get(&name).map_or(0, |entry| entry.port);
            if !free(port) {
                // Pausing it would take it from the Surface that has it.
                if let Some(entry) = me.list().phones.get_mut(&name) {
                    let why = format!("port {port} is in use, maybe by another Surface");
                    (entry.state, entry.problem) = (State::Off, Some(why));
                }
                return;
            }
            let result = me.up(&name);
            let mut list = me.list();
            let Some(entry) = list.phones.get_mut(&name) else {
                return;
            };
            match result {
                Ok(tunnel) => {
                    entry.tunnel = Some(tunnel);
                    entry.state = State::On;
                    entry.kept = Instant::now();
                }
                Err(why) => {
                    let (id, serial) = (entry.id.clone(), entry.serial());
                    entry.problem = Some(why);
                    if id.is_none() {
                        entry.state = State::Off;
                        return;
                    }
                    // It would run on, at a cost, with nobody able to use it.
                    entry.state = State::Stopping;
                    drop(list);
                    me.let_go(&serial);
                    me.put_down(&name);
                }
            }
        });
    }

    fn up(&self, name: &str) -> Result<Tunnel, String> {
        let (id, port) = {
            let list = self.list();
            let entry = list.phones.get(name).ok_or("it was removed")?;
            (entry.id.clone(), entry.port)
        };
        let seconds = self.with.idle.as_secs();
        let machine = match id {
            Some(id) => self
                .ask(
                    "POST",
                    &format!("/sandboxes/{id}/connect"),
                    Some(json!({"timeout": seconds})),
                )
                .map_err(|(_, why)| why)?,
            None => {
                let ask = json!({
                    "templateID": self.with.image, "timeout": seconds,
                    "autoPause": true, "secure": true,
                    "network": {"allowPublicTraffic": false},
                    "metadata": {LABEL: PHONE, "name": name, "port": port.to_string()},
                });
                let made = self
                    .ask("POST", "/sandboxes", Some(ask))
                    .map_err(|(_, why)| why)?;
                let id = made["sandboxID"].as_str().ok_or("E2B gave no id")?;
                if let Some(entry) = self.list().phones.get_mut(name) {
                    entry.id = Some(id.into());
                }
                made
            }
        };
        let id = machine["sandboxID"].as_str().ok_or("E2B gave no id")?;
        // Without one, anybody who learns the address could use the phone.
        let token = machine["trafficAccessToken"].as_str();
        let token = token.filter(|token| !token.is_empty());
        let token = token.ok_or("E2B did not close the phone to others, so it is not used")?;
        let (host, far, secure) = (self.with.door)(id);
        let token = token.to_owned();
        let door = Door {
            host,
            port: far,
            secure,
            token,
        };
        let tunnel = Tunnel::new(port, door).map_err(|why| format!("port {port}: {why}"))?;
        let serial = format!("127.0.0.1:{port}");
        self.phones.call(&serial, name);
        let began = Instant::now();
        loop {
            let ready = self.adb.connect(&serial).and_then(|()| {
                self.adb.shell(
                    &serial,
                    "getprop sys.boot_completed",
                    Duration::from_secs(20),
                )
            });
            let why = match ready {
                Ok(said) if said.lines().next().map(str::trim) == Some("1") => return Ok(tunnel),
                Ok(_) => "Android has not started".into(),
                Err(why) => why,
            };
            if began.elapsed() > START_LIMIT {
                return Err(format!("it could not be reached: {why}"));
            }
            let _ = self.adb.disconnect(&serial);
            sleep(Duration::from_secs(1));
        }
    }

    fn let_go(&self, serial: &str) {
        let _ = self.adb.disconnect(serial);
    }

    /// Pause a phone. All that is on it stays.
    pub fn stop(self: &Arc<Self>, name: &str) -> Result<(), String> {
        self.end(name, State::Stopping)
    }

    /// Delete a phone and all that is on it.
    pub fn remove(self: &Arc<Self>, name: &str) -> Result<(), String> {
        self.end(name, State::Removing)
    }

    fn end(self: &Arc<Self>, name: &str, how: State) -> Result<(), String> {
        let mut list = self.list();
        let entry = list.phones.get_mut(name);
        let entry = entry.ok_or_else(|| format!("there is no cloud phone {name}"))?;
        match entry.state {
            State::Starting => return Err(format!("{name} is still starting")),
            State::Off if how == State::Stopping => return Ok(()),
            now if now == how => return Ok(()),
            State::Stopping | State::Removing => return Err(format!("{name} is being stopped")),
            State::On | State::Off => {}
        }
        if entry.id.is_none() {
            list.phones.remove(name);
            return Ok(());
        }
        (entry.state, entry.problem) = (how, None);
        let (serial, tunnel) = (entry.serial(), entry.tunnel.take());
        drop(list);
        let (me, name) = (Arc::clone(self), name.to_owned());
        thread::spawn(move || {
            me.let_go(&serial);
            drop(tunnel);
            me.put_down(&name);
        });
        Ok(())
    }

    /// Pauses or deletes one at E2B, as its state says.
    fn put_down(&self, name: &str) {
        let (id, remove) = {
            let list = self.list();
            let Some(entry) = list.phones.get(name) else {
                return;
            };
            (
                entry.id.clone().unwrap_or_default(),
                entry.state == State::Removing,
            )
        };
        let told = match remove {
            true => self.ask("DELETE", &format!("/sandboxes/{id}"), None),
            false => self.ask("POST", &format!("/sandboxes/{id}/pause"), Some(json!({}))),
        };
        let mut list = self.list();
        match told {
            // 404: it was deleted already, by hand.
            Ok(_) | Err((404, _)) if remove => {
                list.phones.remove(name);
            }
            told => {
                if let Some(entry) = list.phones.get_mut(name) {
                    entry.state = State::Off;
                    entry.paused = Some(Instant::now());
                    // 409: it was paused already.
                    if let Err((status, why)) = told {
                        if status != 409 {
                            let end = "E2B pauses it by itself when its time is over";
                            entry.problem = Some(format!("{why}. {end}"));
                        }
                    }
                }
            }
        }
    }

    pub fn summary(&self) -> Value {
        let list = self.list();
        let show = |(name, entry): (&String, &Entry)| json!({"name": name, "state": entry.state.word(), "id": entry.serial(), "problem": entry.problem});
        json!({
            "phones": list.phones.iter().map(show).collect::<Vec<_>>(),
            "running": list.phones.values().filter(|entry| entry.state.runs()).count(),
            "most": self.with.most, "idle_minutes": self.with.idle.as_secs() / 60,
            "ready": list.known, "problem": list.problem,
        })
    }
}

/// `GET /v1/cloud` lists the phones. A POST with a name and an `action` starts,
/// stops or removes one, and answers before that is done.
pub fn route(cloud: Option<&Arc<Cloud>>, method: &str, body: &[u8]) -> Reply<Response> {
    let ok = |value: Value| Ok((200, "application/json", value.to_string().into_bytes()));
    let Some(cloud) = cloud else {
        return match method {
            "GET" => ok(json!({"off": true, "phones": []})),
            _ => Err(ApiError(409, OFF.into())),
        };
    };
    match method {
        "GET" => ok(cloud.summary()),
        "POST" => {
            let value: Value = serde_json::from_slice(body).map_err(ApiError::bad)?;
            let name = value["name"].as_str().unwrap_or_default();
            let done = match value["action"].as_str() {
                Some("start") => cloud.start(name),
                Some("stop") => cloud.stop(name),
                Some("remove") => cloud.remove(name),
                _ => Err("action is start, stop or remove".into()),
            };
            done.map_err(|why| ApiError(409, why))?;
            ok(cloud.summary())
        }
        _ => Err(ApiError::missing()),
    }
}

pub const OFF: &str =
    "cloud phones are off: start `surface serve` with E2B_API_KEY and SURFACE_CLOUD_IMAGE";

pub const USAGE: &str = "usage: surface cloud list
       surface cloud start NAME
       surface cloud stop NAME      pauses it, with all that is on it
       surface cloud remove NAME    deletes it, with all that is on it";

/// `surface cloud …`, through the `surface serve` that runs.
pub fn command(
    ask: impl Fn(&str, Option<Value>) -> Result<Value, String>,
    args: &[String],
) -> Result<String, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let list = || ask("/v1/cloud", None);
    let (action, name) = match words.as_slice() {
        ["list"] => {
            let now = list()?;
            if now["off"] == true {
                return Err(OFF.into());
            }
            let phones = now["phones"].as_array().map_or(&[][..], Vec::as_slice);
            let mut lines: Vec<String> = phones
                .iter()
                .map(|phone| {
                    let text = |name: &str| phone[name].as_str().unwrap_or("");
                    let line = format!("{:<24} {:<9} {}", text("name"), text("state"), text("id"));
                    [&line, text("problem")].join("  ").trim_end().to_owned()
                })
                .collect();
            lines.push(match now["problem"].as_str() {
                Some(why) => why.into(),
                None => format!("{} of at most {} run", now["running"], now["most"]),
            });
            return Ok(lines.join("\n"));
        }
        [action @ ("start" | "stop" | "remove"), name] => (*action, *name),
        _ => return Err(USAGE.into()),
    };
    ask("/v1/cloud", Some(json!({"name": name, "action": action})))?;
    let began = Instant::now();
    while began.elapsed() < SLOW + START_LIMIT {
        let now = list()?;
        let phones = now["phones"].as_array().map_or(&[][..], Vec::as_slice);
        let phone = phones.iter().find(|phone| phone["name"] == name);
        let text = |field: &str| phone.and_then(|phone| phone[field].as_str());
        match (action, text("state")) {
            ("start", Some("on")) => {
                return Ok(format!(
                    "{name} is ready as {}",
                    text("id").unwrap_or_default()
                ))
            }
            ("stop", Some("off") | None) if text("problem").is_none() => {
                return Ok(format!("{name} is off"))
            }
            ("remove", None) => return Ok(format!("{name} is removed")),
            (_, Some("off")) => {
                let why = text("problem").unwrap_or("no reason was given");
                return Err(format!("{name}: {why}"));
            }
            _ => sleep(Duration::from_millis(500)),
        }
    }
    Err(format!("{name} took too long"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{Read, Write},
        os::unix::fs::PermissionsExt,
        path::PathBuf,
    };

    /// A stand-in for E2B: its machines, and what it was asked.
    #[derive(Default)]
    struct World {
        machines: Vec<Value>,
        asked: Vec<(String, Value)>,
        open_to_all: bool,
    }

    struct Set {
        world: Arc<Mutex<World>>,
        cloud: Arc<Cloud>,
        folder: PathBuf,
    }

    impl Drop for Set {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn machine(id: &str, name: &str, port: u16, state: &str) -> Value {
        let label = json!({LABEL: PHONE, "name": name, "port": port.to_string()});
        json!({"sandboxID": id, "state": state, "metadata": label})
    }

    fn answer(world: &mut World, method: &str, path: &str, body: Value) -> (u16, Value) {
        world.asked.push((format!("{method} {path}"), body.clone()));
        let parts: Vec<&str> = path.split(['/', '?']).skip(1).collect();
        let find = |world: &World, id: &str| {
            let is = |machine: &Value| machine["sandboxID"] == id;
            world.machines.iter().position(is)
        };
        match (method, parts.as_slice()) {
            ("GET", ["v2", "sandboxes", ..]) => (200, world.machines.clone().into()),
            ("POST", ["sandboxes"]) => {
                let id = format!("new{}", world.machines.len());
                let mut made =
                    json!({"sandboxID": id, "state": "running", "metadata": body["metadata"]});
                world.machines.push(made.clone());
                if !world.open_to_all {
                    made["trafficAccessToken"] = "door".into();
                }
                (201, made)
            }
            ("DELETE", ["sandboxes", id]) => match find(world, id) {
                Some(at) => {
                    world.machines.remove(at);
                    (204, Value::Null)
                }
                None => (404, json!({"message": "no such machine"})),
            },
            ("POST", ["sandboxes", id, what]) => {
                let Some(at) = find(world, id) else {
                    return (404, json!({"message": "no such machine"}));
                };
                let state = if *what == "pause" {
                    "paused"
                } else {
                    "running"
                };
                world.machines[at]["state"] = state.into();
                (200, json!({"sandboxID": id, "trafficAccessToken": "door"}))
            }
            _ => (400, Value::Null),
        }
    }

    fn set(most: usize, machines: Vec<Value>) -> Set {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let folder = env::temp_dir().join(format!("surface-cloud-{}-{n}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // Knows the phones that it was connected to, all of them alike.
        let adb = folder.join("adb");
        let script = "#!/bin/sh\ncd \"$(dirname \"$0\")\"\ncase \"$1\" in\nconnect) touch \"on-$2\"; echo \"connected to $2\";;\ndisconnect) rm -f \"on-$2\";;\ndevices) echo List; for f in on-*; do [ -e \"$f\" ] && printf '%s\\tdevice\\n' \"${f#on-}\"; done;;\n-s) echo 1; echo Lite_A; echo Copy; echo 14; echo ' size: 320x640'; echo ' density: 160';;\nesac\nexit 0\n";
        fs::write(&adb, script).unwrap();
        fs::set_permissions(&adb, fs::Permissions::from_mode(0o755)).unwrap();

        let world = Arc::new(Mutex::new(World {
            machines,
            ..World::default()
        }));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mine = Arc::clone(&world);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut raw = Vec::new();
                let (head, body) = loop {
                    let mut part = [0; 4096];
                    let n = stream.read(&mut part).unwrap();
                    raw.extend_from_slice(&part[..n]);
                    let text = String::from_utf8(raw.clone()).unwrap();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "));
                    if body.len() >= length.map_or(0, |length| length.parse().unwrap()) {
                        break (head.to_owned(), body.to_owned());
                    }
                };
                assert!(head.contains("X-API-KEY: key"), "{head}");
                let mut first = head.split(' ');
                let (method, path) = (first.next().unwrap(), first.next().unwrap());
                let body = serde_json::from_str(&body).unwrap_or_default();
                let (status, told) = answer(&mut mine.lock().unwrap(), method, path, body);
                let told = if status == 204 {
                    String::new()
                } else {
                    told.to_string()
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n",
                    told.len()
                );
                let _ = stream.write_all((head + &told).as_bytes());
            }
        });
        let with = Settings {
            key: "key".into(),
            image: "image".into(),
            most,
            idle: Duration::from_secs(1800),
            url,
            first_port: 21_000 + n as u16 * 1000,
            door: |_| ("127.0.0.1".into(), 9, false),
        };
        let adb = Adb::new(adb.to_str().unwrap());
        let phones = Arc::new(Phones::new(adb.clone(), None));
        let cloud = Cloud::new(with, adb, phones);
        Set {
            world,
            cloud,
            folder,
        }
    }

    impl Set {
        fn phone(&self, name: &str) -> Value {
            let now = self.cloud.summary();
            let phones = now["phones"].as_array().unwrap();
            let phone = phones.iter().find(|phone| phone["name"] == name);
            phone.cloned().unwrap_or_default()
        }

        fn reach(&self, name: &str, state: &str) -> Value {
            for _ in 0..500 {
                let phone = self.phone(name);
                if phone["state"].as_str().unwrap_or("gone") == state {
                    return phone;
                }
                sleep(Duration::from_millis(20));
            }
            panic!("{name} is not {state}: {}", self.cloud.summary());
        }

        fn asked(&self, what: &str) -> Vec<Value> {
            let world = self.world.lock().unwrap();
            let fits = world.asked.iter().filter(|(ask, _)| ask == what);
            fits.map(|(_, body)| body.clone()).collect()
        }
    }

    #[test]
    fn a_phone_is_made_closed_to_others_paused_started_again_and_removed() {
        let set = set(2, vec![]);
        assert!(
            set.cloud.start("A").is_err(),
            "before E2B said what there is"
        );
        set.cloud.tick();
        set.cloud.start("A").unwrap();
        let id = set.reach("A", "on")["id"].clone();
        let made = &set.asked("POST /sandboxes")[0];
        assert_eq!(made["network"]["allowPublicTraffic"], false);
        assert_eq!(made["autoPause"], true);
        assert_eq!(made["timeout"], 1800);
        assert_eq!(made["templateID"], "image");

        set.cloud.stop("A").unwrap();
        set.reach("A", "off");
        assert_eq!(set.asked("POST /sandboxes/new0/pause").len(), 1);
        set.cloud.start("A").unwrap();
        assert_eq!(set.reach("A", "on")["id"], id, "it keeps its address");
        assert_eq!(
            set.asked("POST /sandboxes").len(),
            1,
            "no second one is made"
        );

        set.cloud.remove("A").unwrap();
        set.reach("A", "gone");
        assert!(set.world.lock().unwrap().machines.is_empty());
    }

    #[test]
    fn no_more_run_than_allowed() {
        let set = set(1, vec![]);
        set.cloud.tick();
        set.cloud.start("A").unwrap();
        // Counted from the moment it is asked for, and not when it is on.
        assert!(set.cloud.start("B").unwrap_err().contains("allows 1"));
        set.reach("A", "on");
        set.cloud.stop("A").unwrap();
        set.reach("A", "off");
        set.cloud.start("B").unwrap();
        set.reach("B", "on");
        assert!(set.cloud.start("A").is_err());
    }

    #[test]
    fn machines_that_are_not_surfaces_are_left_alone() {
        let mut other = machine("other", "A", 5990, "running");
        other["metadata"][LABEL] = "something".into();
        let bare = json!({"sandboxID": "bare", "state": "running", "metadata": {}});
        let set = set(3, vec![other, bare]);
        set.cloud.tick();
        assert_eq!(set.cloud.summary()["phones"], json!([]));
        assert!(set.cloud.remove("A").is_err());
        assert_eq!(set.world.lock().unwrap().machines.len(), 2);
    }

    #[test]
    fn a_restart_takes_up_what_runs_and_leaves_what_is_paused() {
        let run = machine("m1", "A", 5991, "running");
        let set = set(3, vec![run, machine("m2", "B", 5992, "paused")]);
        set.cloud.tick();
        assert_eq!(set.reach("A", "on")["id"], "127.0.0.1:5991");
        assert_eq!(set.phone("B")["state"], "off");
        assert!(set.asked("POST /sandboxes/m2/connect").is_empty());
        // E2B paused one by itself, and one was deleted by hand.
        {
            let mut world = set.world.lock().unwrap();
            world.machines[0]["state"] = "paused".into();
            world.machines.remove(1);
        }
        set.cloud.tick();
        set.reach("A", "off");
        set.reach("B", "gone");
    }

    #[test]
    fn only_a_phone_in_use_is_kept_running() {
        let set = set(3, vec![machine("m1", "Shop_1", 5993, "running")]);
        set.cloud.tick();
        set.reach("Shop_1", "on");
        let phones = &set.cloud.phones;
        phones.look();
        let phone = phones.get("127.0.0.1:5993").expect("a phone");
        let shown = phone.summary();
        // By its own name, and not as an emulator of this computer.
        assert_eq!(
            (&shown["name"], &shown["emulated"]),
            (&json!("Shop 1"), &json!(false))
        );
        let told = || set.asked("POST /sandboxes/m1/timeout").len();
        set.cloud.tick();
        assert_eq!(told(), 0);
        phones
            .claim(&json!({"agent": "a", "id": "127.0.0.1:5993", "seconds": 60}))
            .unwrap();
        set.cloud.tick();
        assert_eq!(told(), 1);
    }

    #[test]
    fn a_phone_of_another_surface_is_not_paused() {
        let theirs = TcpListener::bind("127.0.0.1:5994").unwrap();
        let set = set(3, vec![machine("m1", "A", 5994, "running")]);
        set.cloud.tick();
        for _ in 0..500 {
            if !set.phone("A")["problem"].is_null() {
                break;
            }
            sleep(Duration::from_millis(20));
        }
        assert!(set.phone("A")["problem"].as_str().unwrap().contains("5994"));
        set.cloud.tick();
        assert_eq!(set.world.lock().unwrap().machines[0]["state"], "running");
        assert!(set.asked("POST /sandboxes/m1/pause").is_empty());
        drop(theirs);
        set.cloud.start("A").unwrap();
        set.reach("A", "on");
    }

    #[test]
    fn a_phone_that_others_could_reach_is_not_used() {
        let set = set(3, vec![]);
        set.world.lock().unwrap().open_to_all = true;
        set.cloud.tick();
        set.cloud.start("A").unwrap();
        let phone = set.reach("A", "off");
        assert!(phone["problem"].as_str().unwrap().contains("did not close"));
        assert_eq!(set.asked("POST /sandboxes/new0/pause").len(), 1);
    }
}
