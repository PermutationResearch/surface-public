//! The phones, as Surface's own service offers them.
use crate::{
    lock,
    screen::Layer,
    stop::Stop,
    web::{self, Reply},
    Fail,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

/// Surface turns away the 65th request it is asked at once. The rest are for
/// whoever else uses it, such as its own page.
const AT_ONCE: usize = 48;
const MINUTE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Line {
    busy: usize,
    next: u64,
    waiting: VecDeque<u64>,
}

/// Lets so many go on together, and the others in the order they came.
pub struct Turns {
    most: usize,
    line: Arc<(Mutex<Line>, Condvar)>,
}

impl Turns {
    pub fn new(most: usize) -> Self {
        Turns {
            most,
            line: Arc::default(),
        }
    }

    pub fn take<T>(&self, stop: &Stop, work: impl FnOnce() -> T) -> Result<T, Fail> {
        let (line, moved) = &*self.line;
        let wake = Arc::clone(&self.line);
        // Whoever holds the lock has either seen the stop or waits already.
        let _hook = stop.then(move || {
            drop(lock(&wake.0));
            wake.1.notify_all();
        });
        let mut now = lock(line);
        let mine = now.next;
        now.next += 1;
        now.waiting.push_back(mine);
        while now.busy >= self.most || now.waiting.front() != Some(&mine) {
            if stop.stopped() {
                now.waiting.retain(|ticket| *ticket != mine);
                drop(now);
                moved.notify_all();
                return Err(Fail::Stopped);
            }
            now = moved
                .wait(now)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        now.waiting.pop_front();
        now.busy += 1;
        drop(now);
        // More than one place can be free.
        moved.notify_all();
        let _turn = Turn(&self.line);
        Ok(work())
    }
}

struct Turn<'a>(&'a (Mutex<Line>, Condvar));

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(&self.0 .0).busy -= 1;
        self.0 .1.notify_all();
    }
}

