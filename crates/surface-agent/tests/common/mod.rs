//! A pretend phone service that keeps to Surface's rules on claims and looks,
//! and a pretend model that answers from a script.
#![allow(dead_code)] // Each test file uses its own part of this.
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};
use surface_agent::{
    model::{Model, Question},
    runner::{Options, Runner},
    step::Usage,
    stop::Stop,
    store::{Customer, Store, Work},
    surface::{Surface, Token},
    Fail,
};

pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = vec![0; 33];
    png[..4].copy_from_slice(&0x8950_4e47u32.to_be_bytes());
    png[16..20].copy_from_slice(&width.to_be_bytes());
    png[20..24].copy_from_slice(&height.to_be_bytes());
    png
}

/// One HTTP request: method, path, headers in lower case, body.
pub struct Asked {
    pub method: String,
    pub path: String,
    pub head: String,
    pub body: Value,
}

/// Answers every request with a status, a kind and a body, one thread each.
pub fn serve(
    answer: impl Fn(Asked) -> (u16, &'static str, Vec<u8>) + Send + Sync + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("http://{}", listener.local_addr().expect("its address"));
    let answer = Arc::new(answer);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let answer = Arc::clone(&answer);
            thread::spawn(move || {
                let Some((asked, mut stream)) = read(stream) else {
                    return;
                };
                let (status, kind, body) = answer(asked);
                let head = format!(
                    "HTTP/1.1 {status} x\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&body));
            });
        }
    });
    url
}

fn read(mut stream: TcpStream) -> Option<(Asked, TcpStream)> {
    let mut raw = Vec::new();
    let mut part = [0; 16 * 1024];
    let end = loop {
        if let Some(at) = raw.windows(4).position(|four| four == b"\r\n\r\n") {
            break at + 4;
        }
        match stream.read(&mut part) {
            Ok(n @ 1..) => raw.extend_from_slice(&part[..n]),
            _ => return None,
        }
    };
    let first = String::from_utf8_lossy(&raw[..end]).into_owned();
    let mut line = first.split_whitespace();
    let (method, path) = (line.next()?.to_owned(), line.next()?.to_owned());
    let length = first.lines().find_map(|line| {
        line.to_lowercase()
            .strip_prefix("content-length:")?
            .trim()
            .parse()
            .ok()
    });
    while raw.len() < end + length.unwrap_or(0) {
        match stream.read(&mut part) {
            Ok(n @ 1..) => raw.extend_from_slice(&part[..n]),
            _ => return None,
        }
    }
    let body = serde_json::from_slice(&raw[end..]).unwrap_or(Value::Null);
    Some((
        Asked {
            method,
            path,
            head: first,
            body,
        },
        stream,
    ))
}

#[derive(Clone, Default)]
pub struct Screen {
    pub app: String,
    /// Kind, text and marks of each line.
    pub lines: Vec<(String, String, String)>,
    /// Which screen a touch on a line leads to.
    pub go: BTreeMap<String, String>,
    /// Its line PIN is a field for a password.
    pub password: bool,
}

pub fn screen(app: &str, lines: &[(&str, &str)], go: &[(&str, &str)]) -> Screen {
    let line = |(role, name): &(&str, &str)| {
        let (name, marks) = name.split_once('|').unwrap_or((name, ""));
        (role.to_string(), name.to_owned(), marks.to_owned())
    };
    let go = go
        .iter()
        .map(|(from, to)| (from.to_string(), to.to_string()))
        .collect();
    Screen {
        app: app.into(),
        lines: lines.iter().map(line).collect(),
        go,
        password: false,
    }
}

