//! One open app: what it shows, what is done on it, and the pictures so far.
use crate::{browser::Browser, Fault, Package, Result};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::Arc,
    thread::sleep,
    time::{Duration, Instant},
};

/// Debug only: what the page sees of a drag, with the list's position.
const WATCH: &str = r#"(() => {
  const list = document.getElementById('list');
  if (!list) return null;
  const log = window.dragLog = [];
  const start = performance.now();
  const note = (kind, y) => log.push([Math.round(performance.now() - start), kind, y ?? null, list.scrollTop]);
  if (!window.dragNote) {
    for (const kind of ['touchstart', 'touchmove', 'touchend', 'touchcancel'])
      document.addEventListener(kind, (event) => window.dragNote(kind, event.changedTouches[0]?.clientY), { capture: true, passive: true });
    list.addEventListener('scroll', () => window.dragNote('scroll'));
  }
  window.dragNote = note;
  let frames = 0;
  const frame = () => { if (window.dragNote !== note) return; note('frame'); if (++frames < 120) requestAnimationFrame(frame); };
  requestAnimationFrame(frame);
  return navigator.userAgent;
})()"#;

const LAYERS: &str = include_str!("../../../surface_app/layers.js");
const READY: &str = "location.hostname==='surface-app.invalid' && document.readyState==='complete' && document.body.children.length>0";
const MAX_SHOTS: usize = 32;
const MAX_SHOT_BYTES: usize = 16 << 20;
const MAX_ACTIONS: usize = 128;

/// The screen after a visible change.
pub struct Shot {
    pub revision: u64,
    pub scene: Value,
    pub png: Vec<u8>,
}

/// Where a finger was, and on what, when that is known.
pub struct Touch {
    pub at: (f64, f64),
    pub name: String,
}

pub struct WebApp {
    pub info: Value,
    pub width: u32,
    pub height: u32,
    /// The last touch.
    pub touched: Option<Touch>,
    browser: Browser,
    shots: VecDeque<Shot>,
}

fn pause(ms: u64) {
    sleep(Duration::from_millis(ms));
}

impl WebApp {
    pub fn open(package: Package, width: u32, height: u32) -> Result<Self> {
        let package = Arc::new(package);
        let mut app = Self {
            info: package.info.clone(),
            width,
            height,
            touched: None,
            browser: Browser::start(Arc::clone(&package))?,
            shots: VecDeque::new(),
        };
        app.browser.open(&package, width, height)?;
        app.loaded()?;
        app.keep("start")?;
        Ok(app)
    }

