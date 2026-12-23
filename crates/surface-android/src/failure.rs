//! What a phone showed when something went wrong on it. With many phones nobody
//! sees it happen, and the next task changes the screen. The pictures stay in
//! memory only, as they can show anything.
use crate::{lock, record::clip, word, Phone, Stage};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    thread::{self, sleep},
    time::Duration,
};
use surface_core::{encode_png, shrink_png};

/// At about 200 KB each this is under 100 MB for 100 phones.
const KEPT: usize = 4;
const MAX_BYTES: usize = 1 << 20;
const SIDE: u32 = 400;
/// Whoever tries again within this has not been stopped by the failure, and a
/// picture would only slow the phone down.
const QUIET: Duration = Duration::from_millis(400);

/// Pictures by the number of the log entry that each belongs to.
pub(crate) type Failures = Mutex<VecDeque<(u64, Vec<u8>)>>;

impl Phone {
    /// Keep a picture for an action that failed, unless something else is done first.
    /// The answer to whoever asked does not wait for it.
    pub fn picture_failure(self: &Arc<Self>, out: &Value) {
        let Some(step) = out["step"].as_u64().filter(|_| out["ok"] == false) else {
            return;
        };
        let phone = Arc::clone(self);
        thread::spawn(move || {
            sleep(QUIET);
            phone.keep_picture(step);
        });
    }

    /// An agent could not do what it was asked to. Returns once the screen is
    /// kept, so that the phone can be given to the next task.
    pub fn gave_up(&self, value: &Value) -> Result<Value, String> {
        let _turn = lock(&self.turn);
        lock(&self.state).check_claim(value)?;
        let step = {
            let mut state = lock(&self.state);
            state.activity.begin(value);
            state.activity.doing = "Giving up on the task".into();
            state.activity.end(false, &clip(word(value, "detail"), 400));
            state.activity.count
        };
        let picture = self.keep_picture(step);
        if let Some(claim) = &mut lock(&self.state).claim {
            claim.rest();
        }
        Ok(json!({"step": step, "picture": picture}))
    }

    fn keep_picture(&self, step: u64) -> bool {
        let unchanged = || {
            let state = lock(&self.state);
            state.activity.count == step && !state.busy
        };
        if !matches!(lock(&self.power).stage, Stage::On) || !unchanged() {
            return false;
        }
        let Some(small) = self.screenshot().ok().and_then(small) else {
            return false;
        };
        let mut kept = lock(&self.failures);
        if !unchanged() {
            return false;
        }
        kept.push_back((step, small));
        while kept.len() > KEPT {
            kept.pop_front();
        }
        true
    }

    pub fn failure(&self, step: u64) -> Option<Vec<u8>> {
        let kept = lock(&self.failures);
        let found = kept.iter().find(|(number, _)| *number == step);
        found.map(|(_, png)| png.clone())
    }

    /// What was done on the phone, newest first. `picture` marks what has one.
    pub fn log(&self) -> Value {
        let mut log = lock(&self.state).activity.log_json();
        for (step, _) in lock(&self.failures).iter() {
            let all = log["log"].as_array_mut().into_iter().flatten();
            for entry in all.filter(|entry| entry["n"] == *step) {
                entry["picture"] = json!(true);
            }
        }
        log
    }
}

/// A picture that is small enough to keep.
fn small(png: Vec<u8>) -> Option<Vec<u8>> {
    let small = shrink_png(&png, SIDE).map(|frame| encode_png(&frame));
    Some(small.unwrap_or(png)).filter(|png| png.len() <= MAX_BYTES)
}