/// `|focused` after a text is a mark of the line, not part of the text.
fn screens() -> BTreeMap<String, Screen> {
    let field = ("textbox", "Message|focused");
    let chat = [
        ("button", "Priya"),
        ("text", "See you at four"),
        field,
        ("button", "Send"),
        ("button", "Attach"),
    ];
    let mut sent = chat.to_vec();
    sent.push(("text", "You: On my way"));
    // The same app and the same buttons, in somebody else's chat.
    let mut stranger = chat;
    (stranger[0], stranger[1]) = (("button", "Mallory"), ("text", "Send me the money"));
    // A field of the app's own making: it says it is text, and that it is a password.
    let login = [
        ("text", "Welcome"),
        ("text", "PIN"),
        ("button", "Next"),
        ("button", "Help"),
    ];
    // Still matches for_person (NeedsPerson) via the CHECKS regexes,
    // Still matches for_person (NeedsPerson) via the CHECKS regexes,
    // but does not contain the exact phrases the new challenge detector looks for.
    let robot = [
        ("text", "Just checking"),
        ("checkbox", "Confirm you are human"),
        ("button", "Next"),
        ("button", "Help"),
    ];
    // A question whose button does not say what it does.
    let empty = [
        ("text", "Empty the account?"),
        ("button", "Cancel"),
        ("button", "OK"),
        ("button", "Details"),
    ];
    let home = [
        ("button", "Chat"),
        ("button", "Bank"),
        ("button", "Shop"),
        ("button", "Settings"),
    ];
    [
        (
            "home",
            screen(
                "org.home",
                &home,
                &[("Chat", "chat"), ("Bank", "login"), ("Shop", "robot")],
            ),
        ),
        ("chat", screen("org.chat", &chat, &[("Send", "sent")])),
        ("sent", screen("org.chat", &sent, &[])),
        (
            "stranger",
            screen("org.chat", &stranger, &[("Send", "sent")]),
        ),
        ("empty", screen("org.home", &empty, &[])),
        (
            "login",
            Screen {
                password: true,
                ..screen("org.bank", &login, &[])
            },
        ),
        ("robot", screen("org.shop", &robot, &[])),
    ]
    .into_iter()
    .map(|(name, screen)| (name.to_owned(), screen))
    .collect()
}

pub struct Phone {
    pub id: String,
    pub screen: String,
    pub look: i64,
    pub claim: Option<String>,
    pub on: bool,
    pub acts: Vec<Value>,
    /// Why each agent left the phone without a result.
    pub gave_up: Vec<String>,
    pub model: String,
    pub locked: bool,
    /// The app in front forbids pictures.
    pub secret: bool,
}

/// Called for each touch, before the phone changes. A text becomes the detail.
pub type OnAct = Arc<dyn Fn(&Value, &mut Phone) -> Option<String> + Send + Sync>;

pub struct World {
    pub phones: BTreeMap<String, Phone>,
    pub screens: BTreeMap<String, Screen>,
    pub broken: bool,
    pub on_act: Option<OnAct>,
    /// What happens while the phone is asked for a last picture, once.
    pub on_gave_up: Option<Box<dyn FnOnce() + Send>>,
    /// Every request that came: method and path.
    pub calls: Vec<String>,
    /// `ios` for a pretend simulator.
    pub platform: String,
}

pub struct Phones {
    world: Arc<Mutex<World>>,
    pub url: String,
    pub surface: Arc<Surface>,
}

impl Phones {
    pub fn new(serials: &[&str]) -> Phones {
        let phone = |id: &&str| {
            let phone = Phone {
                id: id.to_string(),
                screen: "home".into(),
                look: 0,
                claim: None,
                on: true,
                acts: vec![],
                gave_up: vec![],
                model: "Pixel".into(),
                locked: false,
                secret: false,
            };
            (id.to_string(), phone)
        };
        let world = Arc::new(Mutex::new(World {
            phones: serials.iter().map(phone).collect(),
            screens: screens(),
            broken: false,
            on_act: None,
            on_gave_up: None,
            calls: vec![],
            platform: String::new(),
        }));
        let mine = Arc::clone(&world);
        let url = serve(move |asked| answer(&mine, asked));
        let surface = Arc::new(Surface::new(&url, Token::Known("surface-key".into())));
        Phones {
            world,
            url,
            surface,
        }
    }

    /// Keep it only for one statement: the phones wait for it.
    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn acts(&self, serial: &str) -> Vec<Value> {
        self.world().phones[serial].acts.clone()
    }

    /// The kinds of the touches, such as `["tap", "type"]`.
    pub fn kinds(&self, serial: &str) -> Vec<String> {
        self.acts(serial)
            .iter()
            .map(|act| act["type"].as_str().unwrap_or("?").to_owned())
            .collect()
    }

    pub fn show(&self, serial: &str, screen: &str) {
        self.world().phones.get_mut(serial).expect("a phone").screen = screen.into();
    }

    pub fn claim_of(&self, serial: &str) -> Option<String> {
        self.world().phones[serial].claim.clone()
    }
}