    fn loaded(&mut self) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until {
            if self.browser.evaluate(READY)? == true {
                pause(350);
                return Ok(());
            }
            pause(80);
        }
        let detail = "The app did not load its start page";
        Err(Fault::new(422, "APP_NOT_LOADED", detail))
    }

    pub fn latest(&self) -> &Shot {
        // One is kept when the app opens, and `keep` never drops the last.
        self.shots.back().expect("an open app has a picture")
    }

    pub fn shot(&self, revision: u64) -> Option<&Shot> {
        self.shots.iter().find(|shot| shot.revision == revision)
    }

    pub fn revisions(&self) -> Vec<u64> {
        self.shots.iter().map(|shot| shot.revision).collect()
    }

    pub fn screenshot(&mut self) -> Result<Vec<u8>> {
        self.browser.screenshot()
    }

    /// The parts of the screen that can be read or touched, and what the app
    /// asked for that Surface does not have.
    pub fn scene(&mut self) -> Result<Value> {
        let mut scene = self.browser.evaluate(LAYERS)?;
        if !scene["nodes"].is_array() {
            let detail = "The app has no readable page";
            return Err(Fault::new(422, "APP_NOT_LOADED", detail));
        }
        let mut missing = scene["unsupported"].as_array().cloned().unwrap_or_default();
        for line in self.browser.errors() {
            let plugin = line
                .split_once("\" plugin is not implemented")
                .and_then(|(before, _)| before.rsplit_once('"'))
                .map(|(_, name)| json!(name));
            if let Some(plugin) = plugin.filter(|plugin| !missing.contains(plugin)) {
                missing.push(plugin);
            }
        }
        missing.truncate(16);
        let title = scene["title"].as_str().filter(|title| !title.is_empty());
        let title = title.or(self.info["name"].as_str()).map(str::to_owned);
        Ok(
            json!({"width": self.width, "height": self.height, "title": title, "nodes": scene["nodes"].take(), "unsupported": missing}),
        )
    }

    /// Remember the screen if it looks different from the last one.
    fn keep(&mut self, action: &str) -> Result<()> {
        let mut scene = self.scene()?;
        scene["action"] = json!(action);
        let png = self.browser.screenshot()?;
        let revision = match self.shots.back() {
            Some(last) if last.png == png => return Ok(()),
            Some(last) => last.revision + 1,
            None => 0,
        };
        self.shots.push_back(Shot {
            revision,
            scene,
            png,
        });
        let heavy = |shots: &VecDeque<Shot>| {
            shots.iter().map(|s| s.png.len()).sum::<usize>() > MAX_SHOT_BYTES
        };
        while self.shots.len() > MAX_SHOTS || self.shots.len() > 1 && heavy(&self.shots) {
            self.shots.pop_front();
        }
        Ok(())
    }

    /// Do one action, or the list in `actions` up to the first that fails.
    pub fn act(&mut self, asked: &Value) -> Value {
        let list = match asked.get("actions") {
            None => std::slice::from_ref(asked),
            Some(list) => list.as_array().map_or(&[][..], Vec::as_slice),
        };
        let mut done = 0;
        let mut fault = None;
        if list.is_empty() || list.len() > MAX_ACTIONS {
            fault = Some(Fault::action("Expected 1 to 128 actions"));
        }
        while fault.is_none() && done < list.len() {
            match self.step(&list[done]) {
                Ok(()) => done += 1,
                Err(why) => fault = Some(why),
            }
        }
        let latest = self.latest();
        json!({
            "ok": fault.is_none(),
            "code": fault.as_ref().map(|fault| fault.code),
            "detail": fault.map_or(String::new(), |fault| fault.detail),
            "done": done,
            "revision": latest.revision,
            "title": latest.scene["title"],
        })
    }

    fn step(&mut self, a: &Value) -> Result<()> {
        let kind = a["type"]
            .as_str()
            .ok_or_else(|| Fault::action("Expected an action type"))?;
        if a.get("revision")
            .is_some_and(|r| *r != self.latest().revision)
        {
            let detail = "Inspect the current revision before acting";
            return Err(Fault::new(409, "STALE_REVISION", detail));
        }
        match kind {
            "assert" | "wait" => return self.expect(a, kind == "wait"),
            "tap" | "long_press" => {
                let at = match a.get("query") {
                    Some(query) => self.find(query)?,
                    None => (point(&json!([a["x"], a["y"]]))?, String::new()),
                };
                self.touch(at, kind == "long_press")?;
            }
            "type" => {
                let text = a["text"]
                    .as_str()
                    .ok_or_else(|| Fault::action("Expected text to type"))?;
                if let Some(query) = a.get("query") {
                    let at = self.find(query)?;
                    self.touch(at, false)?;
                }
                self.browser
                    .call("Input.insertText", json!({"text": text}))?;
            }
            "backspace" => self.key("Backspace", 8)?,
            "enter" | "return" => self.key("Enter", 13)?,
            "back" => {
                self.browser.evaluate("window.surfaceBack()")?;
            }
            "reload" => {
                self.browser.call("Page.reload", json!({}))?;
                pause(150);
                self.loaded()?;
            }
            "swipe" => {
                let (from, to) = (point(&a["from"])?, point(&a["to"])?);
                self.drag(from, to)?;
            }
            "scroll" => {
                let from = match a.get("from") {
                    Some(from) => point(from)?,
                    None => (f64::from(self.width / 2), f64::from(self.height) * 0.72),
                };
                let dy = a["dy"]
                    .as_f64()
                    .ok_or_else(|| Fault::action("Expected dy, how far to scroll"))?;
                self.scroll(from, dy)?;
            }
            _ => return Err(Fault::action(format!("A packaged app cannot do {kind}"))),
        }
        pause(180);
        self.keep(kind)
    }

    fn expect(&mut self, a: &Value, wait: bool) -> Result<()> {
        let query = match a.get("query") {
            Some(query) => Some(query.as_object().ok_or_else(|| {
                Fault::action("Expected a query with the element's label, role or testID")
            })?),
            None => None,
        };
        let text = match a.get("contains") {
            Some(text) => text
                .as_str()
                .ok_or_else(|| Fault::action("Expected text in contains"))?,
            None => "",
        };
        let most = a["ms"].as_f64().unwrap_or(2500.0).clamp(0.0, 5000.0);
        let until = Instant::now() + Duration::from_millis(if wait { most as u64 } else { 0 });
        loop {
            let scene = self.scene()?;
            let nodes = scene["nodes"].as_array().map_or(&[][..], Vec::as_slice);
            let fits = |node: &Value| {
                query.is_none_or(|query| {
                    query
                        .iter()
                        .all(|(key, value)| node.get(key) == Some(value))
                }) && node["label"]
                    .as_str()
                    .is_some_and(|label| label.contains(text))
            };
            if nodes.iter().any(fits) {
                return Ok(());
            }
            if Instant::now() >= until {
                let code = if wait {
                    "WAIT_TIMEOUT"
                } else {
                    "ASSERTION_FAILED"
                };
                return Err(Fault::new(400, code, "Nothing on the screen matches"));
            }
            pause(80);
        }
    }

    /// The middle of the first element that matches, and its name.
    fn find(&mut self, query: &Value) -> Result<((f64, f64), String)> {
        let query = query
            .as_object()
            .filter(|query| !query.is_empty())
            .ok_or_else(|| {
                Fault::action("Expected a query with the element's label, role or testID")
            })?;
        let scene = self.scene()?;
        let nodes = scene["nodes"].as_array().map_or(&[][..], Vec::as_slice);
        let node = nodes
            .iter()
            .find(|node| {
                query
                    .iter()
                    .all(|(key, value)| node.get(key) == Some(value))
            })
            .ok_or_else(|| Fault::new(400, "NOT_FOUND", "Nothing on the screen matches"))?;
        let side = |name: &str| node["frame"][name].as_f64().unwrap_or(0.0);
        let middle = (side("x") + side("w") / 2.0, side("y") + side("h") / 2.0);
        let name = node["label"].as_str().unwrap_or_default();
        Ok((middle, name.chars().take(60).collect()))
    }

    fn finger(&mut self, kind: &str, at: &[(f64, f64)]) -> Result<()> {
        let points = at.iter().map(|(x, y)| json!({"x": x, "y": y}));
        let points = points.collect::<Vec<_>>();
        let ask = json!({"type": kind, "touchPoints": points});
        self.browser.call("Input.dispatchTouchEvent", ask)?;
        Ok(())
    }

    fn touch(&mut self, (at, name): ((f64, f64), String), long: bool) -> Result<()> {
        self.touched = Some(Touch { at, name });
        self.finger("touchStart", &[at])?;
        if long {
            pause(650);
        }
        self.finger("touchEnd", &[])
    }

    fn drag(&mut self, (x, y): (f64, f64), (u, v): (f64, f64)) -> Result<()> {
        self.touched = Some(Touch {
            at: (u, v),
            name: String::new(),
        });
        let agent = self.browser.evaluate(WATCH)?;
        let begun = Instant::now();
        let mut sent = Vec::new();
        self.finger("touchStart", &[(x, y)])?;
        sent.push(begun.elapsed().as_millis());
        for i in 1..=10 {
            let part = f64::from(i) / 10.0;
            self.finger("touchMove", &[(x + (u - x) * part, y + (v - y) * part)])?;
            sent.push(begun.elapsed().as_millis());
            pause(15);
        }
        self.finger("touchEnd", &[])?;
        sent.push(begun.elapsed().as_millis());
        pause(180);
        let read = "JSON.stringify([document.getElementById('list')?.scrollTop, window.dragLog])";
        let soon = self.browser.evaluate(read)?;
        pause(1000);
        let top = "document.getElementById('list')?.scrollTop";
        let late = self.browser.evaluate(top)?;
        eprintln!("DRAG {y}->{v} agent={agent} answered_ms={sent:?}");
        eprintln!("DRAG after 180 ms: {soon}");
        eprintln!("DRAG a second later: {late}");
        Ok(())
    }

    /// Chrome moves the finger itself here. It allows for the first part of a
    /// drag, which does not scroll yet and is longer on a slow computer.
    fn scroll(&mut self, (x, y): (f64, f64), dy: f64) -> Result<()> {
        self.touched = Some(Touch {
            at: (x, y - dy),
            name: String::new(),
        });
        // Half a second at most, however far.
        let speed = (dy.abs() * 2.0).clamp(800.0, 1e6) as u32;
        let ask = json!({"x": x, "y": y, "yDistance": -dy, "speed": speed, "gestureSourceType": "touch", "preventFling": true});
        self.browser.call("Input.synthesizeScrollGesture", ask)?;
        Ok(())
    }

    fn key(&mut self, key: &str, code: u32) -> Result<()> {
        for kind in ["keyDown", "keyUp"] {
            // Enter breaks a line or sends a form only when it comes with its text.
            let text = if (key, kind) == ("Enter", "keyDown") {
                "\r"
            } else {
                ""
            };
            let ask = json!({"type": kind, "key": key, "code": key, "windowsVirtualKeyCode": code, "text": text});
            self.browser.call("Input.dispatchKeyEvent", ask)?;
        }
        Ok(())
    }
}

fn point(value: &Value) -> Result<(f64, f64)> {
    value
        .as_array()
        .and_then(|two| match two.as_slice() {
            [x, y] => Some((x.as_f64()?, y.as_f64()?)),
            _ => None,
        })
        .ok_or_else(|| Fault::action("Expected two numbers for a place on the screen"))
}
