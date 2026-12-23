use crate::session::{Route, Session};
use crate::spec::AppSpec;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const MAX_ACTIONS: usize = 1024;
const MAX_HISTORY_BYTES: usize = 1_048_576;
pub(crate) const MAX_ROUTES: usize = 128;

#[derive(Deserialize)]
struct Snapshot {
    app: String,
    device: String,
    nav: Vec<Route>,
    storage: Map<String, Value>,
    fields: BTreeMap<String, String>,
    memory: Map<String, Value>,
    #[serde(default)]
    focused: String,
    #[serde(default)]
    scrolls: BTreeMap<String, f32>,
    #[serde(default)]
    missing_apis: Vec<String>,
    #[serde(default)]
    actions: Vec<Value>,
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    dropped_actions: u64,
}

impl Session {
    pub(crate) fn remember_action(&mut self, value: &Value) {
        let text = value.to_string().into_boxed_str();
        let bytes = text.len();
        if bytes > MAX_HISTORY_BYTES {
            self.dropped_actions = self.dropped_actions.saturating_add(1);
            return;
        }
        while self.actions.len() >= MAX_ACTIONS || self.history_bytes + bytes > MAX_HISTORY_BYTES {
            self.history_bytes -= self.actions.remove(0).len();
            self.dropped_actions = self.dropped_actions.saturating_add(1);
        }
        self.actions.push(text);
        self.history_bytes += bytes;
    }

    pub fn recording(&self) -> Value {
        let actions: Vec<Value> = self
            .actions
            .iter()
            .filter_map(|text| serde_json::from_str(text).ok())
            .collect();
        json!({
            "app": self.app.name, "device":self.device.name, "nav":self.nav,
            "storage":self.storage,"fields":self.fields,"memory":self.memory,
            "focused":self.focused,"scrolls":self.scrolls,"missing_apis":self.missing,
            "actions":actions,"revision":self.revision,"dropped_actions":self.dropped_actions
        })
    }

    pub fn resume(app: impl Into<Arc<AppSpec>>, recording: &Value) -> Result<Self, String> {
        let app = app.into();
        let saved: Snapshot = serde_json::from_value(recording.clone())
            .map_err(|e| format!("invalid recording: {e}"))?;
        if app.name != saved.app {
            return Err("recording belongs to another app".into());
        }
        if saved.nav.is_empty()
            || saved.nav.len() > MAX_ROUTES
            || saved.nav.iter().any(|r| !app.screens.contains_key(&r.name))
        {
            return Err("invalid recorded navigation".into());
        }
        if saved.scrolls.values().any(|v| !v.is_finite() || *v < 0.0) {
            return Err("invalid recorded offsets".into());
        }
        let mut session = Self::open(app, &saved.device)?;
        session.storage = saved.storage;
        session.fields = saved.fields;
        session.memory = saved.memory;
        session.nav = saved.nav;
        session.focused = saved.focused;
        session.scrolls = saved.scrolls;
        session.missing = saved.missing_apis;
        session.revision = saved.revision;
        session.dropped_actions = saved.dropped_actions;
        for action in saved.actions {
            session.remember_action(&action);
        }
        session.rebuild(false)?;
        if !session.focused.is_empty() && !session.surface.nodes.iter().any(|n| n.focused()) {
            return Err("recorded field is not on the active screen".into());
        }
        session.begin_history();
        Ok(session)
    }
}