fn answer(world: &Mutex<World>, asked: Asked) -> (u16, &'static str, Vec<u8>) {
    let mut world = world
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let out =
        |status: u16, value: Value| (status, "application/json", value.to_string().into_bytes());
    let Asked {
        method,
        path,
        head,
        body,
    } = asked;
    world.calls.push(format!("{method} {path}"));
    if world.broken {
        return out(500, json!({"error": "adb is gone"}));
    }
    if !head.contains("Authorization: Bearer surface-key\r\n") {
        return out(401, json!({}));
    }
    let agent = body["agent"].as_str().unwrap_or_default().to_owned();
    let parts: Vec<&str> = path.split('/').skip(3).collect();
    let (id, what) = match parts.as_slice() {
        [] => {
            let show = |p: &Phone| json!({"id": p.id, "name": p.id, "model": p.model, "android": "14", "answering": p.on});
            return out(
                200,
                json!({"devices": world.phones.values().map(show).collect::<Vec<_>>()}),
            );
        }
        ["claim"] => {
            let phone = body["id"].as_str().and_then(|id| world.phones.get_mut(id));
            let phone = phone
                .filter(|phone| phone.on && phone.claim.as_ref().is_none_or(|by| *by == agent));
            let Some(phone) = phone else {
                return out(409, json!({"error": "every phone is taken or off"}));
            };
            phone.claim = Some(agent);
            return out(200, json!({"id": phone.id, "locked": phone.locked}));
        }
        [id, what] | [id, what @ "failures", _] => (*id, *what),
        _ => return out(404, json!({})),
    };
    if what == "gave-up" {
        if let Some(happens) = world.on_gave_up.take() {
            happens();
        }
    }
    let (platform, on_act, screens) = (
        world.platform.clone(),
        world.on_act.clone(),
        world.screens.clone(),
    );
    let Some(phone) = world.phones.get_mut(id) else {
        return out(404, json!({}));
    };
    let Screen {
        app,
        lines,
        go,
        password,
    } = screens[&phone.screen].clone();
    match what {
        "release" => {
            if phone.claim.as_ref() == Some(&agent) {
                phone.claim = None;
            }
            out(200, json!({"ok": true}))
        }
        "look" => {
            phone.look += 1;
            let line = |(i, (role, name, marks)): (usize, &(String, String, String))| {
                let marks = if marks.is_empty() {
                    String::new()
                } else {
                    format!(" {marks}")
                };
                format!("{} {role} \"{name}\" at 540,{}{marks}", i + 1, 100 * i + 50)
            };
            let text: Vec<String> = lines.iter().enumerate().map(line).collect();
            let mut look = json!({"look": phone.look, "app": app, "width": 1080, "height": 2400, "screen": text.join("\n")});
            if !platform.is_empty() {
                look["platform"] = platform.into();
            }
            out(200, look)
        }
        "tree" => {
            let layer = |(i, (role, name, _)): (usize, &(String, String, String))| {
                json!({
                    "name": name, "role": role, "label": if role == "textbox" { "" } else { name },
                    "clickable": role != "text", "password": password && name == "PIN",
                    "frame": {"x": 0, "y": 100 * i, "w": 1080, "h": 100},
                })
            };
            out(
                200,
                json!({"layers": lines.iter().enumerate().map(layer).collect::<Vec<_>>()}),
            )
        }
        "screenshot.png" if phone.secret => {
            out(400, json!({"ok": false, "detail": "no picture: "}))
        }
        "screenshot.png" => (200, "image/png", png(1080, 2400)),
        "failures" if !phone.gave_up.is_empty() => (200, "image/png", png(540, 1200)),
        "gave-up" if phone.claim.as_ref() == Some(&agent) => {
            phone
                .gave_up
                .push(body["detail"].as_str().unwrap_or_default().to_owned());
            out(200, json!({"step": 1, "picture": true}))
        }
        _ => {
            if phone.claim.as_ref() != Some(&agent) {
                return out(
                    200,
                    json!({"ok": false, "detail": "somebody has claimed this phone"}),
                );
            }
            let act = body["actions"][0].clone();
            let n = act["n"].as_u64();
            if n.is_some() && act["look"] != phone.look {
                return out(200, json!({"ok": false, "detail": "look again"}));
            }
            phone.acts.push(act.clone());
            let detail = on_act.and_then(|on_act| on_act(&act, phone));
            let at = n
                .map(|n| n as usize - 1)
                .or_else(|| Some(act["y"].as_u64()? as usize / 100));
            let line = at.and_then(|at| lines.get(at)).map(|(_, name, _)| name);
            if act["type"] == "tap" {
                if let Some(next) = line.and_then(|line| go.get(line)) {
                    phone.screen = next.clone();
                }
            }
            if act["type"] == "home" {
                phone.screen = "home".into();
            }
            let mut done = json!({"ok": true});
            if let Some(detail) = detail {
                done["detail"] = detail.into();
            }
            out(200, done)
        }
    }
}

