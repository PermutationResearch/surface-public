//! One thing done on several phones at once, as a person or an agent did it on
//! the first of them.
//!
//! Phones differ in size and in what they show at the moment, so a tap on
//! something with a name is made on what has that name on each phone, wherever
//! it is there. A phone that does not show it is left alone and says so.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;

use serde_json::{json, Value};

use crate::record::word;
use crate::{lock, pair, Phone, Phones};

/// Phones that act at the same moment. Each keeps one thread waiting.
pub(crate) const MOST: usize = 32;

impl Phones {
    /// Do `value`, one action or a list in `actions`, on every phone in `phones`,
    /// or on all that are on. Places are given as on a `screen` of this width and
    /// height. Each phone answers for itself.
    pub fn act_together(&self, value: &Value) -> Result<Value, String> {
        let ids = self.chosen(value)?;
        let actions = match value.get("actions") {
            None => vec![value.clone()],
            Some(list) => list.as_array().cloned().unwrap_or_default(),
        };
        if actions.is_empty() || actions.len() > 50 {
            return Err("actions needs 1 to 50 of them".into());
        }
        let screen = value.get("screen").and_then(|screen| pair(Some(screen)));
        for action in &actions {
            check(action, screen)?;
        }
        let actions: Vec<Value> = actions.iter().map(|action| signed(action, value)).collect();
        let phones = each(&ids, MOST, |id| match self.get(id) {
            Some(phone) => phone.act_alike(&actions, screen),
            None => json!({"ok": false, "detail": "this phone is not connected", "done": 0}),
        });
        let worked = phones.iter().filter(|out| out["ok"] == true).count();
        Ok(json!({"ok": worked == ids.len(), "worked": worked, "phones": phones}))
    }

    /// The phones that a request names, each once.
    pub(crate) fn chosen(&self, value: &Value) -> Result<Vec<String>, String> {
        let ids = match value.get("phones") {
            Some(Value::String(all)) if all == "all" => self.on(),
            Some(Value::Array(ids)) => {
                let mut ids: Vec<String> = ids
                    .iter()
                    .map(|id| id.as_str().map(String::from))
                    .collect::<Option<_>>()
                    .ok_or("phones holds the ids of phones")?;
                let mut seen = std::collections::HashSet::new();
                ids.retain(|id| seen.insert(id.clone()));
                ids
            }
            _ => return Err("phones is \"all\" or a list of ids".into()),
        };
        if ids.is_empty() {
            return Err("no phone to act on".into());
        }
        Ok(ids)
    }

    fn on(&self) -> Vec<String> {
        let list = lock(&self.list);
        let on = list.values().filter(|phone| phone.check_on().is_ok());
        on.map(|phone| phone.serial.clone()).collect()
    }
}

/// The answers of these phones, in their order, `most` of them at a time.
pub(crate) fn each(
    ids: &[impl AsRef<str> + Sync],
    most: usize,
    what: impl Fn(&str) -> Value + Sync,
) -> Vec<Value> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![Value::Null; ids.len()]);
    thread::scope(|scope| {
        for _ in 0..most.min(ids.len()) {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(id) = ids.get(at).map(AsRef::as_ref) else {
                    break;
                };
                let mut done = what(id);
                done["id"] = json!(id);
                lock(&out)[at] = done;
            });
        }
    });
    out.into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What makes no sense on more than one phone is refused before any is touched.
pub(crate) fn check(action: &Value, screen: Option<(f32, f32)>) -> Result<(), String> {
    if action.get("n").is_some() {
        return Err("a line number belongs to one phone's look, use a query".into());
    }
    let placed = ["x", "from", "dy"]
        .iter()
        .any(|name| action.get(name).is_some());
    let sized = screen.is_some_and(|(width, height)| width > 0.0 && height > 0.0);
    if placed && !sized {
        return Err("places need the `screen`, [width, height], that they were measured on".into());
    }
    Ok(())
}

/// Who does it, on each action.
pub(crate) fn signed(action: &Value, value: &Value) -> Value {
    let mut action = action.clone();
    for name in ["agent", "by"] {
        if let (Some(who), Some(fields)) = (value.get(name), action.as_object_mut()) {
            fields.insert(name.into(), who.clone());
        }
    }
    action
}

