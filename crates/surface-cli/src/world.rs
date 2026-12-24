//! The registry protects membership only. Each session owns its chat and has
//! its own lock. A small cached summary keeps listing independent of log I/O.
use crate::{
    apps::Apps,
    builds::Builds,
    media::Media,
    server::{ApiError, Result},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use surface_android::record::{Activity, Notes};
use surface_optchat::{Chat, Facts};
use surface_runtime::{condo_app, load_app_json, AppSpec, Session};

const MAX_SESSIONS: usize = 1024;
const IDLE: Duration = Duration::from_secs(30 * 60);

pub fn random_id() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| ApiError::internal("random generator unavailable"))?;
    Ok(format!("{:032x}", u128::from_le_bytes(bytes)))
}

pub struct Instance {
    pub session: Session,
    pub chat: Option<Chat>,
    pub activity: Activity,
    pub notes: Notes,
    /// Counts up, so screens can be told apart and listed in the order they opened.
    number: u64,
    pub touched: Instant,
    last_tick: Instant,
    pub closed: bool,
}
pub struct Entry {
    pub state: Mutex<Instance>,
    summary: Mutex<Value>,
}
impl Entry {
    pub fn lock(&self) -> Result<MutexGuard<'_, Instance>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| ApiError::internal("session failed"))?;
        if state.closed {
            return Err(ApiError::missing());
        }
        state.touched = Instant::now();
        Ok(state)
    }
    pub fn refresh(&self, id: &str, instance: &Instance) {
        *self.summary.lock().unwrap_or_else(|e| e.into_inner()) = instance.summary(id);
    }
}

impl Instance {
    fn summary(&self, id: &str) -> Value {
        let s = &self.session;
        let a = &self.activity;
        json!({"id": id,"number":self.number,"device":{"name":s.device.name,"width":s.device.width,"height":s.device.height},
 "agent":a.agent,"actor":a.actor,"doing":a.doing,"failed":a.failed,"cursor":a.cursor_json(),"actions":a.count,"open_notes":self.notes.waiting(),
 "frame":s.clock.frame,"revision":s.revision,"nav":s.nav_names(),"animating":s.animating(),"app":s.app.name,"frame_ids":s.frame_ids(),
 "chat":self.chat.as_ref().map(|c|json!({"id":c.id,"messages":c.len(),"session_id":c.session_id}))})
    }
    fn tick(&mut self, now: Instant) -> bool {
        let dt = Duration::from_secs_f64(1.0 / self.session.device.hz as f64);
        let mut dirty = false;
        while self.session.animating() && now.saturating_duration_since(self.last_tick) >= dt {
            dirty |= self.session.tick();
            self.last_tick += dt;
        }
        if !self.session.animating() {
            self.last_tick = now;
        }
        dirty
    }
}