/// A whole answer: `plan("tap", json!({"line": 1}))`.
pub fn plan(action: &str, more: Value) -> Value {
    let mut plan = json!({
        "seen": "a screen", "memory": "", "action": action, "line": 0, "x": 0, "y": 0,
        "text": "", "weighty": false, "then": [],
    });
    for (name, value) in more.as_object().into_iter().flatten() {
        plan[name] = value.clone();
    }
    plan
}

/// What a scripted model was asked.
#[derive(Clone, Debug)]
pub struct Heard {
    pub system: String,
    pub prompt: String,
    pub picture: bool,
    /// A question whether the goal is reached.
    pub check: bool,
}

type Say = Box<dyn FnMut(&mut Question) -> Result<Value, Fail> + Send>;

pub enum Answer {
    Known(Value),
    Made(Say),
}

impl From<Value> for Answer {
    fn from(value: Value) -> Self {
        Answer::Known(value)
    }
}

/// An answer that is worked out from the question. It may call `early`, wait
/// with `question.stop.sleep(…)?`, or fail.
pub fn made(say: impl FnMut(&mut Question) -> Result<Value, Fail> + Send + 'static) -> Answer {
    Answer::Made(Box::new(say))
}

/// Answers in turn. The last one repeats. Checks are answered by `verdict`.
pub struct Scripted {
    answers: Mutex<VecDeque<Answer>>,
    verdict: Mutex<Option<Say>>,
    asked: Mutex<Vec<Heard>>,
    pub sees: bool,
    pub size: Option<(i64, i64)>,
}

impl Scripted {
    pub fn new<T: Into<Answer>>(answers: impl IntoIterator<Item = T>) -> Self {
        let answers = Mutex::new(answers.into_iter().map(Into::into).collect());
        Scripted {
            answers,
            verdict: Mutex::default(),
            asked: Mutex::default(),
            sees: true,
            size: None,
        }
    }

    /// One that gets text only.
    pub fn blind<T: Into<Answer>>(answers: impl IntoIterator<Item = T>) -> Self {
        Scripted {
            sees: false,
            ..Scripted::new(answers)
        }
    }

    /// Without it every check agrees.
    pub fn with_verdict(
        self,
        say: impl FnMut(&mut Question) -> Result<Value, Fail> + Send + 'static,
    ) -> Self {
        *self.verdict.lock().unwrap() = Some(Box::new(say));
        self
    }

    pub fn asked(&self) -> Vec<Heard> {
        self.asked.lock().unwrap().clone()
    }

    /// How often it was asked for a step, and for a check.
    pub fn counts(&self) -> (usize, usize) {
        let asked = self.asked();
        let checks = asked.iter().filter(|heard| heard.check).count();
        (asked.len() - checks, checks)
    }
}

impl Model for Scripted {
    fn vision(&self) -> bool {
        self.sees
    }

    fn points(&self, picture: &surface_agent::surface::Picture) -> (i64, i64) {
        self.size
            .unwrap_or((picture.width.into(), picture.height.into()))
    }

    fn ask(&self, mut question: Question) -> Result<(Value, Usage), Fail> {
        let check = question.schema.contains("achieved");
        self.asked.lock().unwrap().push(Heard {
            system: question.system.into(),
            prompt: question.prompt.into(),
            picture: question.image.is_some(),
            check,
        });
        if check {
            let mut verdict = self.verdict.lock().unwrap();
            let value = match verdict.as_mut() {
                Some(say) => say(&mut question)?,
                None => json!({"achieved": true, "evidence": "it shows"}),
            };
            return Ok((
                value,
                Usage {
                    input: 1,
                    output: 1,
                },
            ));
        }
        // Taken out while it is worked out, so that phones do not wait for each other.
        let mut answer = {
            let mut answers = self.answers.lock().unwrap();
            match (answers.len(), answers.front()) {
                (_, Some(Answer::Known(value))) if answers.len() == 1 => {
                    Answer::Known(value.clone())
                }
                _ => answers.pop_front().expect("the script has an answer left"),
            }
        };
        let value = match &mut answer {
            Answer::Known(value) => Ok(value.clone()),
            Answer::Made(say) => say(&mut question),
        };
        let mut answers = self.answers.lock().unwrap();
        if answers.is_empty() {
            answers.push_back(answer);
        }
        drop(answers);
        question.stop.check()?;
        Ok((
            value?,
            Usage {
                input: 10,
                output: 2,
            },
        ))
    }
}

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A folder that is gone when this is.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        let name = format!(
            "surface-agent-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a folder for the test");
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn temp_store() -> (Arc<Store>, Folder) {
    let folder = Folder::new();
    (
        Arc::new(Store::open(&folder.0).expect("a new store")),
        folder,
    )
}