/// The action with its places moved from one size of screen to another.
fn scaled(action: &Value, from: (f32, f32), to: (f32, f32)) -> Value {
    let mut out = action.clone();
    let (wide, high) = (to.0 / from.0, to.1 / from.1);
    let by =
        |value: &Value, part: f32| value.as_f64().map(|n| json!((n * f64::from(part)).round()));
    for (name, part) in [("x", wide), ("y", high), ("dy", high)] {
        if let Some(moved) = action.get(name).and_then(|value| by(value, part)) {
            out[name] = moved;
        }
    }
    for name in ["from", "to"] {
        if let Some((x, y)) = pair(action.get(name)) {
            out[name] = json!([(x * wide).round(), (y * high).round()]);
        }
    }
    out
}

impl Phone {
    /// Do the same as on another phone. It stops at the first that fails.
    pub(crate) fn act_alike(&self, actions: &[Value], screen: Option<(f32, f32)>) -> Value {
        let mut out = Value::Null;
        for (done, action) in actions.iter().enumerate() {
            out = match self.suited(action, screen) {
                Ok(action) => self.act(&action),
                Err(why) => json!({"ok": false, "detail": why}),
            };
            let ok = out["ok"] == true;
            out["done"] = json!(done + usize::from(ok));
            if !ok {
                break;
            }
        }
        out["name"] = json!(self.info.name);
        out
    }

    fn suited(&self, action: &Value, screen: Option<(f32, f32)>) -> Result<Value, String> {
        let Some(screen) = screen else {
            return Ok(action.clone());
        };
        let size = self.size();
        if (screen.0 > screen.1) != (size.0 > size.1) {
            return Err("this phone is held the other way".into());
        }
        let mut action = scaled(action, screen, size);
        let name = word(&action, "name").to_owned();
        let taps = matches!(word(&action, "type"), "tap" | "long_press");
        if taps && !name.is_empty() && action.get("query").is_none() {
            let layers = self.layers()?;
            let near = pair(Some(&json!([action["x"], action["y"]]))).unwrap_or_default();
            let layer = layers
                .named(&name, near)
                .ok_or_else(|| format!("there is no \"{name}\" on this screen"))?;
            let (x, y) = layers.spot(layer);
            (action["x"], action["y"]) = (json!(x), json!(y));
        }
        Ok(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_fit_the_other_screen() {
        let swipe = json!({"type": "swipe", "from": [100, 200], "to": [100, 1000], "ms": 300});
        let out = scaled(&swipe, (1080.0, 2400.0), (540.0, 1200.0));
        assert_eq!(
            out,
            json!({"type": "swipe", "from": [50.0, 100.0], "to": [50.0, 500.0], "ms": 300})
        );
        let out = scaled(
            &json!({"x": 100, "y": 200, "dy": -240}),
            (1000.0, 2000.0),
            (2000.0, 1000.0),
        );
        assert_eq!(out, json!({"x": 200.0, "y": 100.0, "dy": -120.0}));
    }

    #[test]
    fn what_fits_one_phone_only_is_refused_before_any_is_touched() {
        let on = Some((1080.0, 2400.0));
        assert!(check(&json!({"type": "tap", "n": 3}), on)
            .unwrap_err()
            .contains("query"));
        assert!(check(&json!({"type": "tap", "x": 3, "y": 4}), None).is_err());
        assert!(check(&json!({"type": "scroll", "dy": 4}), Some((0.0, 0.0))).is_err());
        assert!(check(&json!({"type": "tap", "x": 3, "y": 4}), on).is_ok());
        assert!(check(&json!({"type": "open", "app": "org.chat"}), None).is_ok());
    }

    #[test]
    fn every_phone_answers_in_its_place() {
        let ids: Vec<String> = (0..100).map(|n| n.to_string()).collect();
        let out = each(&ids, 7, |id| json!({"said": id}));
        assert!(out
            .iter()
            .zip(&ids)
            .all(|(out, id)| out["said"] == **id && out["id"] == **id));
        assert_eq!(out.len(), 100);
    }
}
