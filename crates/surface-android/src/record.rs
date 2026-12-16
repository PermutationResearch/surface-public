//! What agents and people did on a screen, and the notes they left for each
//! other. Real phones and simulated screens keep the same record.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{json, Value};

const LOG: usize = 200;

pub(crate) fn word<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or("")
}

pub(crate) fn clip(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}

#[derive(Clone, Debug)]
struct Entry {
    number: u64,
    by: String,
    doing: String,
    ok: bool,
    detail: String,
    at: Instant,
}

#[derive(Default)]
pub struct Activity {
    /// The agent the screen belongs to.
    pub agent: String,
    /// Who did the last thing, which may be a person.
    pub actor: String,
    pub doing: String,
    pub failed: bool,
    pub cursor: Option<(f32, f32)>,
    pub acted: Option<Instant>,
    pub count: u64,
    log: Vec<Entry>,
}

impl Activity {
    /// An action begins. `agent` takes the screen over, `by` only acts on it.
    pub fn begin(&mut self, value: &Value) {
        let agent = clip(word(value, "agent"), 60);
        if !agent.is_empty() {
            self.agent = agent.clone();
        }
        self.actor = [agent, clip(word(value, "by"), 60), self.agent.clone()]
            .into_iter()
            .find(|name| !name.is_empty())
            .unwrap_or_default();
    }

    pub fn end(&mut self, ok: bool, detail: &str) {
        self.failed = !ok;
        self.acted = Some(Instant::now());
        self.push(self.actor.clone(), self.doing.clone(), ok, detail.into());
    }

    pub fn push(&mut self, by: String, doing: String, ok: bool, detail: String) {
        self.count += 1;
        self.log.push(Entry {
            number: self.count,
            by,
            doing,
            ok,
            detail,
            at: Instant::now(),
        });
        if self.log.len() > LOG {
            self.log.remove(0);
        }
    }

    pub fn cursor_json(&self) -> Value {
        json!(self.cursor.map(|(x, y)| json!({"x": x, "y": y})))
    }

    /// The newest first.
    pub fn log_json(&self) -> Value {
        let entry = |entry: &Entry| json!({"n": entry.number, "by": entry.by, "doing": entry.doing, "ok": entry.ok, "detail": entry.detail, "ago_ms": entry.at.elapsed().as_millis() as u64});
        json!({"log": self.log.iter().rev().map(entry).collect::<Vec<_>>()})
    }
}

#[derive(Clone, Debug)]
struct Note {
    id: u64,
    by: String,
    text: String,
    app: String,
    target: Value,
    reply: String,
    done: bool,
}

impl Note {
    fn json(&self) -> Value {
        json!({"id": self.id, "by": self.by, "text": self.text, "app": self.app, "target": self.target, "reply": self.reply, "done": self.done})
    }
}

/// Notes are written to `file` before they count, so they outlive the screen and
/// Surface. Without a file they last as long as the screen.
#[derive(Default)]
pub struct Notes {
    file: Option<PathBuf>,
    list: Vec<Note>,
    next: u64,
}

impl Notes {
    pub fn open(file: Option<PathBuf>) -> Result<Self, String> {
        let list = file.as_deref().map(read).transpose()?.unwrap_or_default();
        let next = list.iter().map(|note| note.id + 1).max().unwrap_or(1);
        Ok(Self { file, list, next })
    }

    /// How many are not done.
    pub fn waiting(&self) -> usize {
        self.list.iter().filter(|note| !note.done).count()
    }

    pub fn json(&self) -> Value {
        json!({"notes": self.list.iter().map(Note::json).collect::<Vec<_>>()})
    }

    pub fn add(&mut self, value: &Value, app: &str) -> Result<Value, String> {
        let text = clip(word(value, "text"), 2000);
        if text.is_empty() {
            return Err("a note needs text".into());
        }
        let target = value
            .get("target")
            .filter(|target| target.is_object() && target.to_string().len() < 2000)
            .cloned()
            .unwrap_or(Value::Null);
        let note = Note {
            id: self.next.max(1),
            by: clip(word(value, "by"), 60),
            text,
            app: app.into(),
            target,
            reply: String::new(),
            done: false,
        };
        let out = note.json();
        self.list.push(note);
        if let Err(err) = self.save() {
            self.list.pop();
            return Err(err);
        }
        self.next = self.next.max(1) + 1;
        Ok(out)
    }

    /// Answer a note, or mark it as done.
    pub fn update(&mut self, id: u64, value: &Value) -> Result<Value, String> {
        let index = self
            .list
            .iter()
            .position(|note| note.id == id)
            .ok_or("no such note")?;
        let before = self.list[index].clone();
        let note = &mut self.list[index];
        if let Some(done) = value.get("done").and_then(Value::as_bool) {
            note.done = done;
        }
        if let Some(reply) = value.get("reply").and_then(Value::as_str) {
            note.reply = clip(reply, 2000);
        }
        let out = note.json();
        if let Err(err) = self.save() {
            self.list[index] = before;
            return Err(err);
        }
        Ok(out)
    }

    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let temp = file.with_extension("tmp");
        let write = || {
            fs::create_dir_all(file.parent().unwrap_or(file))?;
            fs::write(&temp, self.json().to_string())?;
            fs::rename(&temp, file)
        };
        write().map_err(|err: std::io::Error| format!("the note could not be saved: {err}"))
    }
}

fn read(file: &Path) -> Result<Vec<Note>, String> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("its saved notes could not be read: {err}")),
    };
    let saved: Value =
        serde_json::from_str(&text).map_err(|err| format!("its saved notes are damaged: {err}"))?;
    let note = |note: &Value| Note {
        id: note["id"].as_u64().unwrap_or(0),
        by: word(note, "by").into(),
        text: word(note, "text").into(),
        app: word(note, "app").into(),
        target: note["target"].clone(),
        reply: word(note, "reply").into(),
        done: note["done"].as_bool().unwrap_or(false),
    };
    Ok(saved["notes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(note)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_outlive_the_screen_and_surface() {
        let dir = std::env::temp_dir().join(format!("surface-notes-{}", std::process::id()));
        let file = dir.join("p.json");
        let mut notes = Notes::open(Some(file.clone())).unwrap();
        let first = json!({"text": "Make it taller", "by": "You", "target": {"name": "Send"}});
        assert_eq!(notes.add(&first, "org.chat").unwrap()["id"], 1);
        notes.update(1, &json!({"reply": "On it"})).unwrap();
        let mut again = Notes::open(Some(file.clone())).unwrap();
        assert_eq!(again.json(), notes.json());
        assert_eq!(
            again.add(&json!({"text": "And wider"}), "").unwrap()["id"],
            2
        );
        fs::write(&file, "{").unwrap();
        assert!(
            Notes::open(Some(file.clone())).is_err(),
            "damaged notes are reported, not replaced"
        );
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(Notes::open(Some(file)).unwrap().waiting(), 0);
    }

    #[test]
    fn the_log_keeps_the_last_steps() {
        let mut activity = Activity::default();
        for n in 0..LOG + 5 {
            activity.push("a".into(), n.to_string(), true, String::new());
        }
        let log = activity.log_json();
        assert_eq!(log["log"].as_array().unwrap().len(), LOG);
        assert_eq!(log["log"][0]["n"], LOG + 5);
    }
}