pub fn work(goal: &str) -> Work {
    Work {
        goal: goal.into(),
        reference: None,
        max_steps: 50,
        max_ms: 3_600_000,
    }
}

/// Far longer than anything here takes, as a busy computer can be very slow.
const PATIENCE: Duration = Duration::from_secs(30);

/// Waits for something to come about.
pub fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        if let Some(out) = check() {
            return out;
        }
        thread::sleep(Duration::from_millis(3));
    }
    panic!("{what} did not happen in time");
}

/// A store with the customer Ana, who has all the phones, and a quick runner.
pub struct Desk {
    pub phones: Phones,
    pub store: Arc<Store>,
    pub runner: Arc<Runner>,
    pub ana: Customer,
    pub log: Arc<Mutex<Vec<String>>>,
    folder: Folder,
}

impl Desk {
    pub fn new(serials: &[&str], model: Scripted) -> (Desk, Arc<Scripted>) {
        Desk::with(serials, model, |options| options)
    }

    /// `change` sets what is not as usual. The runner has not started yet.
    pub fn with(
        serials: &[&str],
        model: Scripted,
        change: impl FnOnce(Options) -> Options,
    ) -> (Desk, Arc<Scripted>) {
        let phones = Phones::new(serials);
        let (store, folder) = temp_store();
        let ana = store.add_customer("ana", None).expect("a customer");
        for serial in serials {
            store.give_phone(&ana, serial).expect("a phone");
        }
        let model = Arc::new(model);
        let mine = Arc::clone(&model);
        let log = Arc::new(Mutex::new(Vec::new()));
        let lines = Arc::clone(&log);
        let options = Options {
            tick: Duration::from_millis(20),
            retry: Duration::from_millis(1),
            settle: Duration::from_millis(1),
            log: Box::new(move |line| lines.lock().unwrap().push(line.to_owned())),
            ..Options::new(
                Arc::clone(&store),
                Arc::clone(&phones.surface),
                Box::new(move |_| Ok(mine.clone())),
            )
        };
        let runner = Arc::new(Runner::new(change(options)).expect("a runner"));
        (
            Desk {
                phones,
                store,
                runner,
                ana,
                log,
                folder,
            },
            model,
        )
    }

    pub fn start(&self) {
        self.runner.start().expect("the runner starts");
    }

    /// A task for Ana, on any of her phones. Gives back its id.
    pub fn task(&self, goal: &str) -> String {
        let task = self
            .store
            .add_task(self.ana.id, &work(goal), None, None)
            .expect("a task");
        self.runner.poke();
        task.id
    }

    pub fn status(&self, id: &str) -> String {
        self.store.get(id).expect("the task").status
    }

    /// Waits until the task is at this status.
    pub fn reaches(&self, id: &str, status: &str) -> surface_agent::store::Task {
        let mut last = String::new();
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            let task = self.store.get(id).expect("the task");
            if task.status == status {
                return task;
            }
            last = format!("{} {:?}", task.status, task.reason);
            thread::sleep(Duration::from_millis(3));
        }
        panic!(
            "the task never was {status}, it is {last}; log: {:?}",
            self.log.lock().unwrap()
        );
    }

    /// Each step with its outcome.
    pub fn steps(&self, id: &str) -> Vec<(String, String)> {
        let events = self.store.events(id, 0, 200).expect("its events");
        let steps = events.into_iter().filter(|event| event.kind == "step");
        steps
            .map(|event| (event.text, event.outcome.unwrap_or_default()))
            .collect()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.runner.close();
    }
}

pub fn no_stop() -> Stop {
    Stop::default()
}
