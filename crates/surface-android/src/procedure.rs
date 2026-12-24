//! Steps kept under a name, to do on many phones, now or later. How far each
//! phone came is written down, so one that stopped goes on from there, also
//! after Surface or the computer was off.
//!
//! A step is marked before it is done. If Surface ends in the middle of it,
//! nobody knows whether it happened, and it is not done a second time by itself.

use std::fs;
use std::path::PathBuf;

use serde_json::{json, Map, Value};

use crate::record::word;
use crate::sdk::is_name;
use crate::together::{check, each, signed, MOST};
use crate::{lock, pair, Phones};

const MOST_STEPS: usize = 200;

impl Phones {
    fn procedure_file(&self, name: &str) -> Result<PathBuf, String> {
        if !is_name(name) || name.len() > 60 {
            return Err(
                "a procedure's name may hold letters, digits, dots, dashes and underscores".into(),
            );
        }
        let store = self.store.as_ref().ok_or("nothing is kept here")?;
        Ok(store.join("procedures").join(format!("{name}.json")))
    }

    /// The names of the procedures that are kept.
    pub fn procedures(&self) -> Value {
        let folder = self.store.as_ref().map(|store| store.join("procedures"));
        let files = folder.and_then(|folder| fs::read_dir(folder).ok());
        let mut names: Vec<String> = files
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|file| Some(file.file_name().to_str()?.strip_suffix(".json")?.into()))
            .collect();
        names.sort();
        json!({ "procedures": names })
    }

    /// Its steps, and how far each phone came.
    pub fn procedure(&self, name: &str) -> Result<Value, String> {
        let text = fs::read_to_string(self.procedure_file(name)?)
            .map_err(|_| format!("there is no procedure {name}"))?;
        serde_json::from_str(&text).map_err(|err| format!("{name} is damaged: {err}"))
    }

    fn keep(&self, name: &str, what: &Value) -> Result<(), String> {
        let file = self.procedure_file(name)?;
        let temp = file.with_extension("tmp");
        let write = || {
            fs::create_dir_all(file.parent().unwrap_or(&file))?;
            fs::write(&temp, what.to_string())?;
            fs::rename(&temp, &file)
        };
        write().map_err(|err: std::io::Error| format!("{name} could not be kept: {err}"))
    }

    /// Keep these `actions` under a name. Other steps under a name that is taken
    /// replace the old ones, and every phone then begins anew.
    pub fn keep_procedure(&self, value: &Value) -> Result<Value, String> {
        let _turn = lock(&self.procedures);
        let name = word(value, "name");
        let actions = value.get("actions").and_then(Value::as_array);
        let actions = actions
            .filter(|list| (1..=MOST_STEPS).contains(&list.len()))
            .ok_or_else(|| format!("actions needs 1 to {MOST_STEPS} of them"))?;
        let screen = pair(value.get("screen"));
        for action in actions {
            check(action, screen)?;
        }
        let new =
            json!({"name": name, "actions": actions, "screen": value["screen"], "phones": {}});
        if let Ok(old) = self.procedure(name) {
            if old["actions"] == new["actions"] && old["screen"] == new["screen"] {
                return Ok(old);
            }
        }
        self.keep(name, &new)?;
        Ok(new)
    }

    pub fn forget_procedure(&self, name: &str) -> Result<(), String> {
        let _turn = lock(&self.procedures);
        fs::remove_file(self.procedure_file(name)?)
            .map_err(|_| format!("there is no procedure {name}"))
    }

    /// Do a procedure on `phones`. Each goes on where it stopped; one that is
    /// through does nothing. `from` sets the step to begin at, 1 for the first.
    pub fn run_procedure(&self, name: &str, value: &Value) -> Result<Value, String> {
        let procedure = self.procedure(name)?;
        let ids = self.chosen(value)?;
        let actions = procedure["actions"].as_array().ok_or("it has no steps")?;
        let actions: Vec<Value> = actions.iter().map(|action| signed(action, value)).collect();
        let screen = pair(procedure.get("screen"));
        let from = match value.get("from") {
            None | Some(Value::Null) => None,
            Some(from) => Some(
                from.as_u64()
                    .and_then(|from| usize::try_from(from).ok())
                    .filter(|from| (1..=actions.len()).contains(from))
                    .ok_or_else(|| format!("from is a step, 1 to {}", actions.len()))?,
            ),
        };
        let phones = each(&ids, MOST, |id| {
            let Some(phone) = self.get(id) else {
                return json!({"ok": false, "detail": "this phone is not connected"});
            };
            let who = phone.identity();
            // Two runs at once must not both do a step on one phone.
            if !lock(&self.at_work).insert(who.clone()) {
                return json!({"ok": false, "detail": "a procedure is already running on this phone"});
            }
            let out = (|| {
                let (mut done, unsure) = progress(&self.procedure(name)?, &who);
                match from {
                    Some(from) => done = from - 1,
                    None if unsure => {
                        return Err(format!(
                            "Surface stopped during step {0}, which may or may not have happened. Look at the phone, then run it with from: {0} to do it, or {1} to skip it",
                            done + 1,
                            done + 2
                        ))
                    }
                    None => {}
                }
                while let Some(action) = actions.get(done) {
                    self.mark(name, &procedure, &who, done, true)?;
                    let out = phone.act_alike(std::slice::from_ref(action), screen);
                    let ok = out["ok"] == true;
                    done += usize::from(ok);
                    self.mark(name, &procedure, &who, done, false)?;
                    if !ok {
                        let why = word(&out, "detail");
                        return Err(format!("step {}: {why}", done + 1));
                    }
                }
                Ok(())
            })();
            lock(&self.at_work).remove(&who);
            let done = self.procedure(name).map_or(0, |now| progress(&now, &who).0);
            match out {
                Ok(()) => json!({"ok": true, "detail": "through", "done": done}),
                Err(why) => json!({"ok": false, "detail": why, "done": done}),
            }
        });
        let through = phones.iter().filter(|out| out["ok"] == true).count();
        Ok(
            json!({"ok": through == ids.len(), "through": through, "steps": actions.len(), "phones": phones}),
        )
    }

    fn mark(
        &self,
        name: &str,
        begun: &Value,
        who: &str,
        done: usize,
        doing: bool,
    ) -> Result<(), String> {
        let _turn = lock(&self.procedures);
        let mut now = self.procedure(name)?;
        if now["actions"] != begun["actions"] || now["screen"] != begun["screen"] {
            return Err("its steps were changed while it ran".into());
        }
        if !now["phones"].is_object() {
            now["phones"] = Value::Object(Map::new());
        }
        now["phones"][who] = json!({"done": done, "doing": doing});
        self.keep(name, &now)
    }
}

fn progress(procedure: &Value, who: &str) -> (usize, bool) {
    let phone = &procedure["phones"][who];
    let done = phone["done"].as_u64().unwrap_or(0);
    (usize::try_from(done).unwrap_or(0), phone["doing"] == true)
}
