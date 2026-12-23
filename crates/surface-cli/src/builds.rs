//! Packaged web apps that are open. They are listed and driven as the simulated
//! screens are, but each has a browser of its own.
use crate::server::{doing, ok, ApiError, Response, Result};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};
use surface_android::record::{Activity, Notes};
use surface_runtime::spec::{device, Device};
use surface_webapp::{Fault, Package, WebApp};

/// Each takes a few hundred megabytes for its browser.
const MAX_OPEN: usize = 4;

impl From<Fault> for ApiError {
    fn from(fault: Fault) -> Self {
        Self(fault.status, fault.detail)
    }
}

struct Open {
    app: WebApp,
    device: Device,
    activity: Activity,
    notes: Notes,
    number: u64,
    touched: Instant,
    _place: Place,
}

struct Entry {
    /// None once it is closed.
    state: Mutex<Option<Open>>,
    summary: Mutex<Value>,
}

#[derive(Default)]
pub struct Builds {
    open: Mutex<BTreeMap<String, Arc<Entry>>>,
    /// Open ones and those that are starting.
    taken: Arc<AtomicUsize>,
}

/// A place among the few that may be open, given back when it is dropped.
struct Place(Arc<AtomicUsize>);
impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn hold<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

impl Open {
    fn summary(&self, id: &str) -> Value {
        let (a, latest) = (&self.activity, self.app.latest());
        json!({"id": id, "number": self.number,
            "device": {"name": self.device.name, "width": self.device.width, "height": self.device.height},
            "agent": a.agent, "actor": a.actor, "doing": a.doing, "failed": a.failed, "cursor": a.cursor_json(),
            "actions": a.count, "open_notes": self.notes.waiting(), "frame": 0, "revision": latest.revision,
            "nav": [latest.scene["title"]], "animating": false, "app": self.app.info["name"], "chat": null,
            "package": self.app.info, "frame_ids": self.app.revisions()})
    }

    fn act(&mut self, value: &Value) -> Value {
        let mut input = value.clone();
        if let Some(fields) = input.as_object_mut() {
            fields.retain(|name, _| !matches!(name.as_str(), "agent" | "by" | "name"));
        }
        self.app.touched = None;
        let mut out = self.app.act(&input);
        let kind = if input.get("actions").is_some() {
            "script"
        } else {
            input["type"].as_str().unwrap_or_default()
        };
        let touched = self.app.touched.as_ref();
        if let Some(doing) = doing(kind, &input, touched.map(|touch| touch.name.as_str())) {
            let activity = &mut self.activity;
            activity.begin(value);
            activity.doing = doing;
            if let Some(touch) = touched {
                activity.cursor = Some((touch.at.0 as f32, touch.at.1 as f32));
            }
            activity.end(
                out["ok"] == true,
                out["detail"].as_str().unwrap_or_default(),
            );
        }
        out["open_notes"] = json!(self.notes.waiting());
        out
    }

    fn route(&mut self, id: &str, method: &str, rest: &[&str], value: &Value) -> Result<Response> {
        let png = |bytes| Ok((200, "image/png", bytes));
        Ok(ok(match (method, rest) {
            ("POST", ["actions"]) => self.act(value),
            ("GET", []) => self.summary(id),
            ("GET", ["screen"]) => {
                let latest = self.app.latest();
                json!({"nav": [latest.scene["title"]], "revision": latest.revision, "animating": false,
                    "device": {"name": self.device.name, "width": self.device.width, "height": self.device.height, "hz": self.device.hz}})
            }
            ("GET", ["tree"]) => self.app.scene()?,
            ("GET", ["observe"]) => {
                let mut scene = self.app.scene()?;
                scene["revision"] = json!(self.app.latest().revision);
                scene
            }
            ("GET", ["screenshot.png"]) => return png(self.app.screenshot()?),
            ("GET", ["frames", name]) => {
                let number = name.strip_suffix(".png").unwrap_or(name);
                let shot = number.parse().ok().and_then(|n| self.app.shot(n));
                let shot = shot.ok_or_else(ApiError::missing)?;
                if name.ends_with(".png") {
                    return png(shot.png.clone());
                }
                shot.scene.clone()
            }
            ("GET", ["log"]) => self.activity.log_json(),
            ("GET", ["notes"]) => self.notes.json(),
            ("POST", ["notes"]) => {
                let app = self.app.info["name"].as_str().unwrap_or_default();
                self.notes.add(value, app).map_err(ApiError::bad)?
            }
            ("POST", ["notes", note]) => {
                let note = note.parse().map_err(|_| ApiError::missing())?;
                self.notes.update(note, value).map_err(ApiError::bad)?
            }
            _ => return Err(ApiError::missing()),
        }))
    }
}

impl Builds {
    pub fn open(&self, id: String, number: u64, package: Vec<u8>) -> Result<Value> {
        let Some(package) = Package::detect(package)? else {
            return Err(ApiError(
                422,
                "the screens of this app are not web pages, so it needs a phone".into(),
            ));
        };
        let place = Place(Arc::clone(&self.taken));
        if self.taken.fetch_add(1, Ordering::Relaxed) >= MAX_OPEN {
            return Err(ApiError(
                409,
                format!("close a packaged app before opening another ({MAX_OPEN} are open)"),
            ));
        }
        let device = device("phone");
        let open = Open {
            app: WebApp::open(package, device.width as u32, device.height as u32)?,
            device,
            activity: Activity::default(),
            notes: Notes::default(),
            number,
            touched: Instant::now(),
            _place: place,
        };
        let summary = open.summary(&id);
        let entry = Entry {
            summary: Mutex::new(summary.clone()),
            state: Mutex::new(Some(open)),
        };
        hold(&self.open).insert(id, Arc::new(entry));
        Ok(summary)
    }

    pub fn has(&self, id: &str) -> bool {
        hold(&self.open).contains_key(id)
    }

    pub fn summaries(&self) -> Vec<Value> {
        let open = hold(&self.open);
        open.values().map(|e| hold(&e.summary).clone()).collect()
    }

    pub fn route(&self, id: &str, method: &str, rest: &[&str], value: &Value) -> Result<Response> {
        let entry = hold(&self.open).get(id).cloned();
        let entry = entry.ok_or_else(ApiError::missing)?;
        let mut state = hold(&entry.state);
        if (method, rest) == ("DELETE", &[]) {
            hold(&self.open).remove(id);
            state.take();
            return Ok(ok(
                json!({"ok": true, "output": {"ok": true, "closed": true}}),
            ));
        }
        let open = state.as_mut().ok_or_else(ApiError::missing)?;
        open.touched = Instant::now();
        let out = open.route(id, method, rest, value);
        *hold(&entry.summary) = open.summary(id);
        out
    }

    /// Close what nobody has used for a while.
    pub fn expire(&self, now: Instant, idle: Duration) {
        hold(&self.open).retain(|_, entry| {
            let Ok(mut state) = entry.state.try_lock() else {
                return true;
            };
            let used = |open: &Open| now.saturating_duration_since(open.touched) < idle;
            let keep = state.as_ref().is_some_and(used);
            if !keep {
                // A browser takes a moment to close, and this runs on the clock.
                let old = state.take();
                thread::spawn(move || drop(old));
            }
            keep
        });
    }
}