pub struct World {
    pub apps: BTreeMap<String, Arc<AppSpec>>,
    entries: Mutex<BTreeMap<String, Arc<Entry>>>,
    opened: AtomicU64,
    pub builds: Builds,
    pub android_apps: Apps,
    pub media: Media,
    pub root: PathBuf,
}
impl World {
    pub fn new(root: PathBuf) -> Self {
        Self {
            apps: BTreeMap::from([("condo".into(), Arc::new(condo_app()))]),
            entries: Mutex::default(),
            opened: AtomicU64::new(0),
            builds: Builds::default(),
            android_apps: Apps::new(&root),
            media: Media::new(&root),
            root,
        }
    }
    fn registry(&self) -> MutexGuard<'_, BTreeMap<String, Arc<Entry>>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn entry(&self, id: &str) -> Result<Arc<Entry>> {
        self.registry()
            .get(id)
            .cloned()
            .ok_or_else(ApiError::missing)
    }
    pub fn summaries(&self) -> Vec<Value> {
        self.registry()
            .values()
            .map(|e| e.summary.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .chain(self.builds.summaries())
            .collect()
    }
    /// Open the app in an APK or IPA.
    pub fn open_build(&self, package: Vec<u8>) -> Result<Value> {
        let id = format!("s{}", random_id()?);
        self.builds.open(id, self.next_number(), package)
    }
    fn next_number(&self) -> u64 {
        self.opened.fetch_add(1, Ordering::Relaxed) + 1
    }
    pub fn close(&self, id: &str, state: &mut Instance) {
        state.closed = true;
        self.registry().remove(id);
    }
    pub fn tick(&self, now: Instant) {
        self.builds.expire(now, IDLE);
        let entries: Vec<_> = self
            .registry()
            .iter()
            .map(|(id, e)| (id.clone(), Arc::clone(e)))
            .collect();
        for (id, entry) in entries {
            if let Ok(mut state) = entry.state.try_lock() {
                if state.closed {
                    continue;
                }
                if now.saturating_duration_since(state.touched) >= IDLE {
                    self.close(&id, &mut state);
                } else if state.tick(now) {
                    entry.refresh(&id, &state);
                }
            }
        }
    }

    pub fn checkpoint(&self, state: &Instance) -> Result<()> {
        let Some(chat) = &state.chat else {
            return Ok(());
        };
        let dir = self.root.join(&chat.id);
        let temp = dir.join("session.tmp");
        let snapshot = json!({"spec":&*state.session.app,"resume":state.session.recording(),"budget":chat.budget});
        let file = fs::File::create(&temp).map_err(ApiError::storage)?;
        let mut writer = std::io::BufWriter::new(&file);
        serde_json::to_writer(&mut writer, &snapshot).map_err(ApiError::storage)?;
        std::io::Write::flush(&mut writer).map_err(ApiError::storage)?;
        file.sync_all().map_err(ApiError::storage)?;
        fs::rename(temp, dir.join("session.json")).map_err(ApiError::storage)
    }

    pub fn open(&self, request: &Value, with_chat: bool) -> Result<Value> {
        let fields = request
            .as_object()
            .ok_or_else(|| ApiError::bad("expected object"))?;
        for key in fields.keys() {
            if !(matches!(key.as_str(), "app" | "device" | "spec" | "resume")
                || (with_chat && matches!(key.as_str(), "restore" | "budget")))
            {
                return Err(ApiError::bad(format!("unknown field {key}")));
            }
        }
        if fields.contains_key("resume") && fields.contains_key("device") {
            return Err(ApiError::bad("resume already specifies the device"));
        }
        let restore = request.get("restore");
        let suffix = if let Some(value) = restore {
            let cid = value
                .as_str()
                .and_then(|s| s.strip_prefix('c'))
                .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(|| ApiError::bad("invalid chat id"))?;
            if !with_chat || request.as_object().is_none_or(|m| m.len() != 1) {
                return Err(ApiError::bad("restore requires only a chat id"));
            }
            cid.to_ascii_lowercase()
        } else {
            random_id()?
        };
        let id = format!("s{suffix}");
        let chat_id = format!("c{suffix}");
        let dir = self.root.join(&chat_id);
        let check_capacity = |entries: &BTreeMap<String, Arc<Entry>>| -> Result<()> {
            if entries.contains_key(&id) {
                return Err(ApiError(409, "chat already open".into()));
            }
            if entries.len() >= MAX_SESSIONS {
                return Err(ApiError(429, "session limit reached".into()));
            }
            Ok(())
        };
        check_capacity(&self.registry())?;
        let saved;
        let value = if restore.is_some() {
            let bytes = fs::read(dir.join("session.json")).map_err(|_| ApiError::missing())?;
            saved = serde_json::from_slice::<Value>(&bytes).map_err(ApiError::storage)?;
            &saved
        } else {
            request
        };
        let app = match (value.get("spec"), value.get("app")) {
            (Some(spec), None) => {
                Arc::new(load_app_json(&spec.to_string()).map_err(ApiError::bad)?)
            }
            (None, name) => {
                let name = name
                    .map_or(Some("condo"), Value::as_str)
                    .ok_or_else(|| ApiError::bad("invalid app"))?;
                self.apps
                    .get(name)
                    .cloned()
                    .ok_or_else(|| ApiError::bad("unknown app"))?
            }
            _ => return Err(ApiError::bad("choose either app or spec")),
        };
        let session = if let Some(recording) = value.get("resume") {
            if !recording.is_object() {
                return Err(ApiError::bad("expected recording object"));
            }
            Session::resume(app, recording)
        } else {
            let device = value
                .get("device")
                .map_or(Some("phone"), Value::as_str)
                .ok_or_else(|| ApiError::bad("invalid device"))?;
            if !matches!(device, "phone" | "phone120" | "tablet" | "narrow") {
                return Err(ApiError::bad("unknown device"));
            }
            Session::open(app, device)
        }
        .map_err(ApiError::bad)?;
        let created = json!({"id":id,"screen":session.screen()});
        let notes =
            Notes::open(with_chat.then(|| dir.join("notes.json"))).map_err(ApiError::storage)?;
        let mut chat = None;
        let response = if with_chat {
            let budget = value
                .get("budget")
                .map_or(Some(8), Value::as_u64)
                .filter(|b| (1..=256).contains(b))
                .ok_or_else(|| ApiError::bad("budget must be 1..256"))?;
            let mut c = Chat::new(chat_id.clone(), budget as usize);
            c.session_id = id.clone();
            c.attach_log_dir(dir).map_err(ApiError::storage)?;
            if restore.is_none() {
                c.append("agent", "session opened", Facts::excerpt("session opened"))
                    .map_err(ApiError::storage)?;
            }
            chat = Some(c);
            json!({"chat":{"id":chat_id,"session_id":id},"session":created})
        } else {
            created
        };
        let state = Instance {
            session,
            chat,
            activity: Activity::default(),
            notes,
            number: self.next_number(),
            touched: Instant::now(),
            last_tick: Instant::now(),
            closed: false,
        };
        if restore.is_none() {
            self.checkpoint(&state)?;
        }
        let entry = Entry {
            summary: Mutex::new(state.summary(&id)),
            state: Mutex::new(state),
        };
        let mut entries = self.registry();
        check_capacity(&entries)?;
        entries.insert(id, Arc::new(entry));
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busy_session_does_not_block_expiration_or_listing() {
        let world = World::new(std::env::temp_dir());
        let busy = world.open(&json!({}), false).unwrap();
        let idle = world.open(&json!({}), false).unwrap();
        let entry = world.entry(busy["id"].as_str().unwrap()).unwrap();
        let old = world.entry(idle["id"].as_str().unwrap()).unwrap();
        let guard = entry.lock().unwrap();
        world.tick(Instant::now() + IDLE);
        let summaries = world.summaries();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0]["id"], busy["id"]);
        assert!(old.lock().is_err());
        drop(guard);
        world.tick(Instant::now() + IDLE);
        assert!(world.summaries().is_empty());
    }
}
