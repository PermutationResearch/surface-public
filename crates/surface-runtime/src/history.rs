//! The screens a session has shown. Each is kept as what it was drawn from, which
//! takes a few hundred bytes, and drawn again when somebody asks for it.
use crate::session::{Route, Session};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{collections::BTreeMap, collections::VecDeque, sync::Arc};
use surface_core::{encode_png, paint, role_name, Surface};

const MAX_SCREENS: usize = 32;
const MAX_BYTES: usize = 1 << 20;

struct Shown {
    /// The session's revision when the screen appeared.
    revision: u64,
    /// What was done to get there.
    action: String,
    /// The app's data as JSON, shared with the screen before when it is the same.
    storage: Arc<str>,
    /// The rest, a `Drawn`, as JSON.
    drawn: Box<str>,
}

#[derive(Deserialize, Serialize)]
struct Drawn {
    route: Route,
    fields: BTreeMap<String, String>,
    focused: String,
    scrolls: BTreeMap<String, f32>,
}

#[derive(Default)]
pub(crate) struct History {
    /// The last one is showing.
    shown: VecDeque<Shown>,
    /// The screen from before the action that is running, once it is replaced.
    pub(crate) before: Option<Surface>,
}

impl Session {
    /// Start over from the screen that is showing.
    pub(crate) fn begin_history(&mut self) {
        self.history = History::default();
        self.keep_screen("start");
    }

    /// Keep the screen `action` led to, if it looks different from the one before.
    pub(crate) fn remember_screen(&mut self, action: &str) {
        let before = self.history.before.take();
        if before.is_some_and(|before| before.nodes != self.surface.nodes) {
            self.keep_screen(action);
        }
    }

    fn keep_screen(&mut self, action: &str) {
        let Some(route) = self.nav.last().cloned() else {
            return;
        };
        let drawn = json!({
            "route": route, "fields": self.fields,
            "focused": self.focused, "scrolls": self.scrolls,
        });
        let storage = json!(self.storage).to_string();
        let shown = &mut self.history.shown;
        let same = shown.back().filter(|last| *last.storage == *storage);
        shown.push_back(Shown {
            revision: self.revision,
            action: action.into(),
            storage: same.map_or_else(|| storage.into(), |last| Arc::clone(&last.storage)),
            drawn: drawn.to_string().into(),
        });
        let bytes = |shown: &VecDeque<Shown>| {
            let each = shown.iter().map(|s| s.storage.len() + s.drawn.len());
            each.sum::<usize>()
        };
        while shown.len() > MAX_SCREENS || shown.len() > 1 && bytes(shown) > MAX_BYTES {
            shown.pop_front();
        }
    }

    /// The revisions whose screens can still be seen. The last one is showing.
    pub fn frame_ids(&self) -> Vec<u64> {
        self.history.shown.iter().map(|s| s.revision).collect()
    }

    fn frame(&self, revision: u64) -> Option<(&Shown, String, Surface)> {
        let mut all = self.history.shown.iter();
        let shown = all.find(|s| s.revision == revision)?;
        let storage: Map<String, Value> = serde_json::from_str(&shown.storage).ok()?;
        let d: Drawn = serde_json::from_str(&shown.drawn).ok()?;
        let (built, _) = self
            .draw(&d.route, &storage, &d.fields, &d.focused, &d.scrolls)
            .ok()?;
        Some((shown, d.route.name, built.surface))
    }

    pub fn frame_json(&self, revision: u64) -> Option<Value> {
        let (shown, title, surface) = self.frame(revision)?;
        let nodes = surface.nodes.iter().map(|node| {
            let (frame, seen) = (node.frame, node.frame.intersect(node.clip));
            json!({
                "role": role_name(&node.widget), "label": node.a11y_label(), "testID": node.test_id,
                "frame": {"x": frame.x, "y": frame.y, "w": frame.w, "h": frame.h},
                "visible": seen.w > 0.5 && seen.h > 0.5,
            })
        });
        Some(json!({
            "revision": shown.revision, "title": title, "action": shown.action,
            "width": surface.width, "height": surface.height, "nodes": nodes.collect::<Vec<_>>(),
        }))
    }

    /// The screen as it looked once any fade was over.
    pub fn frame_png(&self, revision: u64) -> Option<Vec<u8>> {
        let (_, _, surface) = self.frame(revision)?;
        Some(encode_png(&paint(&surface, 1.0)))
    }
}
