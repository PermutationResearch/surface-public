//! One simulator session. State lives in this process: navigation, form fields,
//! app storage, and an action log that can be resumed. Agent memory is a
//! separate map so notes from the driving agent are not app data.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{json, Map, Value};
use surface_core::{
    accessibility, hit_test, layout, paint, scroll_ancestor, A11yNode, Clock, Frame, Widget,
};

use crate::build::{build, Built};
use crate::history::History;
use crate::keyboard::Rules;
use crate::recording::MAX_ROUTES;
use crate::spec::{device, AppSpec, Device};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Route {
    pub name: String,
    pub param: String,
}

#[derive(Clone, Debug)]
pub struct Query {
    pub key: String,
    pub test_id: String,
    pub role: String,
    pub label: String,
    pub contains: String,
}

const UNDER_KEYBOARD: &str = "the keyboard covers that place; scroll, or hide the keyboard first";

impl Query {
    pub fn empty() -> Self {
        Self {
            key: String::new(),
            test_id: String::new(),
            role: String::new(),
            label: String::new(),
            contains: String::new(),
        }
    }

    pub fn is_set(&self) -> bool {
        !self.key.is_empty()
            || !self.test_id.is_empty()
            || !self.role.is_empty()
            || !self.label.is_empty()
            || !self.contains.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct Claim {
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct ActionReport {
    pub revision: u64,
    pub code: Option<&'static str>,
    pub ok: bool,
    pub detail: String,
    pub nav: Vec<String>,
    pub animating: bool,
    pub frame: u64,
    pub claims: Vec<Claim>,
}

/// Where the last action touched the screen, and what was there.
#[derive(Clone, Debug)]
pub struct Touch {
    pub at: (f32, f32),
    pub name: String,
}

pub struct Session {
    pub revision: u64,
    pub touched: Option<Touch>,
    pub(crate) keys: Vec<String>,
    /// The control that a finger is held on, until the next action.
    pressed: Option<usize>,
    pub(crate) keyboard: Rules,
    pub(crate) history_bytes: usize,
    pub(crate) dropped_actions: u64,
    pub(crate) history: History,
    /// Shared with every other session of the same app.
    pub app: Arc<AppSpec>,
    pub device: Device,
    pub nav: Vec<Route>,
    pub storage: Map<String, Value>,
    pub fields: BTreeMap<String, String>,
    pub memory: Map<String, Value>,
    pub focused: String,
    pub scrolls: BTreeMap<String, f32>,
    pub missing: Vec<String>,
    /// Compact JSON text, one entry per remembered action.
    pub actions: Vec<Box<str>>,
    pub surface: surface_core::Surface,
    pub clock: Clock,
}

impl Session {
    pub fn open(app: impl Into<Arc<AppSpec>>, device_name: &str) -> Result<Self, String> {
        let app = app.into();
        let device = device(device_name);
        if device.name != device_name {
            return Err(format!("unknown device {device_name}"));
        }
        let storage = match &app.seed {
            Value::Object(map) => map.clone(),
            _ => Map::new(),
        };
        let nav = vec![Route {
            name: app.entry.clone(),
            param: String::new(),
        }];
        let focused = app.focus.clone();
        let width = device.width;
        let height = device.height;
        let hz = device.hz;
        let mut session = Self {
            revision: 0,
            touched: None,
            keys: Vec::new(),
            pressed: None,
            keyboard: Rules::default(),
            history_bytes: 0,
            dropped_actions: 0,
            history: History::default(),
            app,
            device,
            nav,
            storage,
            fields: BTreeMap::new(),
            memory: Map::new(),
            focused,
            scrolls: BTreeMap::new(),
            missing: Vec::new(),
            actions: Vec::new(),
            surface: surface_core::Surface::new(width, height),
            clock: Clock::new(hz),
        };
        session.rebuild(false)?;
        session.begin_history();
        Ok(session)
    }

    pub fn nav_names(&self) -> Vec<String> {
        self.nav.iter().map(|route| route.name.clone()).collect()
    }

    pub fn animating(&self) -> bool {
        self.clock.animating()
    }

    pub fn tick(&mut self) -> bool {
        let changed = self.clock.tick();
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
        changed
    }

    pub fn settle(&mut self) {
        for _ in 0..30 {
            if !self.animating() {
                break;
            }
            self.tick();
        }
    }

    pub fn tree(&self) -> A11yNode {
        accessibility(&self.surface)
    }

    /// The typeface the screen is drawn in: `apple` when the app asks for an
    /// iPhone's and this computer has it, and `inter` otherwise.
    pub fn font(&self) -> &'static str {
        if surface_core::font::APPLE_TEXT && self.app.font.as_deref() == Some("apple") {
            "apple"
        } else {
            "inter"
        }
    }

    pub fn screenshot(&self) -> Frame {
        paint(&self.surface, self.clock.opacity)
    }

    pub fn screen(&self) -> Value {
        json!({
            "nav": self.nav_names(),
            "param": self.nav.last().map(|route| route.param.clone()).unwrap_or_default(),
            "animating": self.animating(),
            "frame": self.clock.frame,
            "focused": self.focused,
            "keyboard": self.keyboard_json(),
            "revision": self.revision,
            "missing_apis": self.missing,
            "font": self.font(),
            "device": {"name": self.device.name, "width": self.device.width, "height": self.device.height, "hz": self.device.hz},
        })
    }

    pub fn act_json(&mut self, value: &Value, settle: bool) -> ActionReport {
        if let Some(expected) = value.get("revision") {
            if expected.as_u64() != Some(self.revision) {
                return self.error(
                    "STALE_REVISION",
                    "inspect the current revision before acting",
                );
            }
        }
        if let Err(reason) = validate_action(value) {
            return self.error("INVALID_ACTION", reason);
        }
        self.touched = None;
        let kind = value["type"].as_str().unwrap_or_default();
        if !matches!(kind, "wait" | "assert") && self.pressed.take().is_some() {
            if let Err(reason) = self.rebuild(false) {
                return self.fail(&reason);
            }
        }
        let report = self.act_json_inner(value);
        if !matches!(kind, "wait" | "assert") {
            self.revision = self.revision.saturating_add(1);
        }
        if settle && kind != "wait" {
            self.settle();
        }
        self.remember_action(value);
        self.remember_screen(kind);
        ActionReport {
            revision: self.revision,
            frame: self.clock.frame,
            animating: self.animating(),
            ..report
        }
    }

    pub fn run_script(&mut self, script: &Value) -> ActionReport {
        let Some(steps) = script.get("actions").and_then(Value::as_array) else {
            return self.error("INVALID_SCRIPT", "actions must be an array");
        };
        if steps.is_empty() || steps.len() > 1024 {
            return self.error("INVALID_SCRIPT", "expected 1 to 1024 actions");
        }
        for (index, step) in steps.iter().enumerate() {
            if let Err(reason) = validate_action(step) {
                return self.error("INVALID_SCRIPT", &format!("action {index}: {reason}"));
            }
        }
        let mut claims = Vec::new();
        let mut last = self.ok("");
        for (index, step) in steps.iter().enumerate() {
            let settle = step.get("settle").and_then(Value::as_bool).unwrap_or(true);
            last = self.act_json(step, settle);
            claims.append(&mut last.claims);
            if !last.ok {
                last.detail = format!("action {index}: {}", last.detail);
                break;
            }
        }
        last.claims = claims;
        last
    }

    fn act_json_inner(&mut self, value: &Value) -> ActionReport {
        let kind = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let query = query_from(value.get("query"));
        match kind {
            "tap" => match self.aim(value, &query) {
                Ok(id) => self.activate(id),
                Err(why) => why,
            },
            "press" => match self.aim(value, &query) {
                Ok(id) => self.press(id),
                Err(why) => why,
            },
            "type" => self.type_text(value, &query),
            "swipe" => self.swipe(value),
            "scroll" => self.scroll(value, &query),
            "back" => self.back(),
            "return" => self.press_return(),
            "open" => self.open_url(value.get("url").and_then(|v| v.as_str()).unwrap_or("")),
            "assert" => self.assert_step(value, &query),
            "wait" => self.wait(value, &query),
            "memory" => {
                let key = value.get("key").and_then(|v| v.as_str()).unwrap_or("");
                if key.is_empty() {
                    return self.fail("memory needs a key");
                }
                let stored = value.get("value").cloned().unwrap_or(Value::Null);
                if self.memory.len() >= 256 && !self.memory.contains_key(key)
                    || key.len() > 256
                    || stored.to_string().len() > 4096
                {
                    return self.error(
                        "LIMIT",
                        "memory allows 256 entries with 256-byte keys and 4096-byte values",
                    );
                }
                self.memory.insert(key.to_string(), stored);
                self.ok("remembered")
            }
            other => self.fail(&format!("unknown action {other}")),
        }
    }

    fn wait(&mut self, value: &Value, query: &Query) -> ActionReport {
        let condition = value.get("until").and_then(Value::as_str);
        if condition.is_none() && !query.is_set() {
            for _ in 0..value.get("frames").and_then(Value::as_u64).unwrap_or(1) {
                self.tick();
            }
            return self.ok("waited");
        }
        let max = value
            .get("max_frames")
            .and_then(Value::as_u64)
            .unwrap_or(30);
        for elapsed in 0..=max {
            let ready = if query.is_set() {
                (0..self.surface.nodes.len()).any(|id| self.visible(id) && self.matches(query, id))
            } else {
                !self.animating()
            };
            if ready {
                return self.ok("condition met");
            }
            if elapsed < max {
                self.tick();
            }
        }
        self.error("WAIT_TIMEOUT", "condition not met before frame limit")
    }

    /// Put a finger on a control and leave it there. It lets go, without having
    /// tapped, when the next action comes.
    fn press(&mut self, id: usize) -> ActionReport {
        self.pressed = Some(id);
        match self.rebuild(false) {
            Ok(()) => self.ok("pressed"),
            Err(reason) => self.fail(&reason),
        }
    }

    /// The control that a touch lands on.
    fn aim(&mut self, value: &Value, query: &Query) -> Result<usize, ActionReport> {
        let target = if query.is_set() {
            let id = match self.unique(query) {
                Ok(id) => id,
                Err((code, msg)) => return Err(self.error(code, msg)),
            };
            self.reveal(id);
            if !self.shown(id) {
                return Err(self.error("NOT_VISIBLE", "target is clipped or hidden"));
            }
            self.touch(id, None);
            if let Some(covered) = self.under_keyboard(id) {
                return Err(covered);
            }
            let (x, y) = self.middle(id);
            if let Some(hit) = hit_test(&self.surface, x, y) {
                let owner = self.action_owner(hit);
                if let Some(hid) = self.touch_hides_keyboard(hit, owner) {
                    return Err(hid);
                }
            }
            if !self.reachable(id) {
                return Err(self.error("NOT_ACTIONABLE", "target has no action or is obstructed"));
            }
            self.action_owner(id)
        } else {
            let x = value["x"].as_f64().unwrap_or_default() as f32;
            let y = value["y"].as_f64().unwrap_or_default() as f32;
            let hit = hit_test(&self.surface, x, y);
            // The control has to show, not the part of it that is touched.
            let owner = hit
                .and_then(|id| self.action_owner(id))
                .filter(|&id| self.shown(id));
            self.touch(owner.unwrap_or(self.surface.root), Some((x, y)));
            if self.keyboard_top().is_some_and(|top| y >= top) {
                return Err(self.error("NOT_ACTIONABLE", UNDER_KEYBOARD));
            }
            if let Some(hid) = hit.and_then(|hit| self.touch_hides_keyboard(hit, owner)) {
                return Err(hid);
            }
            owner
        };
        target.ok_or_else(|| self.error("NOT_ACTIONABLE", "tap missed an actionable control"))
    }

    fn middle(&self, id: usize) -> (f32, f32) {
        let node = &self.surface.nodes[id];
        node.frame.intersect(node.clip).center()
    }

    /// The refusal of a touch whose place the keyboard covers.
    fn under_keyboard(&self, id: usize) -> Option<ActionReport> {
        let top = self.keyboard_top()?;
        (self.middle(id).1 >= top).then(|| self.error("NOT_ACTIONABLE", UNDER_KEYBOARD))
    }

    pub(crate) fn touch(&mut self, id: usize, at: Option<(f32, f32)>) {
        let node = &self.surface.nodes[id];
        let label = node.a11y_label();
        let name = if label.trim().is_empty() {
            node.test_id.clone()
        } else {
            label.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        self.touched = Some(Touch {
            at: at.unwrap_or_else(|| self.middle(id)),
            name: name.chars().take(48).collect(),
        });
    }

    fn activate(&mut self, id: usize) -> ActionReport {
        let command = self.surface.nodes[id].command.clone();
        let field = self.surface.nodes[id].field_name.clone();
        let is_field = matches!(self.surface.nodes[id].widget, Widget::TextField { .. });
        if is_field {
            self.focused = field;
            if self.rebuild(false).is_err() {
                return self.fail("rebuild failed");
            }
            return self.ok("focused");
        }
        if command.is_empty() {
            return self.error("NOT_ACTIONABLE", "empty command");
        }
        self.run_command(&command)
    }

    fn type_text(&mut self, value: &Value, query: &Query) -> ActionReport {
        let id = if query.is_set() {
            match self.unique(query) {
                Ok(id) => id,
                Err((code, msg)) => return self.error(code, msg),
            }
        } else {
            let Some(id) = self.surface.nodes.iter().position(|n| n.focused()) else {
                return self.error("NO_FOCUS", "no focused field");
            };
            id
        };
        if !matches!(self.surface.nodes[id].widget, Widget::TextField { .. }) {
            return self.error("NOT_ACTIONABLE", "target is not a field");
        }
        // The keyboard may cover the very field it writes to.
        if !self.surface.nodes[id].focused() {
            self.reveal(id);
            if let Some(covered) = self.under_keyboard(id) {
                return covered;
            }
            if !self.shown(id) || !self.reachable(id) {
                return self.error("NOT_ACTIONABLE", "field is hidden, unnamed or obstructed");
            }
        }
        self.touch(id, None);
        let field = self.surface.nodes[id].field_name.clone();
        let text = value["text"].as_str().unwrap_or_default();
        let replace = value
            .get("replace")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let previous = self.fields.get(&field).map_or(0, String::len);
        if text.len() + if replace { 0 } else { previous } > 16384 {
            return self.error("LIMIT", "text field exceeds 16384 bytes");
        }
        self.focused = field;
        let slot = self.fields.entry(self.focused.clone()).or_default();
        if replace {
            *slot = text.to_string();
        } else {
            slot.push_str(text);
        }
        self.written()
    }

    /// Replaces what is in the field that has the focus.
    pub(crate) fn write(&mut self, text: String) -> ActionReport {
        if text.len() > 16384 {
            return self.error("LIMIT", "text field exceeds 16384 bytes");
        }
        self.fields.insert(self.focused.clone(), text);
        self.written()
    }

    fn written(&mut self) -> ActionReport {
        match self.rebuild(false) {
            Ok(()) => self.ok("typed"),
            Err(_) => self.fail("rebuild failed"),
        }
    }

    fn swipe(&mut self, value: &Value) -> ActionReport {
        let from = pair(value.get("from"));
        let to = pair(value.get("to"));
        let (Some((x1, y1)), Some((_x2, y2))) = (from, to) else {
            return self.fail("swipe needs from and to");
        };
        let Some(id) = hit_test(&self.surface, x1, y1).and_then(|hit| {
            scroll_ancestor(&self.surface, hit).or_else(|| {
                if matches!(self.surface.nodes[hit].widget, Widget::Scroll) {
                    Some(hit)
                } else {
                    None
                }
            })
        }) else {
            return self.fail("swipe did not start on a scroll view");
        };
        self.touch(id, to);
        let moved = y1 - y2;
        let ms = value.get("ms").and_then(Value::as_f64);
        self.offset_scroll(id, ms.map_or(moved, |ms| flick(moved, ms as f32)));
        self.drag_hides_keyboard(id);
        self.ok("swiped")
    }

    fn scroll(&mut self, value: &Value, query: &Query) -> ActionReport {
        let dy = value.get("dy").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let id = if query.is_set() {
            match self.unique(query) {
                Ok(id) => Some(id),
                Err((code, msg)) => return self.error(code, msg),
            }
        } else {
            self.surface
                .nodes
                .iter()
                .position(|node| matches!(node.widget, Widget::Scroll))
        };
        let Some(id) = id else {
            return self.fail("no scroll view");
        };
        if !matches!(self.surface.nodes[id].widget, Widget::Scroll) {
            let Some(scroll) = scroll_ancestor(&self.surface, id) else {
                return self.fail("query is not inside a scroll view");
            };
            self.touch(scroll, None);
            self.offset_scroll(scroll, dy);
            return self.ok("scrolled");
        }
        self.touch(id, None);
        self.offset_scroll(id, dy);
        self.ok("scrolled")
    }

    fn offset_scroll(&mut self, id: usize, dy: f32) {
        let key = self.keys[id].clone();
        let next = (self.surface.nodes[id].scroll_y + dy).max(0.0);
        // This moves the screen in place, where a rebuild makes a new one.
        let surface = &self.surface;
        self.history.before.get_or_insert_with(|| surface.clone());
        self.surface.nodes[id].scroll_y = next;
        layout(&mut self.surface);
        self.scrolls.insert(key, self.surface.nodes[id].scroll_y);
    }

    fn back(&mut self) -> ActionReport {
        if self.nav.len() <= 1 {
            return self.ok("already at the root");
        }
        self.navigate(self.nav[..self.nav.len() - 1].to_vec(), "back")
    }

    fn navigate(&mut self, routes: Vec<Route>, detail: &str) -> ActionReport {
        let old = std::mem::replace(&mut self.nav, routes);
        if let Err(error) = self.rebuild(true) {
            self.nav = old;
            return self.error("BUILD_FAILED", &error);
        }
        self.ok(detail)
    }

    fn open_url(&mut self, url: &str) -> ActionReport {
        let path = url
            .trim()
            .trim_start_matches("condo://")
            .trim_start_matches('/');
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        let Some(screen) = parts.next() else {
            return self.fail("empty link");
        };
        let param = parts.next().unwrap_or("").to_string();
        if !self.app.screens.contains_key(screen) {
            return self.fail(&format!("unknown screen {screen}"));
        }
        let routes = if screen == self.app.entry {
            vec![Route {
                name: screen.into(),
                param,
            }]
        } else {
            vec![
                Route {
                    name: self.app.entry.clone(),
                    param: String::new(),
                },
                Route {
                    name: screen.into(),
                    param,
                },
            ]
        };
        self.navigate(routes, "opened")
    }

    fn assert_step(&mut self, value: &Value, query: &Query) -> ActionReport {
        let mut claims = Vec::new();
        if let Some(nav) = value.get("nav").and_then(|v| v.as_str()) {
            let actual = self
                .nav
                .last()
                .map(|route| route.name.as_str())
                .unwrap_or("");
            let ok = actual == nav;
            claims.push(Claim {
                ok,
                detail: format!("nav is {actual}, expected {nav}"),
            });
        }
        if query.is_set() || value.get("contains").is_some() {
            let contains = value.get("contains").and_then(|v| v.as_str()).unwrap_or("");
            let mut looking = query.clone();
            if !looking.is_set() {
                looking.contains = contains.to_string();
            }
            let matched = (0..self.surface.nodes.len()).find(|&id| {
                self.matches(&looking, id)
                    && self.visible(id)
                    && self.surface.nodes[id].a11y_label().contains(contains)
            });
            match matched {
                Some(id) => claims.push(Claim {
                    ok: true,
                    detail: format!("Confirmed: {}", self.surface.nodes[id].a11y_label()),
                }),
                None => claims.push(Claim {
                    ok: false,
                    detail: "no visible element matched assertion".into(),
                }),
            }
        }
        if claims.is_empty() {
            claims.push(Claim {
                ok: false,
                detail: "assert had no condition".into(),
            });
        }
        let ok = claims.iter().all(|claim| claim.ok);
        ActionReport {
            revision: self.revision,
            code: (!ok).then_some("ASSERTION_FAILED"),
            ok,
            detail: claims
                .iter()
                .map(|c| c.detail.clone())
                .collect::<Vec<_>>()
                .join("; "),
            nav: self.nav_names(),
            animating: self.animating(),
            frame: self.clock.frame,
            claims,
        }
    }

    fn run_command(&mut self, command: &str) -> ActionReport {
        if command == "back" {
            return self.back();
        }
        if let Some(rest) = command.strip_prefix("go:") {
            let mut parts = rest.splitn(2, ':');
            let screen = parts.next().unwrap_or("");
            let param = parts.next().unwrap_or("").to_string();
            return self.go(screen, param);
        }
        if let Some(rest) = command.strip_prefix("submit:") {
            let mut parts = rest.splitn(2, ':');
            let fields = parts.next().unwrap_or("");
            let dest = parts.next().unwrap_or("").to_string();
            let names: Vec<String> = fields
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .collect();
            return self.submit(names, &dest);
        }
        if let Some(field) = command.strip_prefix("send:") {
            return self.send(field);
        }
        self.fail(&format!("unhandled command {command}"))
    }

    fn go(&mut self, screen: &str, param: String) -> ActionReport {
        if !self.app.screens.contains_key(screen) {
            return self.fail(&format!("unknown screen {screen}"));
        }
        if self.nav.len() >= MAX_ROUTES {
            return self.error("LIMIT", "navigation stack is full");
        }
        let mut routes = self.nav.clone();
        routes.push(Route {
            name: screen.into(),
            param,
        });
        self.navigate(routes, "navigated")
    }

    fn submit(&mut self, names: Vec<String>, dest: &str) -> ActionReport {
        for name in &names {
            let value = self
                .fields
                .get(name)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            if value.is_empty() {
                self.storage
                    .insert("error".into(), Value::String(format!("{name} is required")));
                let _ = self.rebuild(false);
                return self.fail(&format!("{name} is required"));
            }
        }
        let mut record = Map::new();
        for name in &names {
            record.insert(
                name.clone(),
                Value::String(self.fields.get(name).cloned().unwrap_or_default()),
            );
        }
        let old = self.storage.clone();
        if let Err(err) = self.append_record("submissions", Value::Object(record.clone())) {
            return self.error("STORAGE_ERROR", err);
        }
        self.storage.insert("last".into(), Value::Object(record));
        self.storage
            .insert("error".into(), Value::String(String::new()));
        let result = if dest.is_empty() {
            match self.rebuild(false) {
                Ok(()) => self.ok("submitted"),
                Err(err) => self.error("BUILD_FAILED", &err),
            }
        } else {
            self.go(dest, String::new())
        };
        if !result.ok {
            self.storage = old;
        }
        result
    }

    fn append_record(&mut self, list: &str, record: Value) -> Result<(), &'static str> {
        let entries = self
            .storage
            .entry(list)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or("expected a list in app storage")?;
        if entries.len() >= 1024
            || serde_json::to_vec(&entries)
                .map_err(|_| "invalid storage")?
                .len()
                + record.to_string().len()
                + 1
                > 1_048_576
        {
            return Err("app list exceeds 1024 entries or 1 MiB");
        }
        entries.push(record);
        Ok(())
    }

    fn send(&mut self, field: &str) -> ActionReport {
        let text = self.fields.get(field).cloned().unwrap_or_default();
        if text.trim().is_empty() {
            return self.fail("empty message");
        }
        let message = json!({"from": "you", "text": text});
        let old = self.storage.clone();
        if let Err(err) = self.append_record("messages", message) {
            return self.error("STORAGE_ERROR", err);
        }
        self.fields.insert(field.to_string(), String::new());
        if let Err(err) = self.rebuild(false) {
            self.storage = old;
            self.fields.insert(field.to_string(), text);
            return self.error("BUILD_FAILED", &err);
        }
        self.ok("sent")
    }

    fn reveal(&mut self, id: usize) {
        let mut parent = id;
        while let Some(scroll) = scroll_ancestor(&self.surface, parent) {
            parent = scroll;
            let mut viewport = self.surface.nodes[scroll].frame;
            if let Some(top) = self.keyboard_top() {
                viewport.h = viewport.h.min((top - viewport.y).max(0.0));
            }
            let target = self.surface.nodes[id].frame;
            let delta = if target.y < viewport.y {
                target.y - viewport.y
            } else if target.y + target.h > viewport.y + viewport.h {
                target.y + target.h - (viewport.y + viewport.h)
            } else {
                0.0
            };
            if delta.abs() > 0.5 {
                self.offset_scroll(scroll, delta);
            }
        }
    }

    /// A screen of the app and the keys of its elements. What it is given is all
    /// that the screen depends on.
    pub(crate) fn draw(
        &self,
        route: &Route,
        storage: &Map<String, Value>,
        fields: &BTreeMap<String, String>,
        focused: &str,
        scrolls: &BTreeMap<String, f32>,
    ) -> Result<(Built, Vec<String>), String> {
        let size = (self.device.width, self.device.height);
        let (name, param) = (&route.name, &route.param);
        let mut built = build(
            &self.app,
            name,
            param,
            storage,
            fields,
            (focused, self.pressed),
            size,
        )?;
        let keys = crate::observation::keys(&built.surface, name);
        let mut restored = false;
        for (node, key) in built.surface.nodes.iter_mut().zip(&keys) {
            if matches!(node.widget, Widget::Scroll) {
                if let Some(offset) = scrolls.get(key) {
                    node.scroll_y = *offset;
                    restored = true;
                }
            }
        }
        if restored {
            layout(&mut built.surface);
        }
        Ok((built, keys))
    }

    pub(crate) fn rebuild(&mut self, fade: bool) -> Result<(), String> {
        let route = self.nav.last().cloned().unwrap_or(Route {
            name: self.app.entry.clone(),
            param: String::new(),
        });
        let focused = if fade { "" } else { &self.focused };
        let (built, keys) =
            self.draw(&route, &self.storage, &self.fields, focused, &self.scrolls)?;
        for api in built.missing {
            if !self.missing.iter().any(|item| item == &api) {
                self.missing.push(api);
            }
        }
        let old = std::mem::replace(&mut self.surface, built.surface);
        self.history.before.get_or_insert(old);
        self.keyboard = built.keyboard;
        self.keys = keys;
        if fade {
            self.focused.clear();
            self.clock.start_fade();
        }
        Ok(())
    }

    pub fn ok(&self, detail: &str) -> ActionReport {
        ActionReport {
            code: None,
            revision: self.revision,
            ok: true,
            detail: detail.into(),
            nav: self.nav_names(),
            animating: self.animating(),
            frame: self.clock.frame,
            claims: Vec::new(),
        }
    }

    pub fn fail(&self, detail: &str) -> ActionReport {
        self.error("ACTION_FAILED", detail)
    }

    pub(crate) fn error(&self, code: &'static str, detail: &str) -> ActionReport {
        ActionReport {
            code: Some(code),
            revision: self.revision,
            ok: false,
            detail: detail.into(),
            nav: self.nav_names(),
            animating: self.animating(),
            frame: self.clock.frame,
            claims: Vec::new(),
        }
    }
}

fn query_from(value: Option<&Value>) -> Query {
    let Some(value) = value else {
        return Query::empty();
    };
    Query {
        key: value
            .get("key")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .into(),
        test_id: value
            .get("testID")
            .or_else(|| value.get("test_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .into(),
        role: value
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .into(),
        label: value
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .into(),
        contains: value
            .get("contains")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .into(),
    }
}

/// How far an iPhone's scroll view goes for a finger that moves `moved` units
/// in `ms` milliseconds and lets go. The view starts to follow 10 units late.
/// Then it keeps 0.998 of its speed every millisecond, which is iOS's usual
/// rate, and stops at 9 units a second. Measured on iOS 26.5, frame by frame.
fn flick(moved: f32, ms: f32) -> f32 {
    const KEPT: f32 = 0.998;
    const SLOWEST: f32 = 0.009;
    let dragged = (moved.abs() - 10.0).max(0.0);
    let speed = if dragged > 0.0 { moved.abs() / ms } else { 0.0 };
    let glide = (speed - SLOWEST).max(0.0) * KEPT / (1.0 - KEPT);
    (dragged + glide).copysign(moved)
}

fn pair(value: Option<&Value>) -> Option<(f32, f32)> {
    let array = value?.as_array()?;
    Some((
        array.first()?.as_f64()? as f32,
        array.get(1)?.as_f64()? as f32,
    ))
}

pub fn report_json(report: &ActionReport) -> Value {
    json!({
        "ok": report.ok,
        "code":report.code,
        "revision":report.revision,
        "detail": report.detail,
        "nav": report.nav,
        "animating": report.animating,
        "frame": report.frame,
        "claims": report.claims.iter().map(|claim| json!({"ok": claim.ok, "detail": claim.detail})).collect::<Vec<_>>(),
    })
}

fn validate_action(value: &Value) -> Result<(), &'static str> {
    let text = |key: &str| value[key].as_str().is_some_and(|s| !s.trim().is_empty());
    let number = |n: &Value| n.as_f64().is_some_and(|x| (x as f32).is_finite());
    let point = |key: &str| {
        value[key]
            .as_array()
            .is_some_and(|a| a.len() == 2 && a.iter().all(number))
    };
    let query = value.get("query").is_some();
    if query {
        let Some(map) = value["query"].as_object() else {
            return Err("query must be an object");
        };
        if map.is_empty()
            || map.contains_key("testID") && map.contains_key("test_id")
            || map.iter().any(|(key, v)| {
                !matches!(
                    key.as_str(),
                    "key" | "role" | "contains" | "label" | "testID" | "test_id"
                ) || !v.as_str().is_some_and(|s| !s.is_empty())
            })
        {
            return Err("expected nonempty query selectors");
        }
    }
    if value.get("settle").is_some_and(|v| !v.is_boolean())
        || value.get("revision").is_some_and(|v| !v.is_u64())
    {
        return Err("invalid settle or revision");
    }
    let kind = value["type"].as_str().ok_or("missing action type")?;
    let allowed: &[&str] = match kind {
        "tap" | "press" if query && value.get("x").is_none() && value.get("y").is_none() => {
            &["query"]
        }
        "tap" | "press" if !query && number(&value["x"]) && number(&value["y"]) => &["x", "y"],
        "type"
            if value["text"].is_string() && value.get("replace").is_none_or(Value::is_boolean) =>
        {
            &["query", "text", "replace"]
        }
        "swipe"
            if point("from")
                && point("to")
                && value.get("ms").is_none_or(|ms| {
                    ms.as_f64().is_some_and(|ms| (1.0..=10_000.0).contains(&ms))
                }) =>
        {
            &["from", "to", "ms"]
        }
        "scroll" if number(&value["dy"]) => &["dy", "query"],
        "back" | "return" => &[],
        "open" if text("url") => &["url"],
        "memory" if text("key") && value.get("value").is_some() => &["key", "value"],
        "assert"
            if (query || text("nav") || text("contains"))
                && ["nav", "contains"]
                    .into_iter()
                    .all(|k| value.get(k).is_none() || text(k)) =>
        {
            &["query", "nav", "contains"]
        }
        "wait" => {
            if ["frames", "max_frames"].iter().any(|k| {
                value
                    .get(*k)
                    .is_some_and(|n| !n.as_u64().is_some_and(|f| f <= 600))
            }) {
                return Err("frame limit must be 0 to 600");
            }
            match (value.get("until"), query) {
                (None, false) => &["frames"],
                (Some(s), false) if s == "idle" => &["until", "max_frames"],
                (Some(s), true) if s == "visible" => &["until", "max_frames", "query"],
                (None, true) => &["query", "max_frames"],
                _ => return Err("wait requires idle or visible with a query"),
            }
        }
        _ => return Err("unknown action or invalid arguments"),
    };
    if value.as_object().is_some_and(|m| {
        m.keys().any(|k| {
            !matches!(k.as_str(), "type" | "revision" | "settle") && !allowed.contains(&k.as_str())
        })
    }) {
        return Err("unexpected action argument");
    }
    Ok(())
}