/// A PNG, with the size it says it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Picture {
    pub fn read(png: Vec<u8>) -> Option<Self> {
        let number = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
        let (width, height) = (number(16)?, number(20)?);
        (number(0)? == 0x8950_4e47).then_some(Picture { width, height, png })
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Look {
    pub look: i64,
    pub app: String,
    pub width: f64,
    pub height: f64,
    pub screen: String,
    pub platform: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Phone {
    pub id: String,
    pub name: Value,
    pub model: Value,
    pub android: Value,
    pub answering: bool,
}

pub enum Token {
    Known(String),
    /// Read again each time, as Surface can be started after this.
    File(PathBuf),
}

pub struct Surface {
    url: String,
    token: Token,
    turns: Turns,
}

impl Surface {
    pub fn new(url: &str, token: Token) -> Self {
        let url = url.trim_end_matches('/').to_owned();
        Surface {
            url,
            token,
            turns: Turns::new(AT_ONCE),
        }
    }

    fn send(
        &self,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
        stop: &Stop,
    ) -> Result<Reply, Fail> {
        let token = match &self.token {
            Token::Known(token) => token.clone(),
            Token::File(file) => fs::read_to_string(file).map_err(|_| {
                Fail::service(format!("Surface's token is not in {}", file.display()))
            })?,
        };
        let body = body.map(|body| body.to_string());
        let request = web::Request {
            method: if body.is_some() { "POST" } else { "GET" },
            url: &format!("{}{path}", self.url),
            headers: &[
                ("Authorization", format!("Bearer {}", token.trim())),
                ("Content-Type", "application/json".into()),
            ],
            body: body.as_deref().map(str::as_bytes),
            timeout,
            stop,
        };
        self.turns
            .take(stop, || web::send(&request))?
            .map_err(|why| match why {
                Some(why) => Fail::service(format!("Surface did not answer: {why}")),
                None => Fail::Stopped,
            })
    }

    fn call<T: for<'a> Deserialize<'a>>(
        &self,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
        stop: &Stop,
    ) -> Result<T, Fail> {
        let reply = self.send(path, body, timeout, stop)?;
        if !reply.ok() {
            return Err(refused(&reply));
        }
        serde_json::from_slice(&reply.body)
            .map_err(|error| Fail::service(format!("Surface gave an odd answer: {error}")))
    }

    pub fn phones(&self) -> Result<Vec<Phone>, Fail> {
        #[derive(Deserialize)]
        struct All {
            devices: Vec<Phone>,
        }
        Ok(self
            .call::<All>("/v1/devices", None, MINUTE, &Stop::default())?
            .devices)
    }

    /// Whether the phone, which is now this agent's, is locked.
    pub fn claim(
        &self,
        serial: &str,
        agent: &str,
        seconds: u64,
        stop: &Stop,
    ) -> Result<bool, Fail> {
        let body = json!({"id": serial, "agent": agent, "seconds": seconds});
        let claimed: Value = self.call("/v1/devices/claim", Some(body), MINUTE, stop)?;
        Ok(claimed["locked"] == true)
    }

    pub fn release(&self, serial: &str, agent: &str) -> Result<(), Fail> {
        let body = Some(json!({"agent": agent}));
        let path = format!("{}/release", phone(serial));
        self.call::<Value>(&path, body, Duration::from_secs(5), &Stop::default())
            .map(drop)
    }

    /// Have the phone keep a picture of where a task ended, for whoever wants to
    /// know why. The number is what the picture is asked for by.
    pub fn gave_up(&self, serial: &str, agent: &str, why: &str) -> Result<Option<u64>, Fail> {
        let body = Some(json!({"agent": agent, "detail": why}));
        let path = format!("{}/gave-up", phone(serial));
        let kept: Value = self.call(&path, body, Duration::from_secs(15), &Stop::default())?;
        Ok(kept["step"].as_u64().filter(|_| kept["picture"] == true))
    }

    /// None when Surface has let go of it, as it keeps only a few of each phone.
    pub fn ending(&self, serial: &str, step: u64) -> Result<Option<Vec<u8>>, Fail> {
        let path = format!("{}/failures/{step}.png", phone(serial));
        let reply = self.send(&path, None, MINUTE, &Stop::default())?;
        Ok(reply.ok().then_some(reply.body))
    }

    pub fn look(&self, serial: &str, stop: &Stop) -> Result<Look, Fail> {
        self.call(&format!("{}/look", phone(serial)), None, MINUTE, stop)
    }

    pub fn tree(&self, serial: &str, stop: &Stop) -> Result<Vec<Layer>, Fail> {
        #[derive(Deserialize)]
        struct Tree {
            layers: Vec<Layer>,
        }
        Ok(self
            .call::<Tree>(&format!("{}/tree", phone(serial)), None, MINUTE, stop)?
            .layers)
    }

    /// None when the app forbids it, as banks do.
    pub fn picture(&self, serial: &str, stop: &Stop) -> Result<Option<Picture>, Fail> {
        let reply = self.send(
            &format!("{}/screenshot.png", phone(serial)),
            None,
            MINUTE,
            stop,
        )?;
        if reply.status == 400 && reply.start(300).contains("no picture") {
            return Ok(None);
        }
        if !reply.ok() {
            return Err(refused(&reply));
        }
        Picture::read(reply.body)
            .map(Some)
            .ok_or_else(|| Fail::service("Surface sent no picture"))
    }

    /// Whether it was done, and what the phone says about it. This cannot be
    /// stopped: nobody would know then whether the phone was touched.
    pub fn act(&self, serial: &str, agent: &str, act: &Value) -> Result<(bool, String), Fail> {
        let body = json!({"agent": agent, "actions": [act]});
        let path = format!("{}/actions", phone(serial));
        let done: Value = self.call(&path, Some(body), 2 * MINUTE, &Stop::default())?;
        let detail = done["detail"].as_str().unwrap_or_default();
        Ok((done["ok"] == true, detail.to_owned()))
    }
}

fn refused(reply: &Reply) -> Fail {
    Fail::service(format!(
        "Surface answered {}: {}",
        reply.status,
        reply.start(300)
    ))
}

/// A phone's id holds letters, digits and `_.:-` only, all of which a path can
/// hold as they are. Surface does not take them in another form.
fn phone(serial: &str) -> String {
    format!("/v1/devices/{serial}")
}
