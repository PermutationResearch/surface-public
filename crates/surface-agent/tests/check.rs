mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{made, plan, until, Scripted};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use steps::{ended, taken, Steps};
use surface_agent::{model::Question, step::Status};

fn set_up() -> Steps {
    Steps::new("Find it")
}

fn done() -> Value {
    plan("done", json!({"text": "Found"}))
}

fn first() -> Value {
    json!({"action": "done", "line": 0, "x": 0, "y": 0, "text": "Found", "weighty": false})
}

fn early(question: &mut Question, part: Value) {
    if let Some((_, early)) = &mut question.early {
        early(&part);
    }
}

fn shows() -> Value {
    json!({"achieved": true, "evidence": "it shows"})
}

#[test]
fn the_check_starts_as_soon_as_the_report_is_written_before_the_rest_of_the_answer() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let (decides, checks) = (Arc::clone(&log), Arc::clone(&log));
    let model = Scripted::blind([made(move |question| {
        decides.lock().unwrap().push("decide asked");
        early(question, first());
        thread::sleep(Duration::from_millis(50));
        decides.lock().unwrap().push("rest of the answer written");
        decides.lock().unwrap().push("decide answered");
        Ok(done())
    })])
    .with_verdict(move |_| {
        checks.lock().unwrap().push("check asked");
        checks.lock().unwrap().push("check answered");
        Ok(shows())
    });
    ended(&set_up().go(&model), Status::Done);
    let log = log.lock().unwrap();
    let at = |what| log.iter().position(|line| *line == what);
    let (asked, written) = (at("check asked"), at("rest of the answer written"));
    assert!(asked.is_some() && asked < written, "{}", log.join(", "));
}

#[test]
fn the_check_ends_at_its_first_yes_and_its_call_is_stopped() {
    let stopped = Arc::new(AtomicBool::new(false));
    let mine = Arc::clone(&stopped);
    let model = Scripted::blind([done()]).with_verdict(move |question| {
        early(question, json!({"achieved": true}));
        let waited = question.stop.sleep(Duration::from_secs(60));
        mine.store(waited.is_err(), Ordering::SeqCst);
        waited?;
        Ok(Value::Null)
    });
    let out = set_up().go(&model);
    assert_eq!(ended(&out, Status::Done), "Found");
    assert!(stopped.load(Ordering::SeqCst));
}

#[test]
fn a_no_waits_for_the_reason() {
    let model = Scripted::blind([done()]).with_verdict(|question| {
        early(question, json!({"achieved": false}));
        Ok(json!({"achieved": false, "evidence": "the list is still loading"}))
    });
    let out = set_up().go(&model);
    assert_eq!(
        taken(&out).1,
        "refused, the check said: the list is still loading"
    );
}

#[test]
fn a_report_that_changed_before_the_answer_was_finished_is_checked_again() {
    let claims = Arc::new(Mutex::new(Vec::new()));
    let (seen, mine) = (Arc::clone(&claims), Arc::clone(&claims));
    let model = Scripted::blind([made(move |question| {
        let mut part = first();
        part["text"] = "Fou".into();
        early(question, part);
        // The first check runs beside this answer: it is let ask before the second.
        until("the first check", || {
            (!seen.lock().unwrap().is_empty()).then_some(())
        });
        Ok(done())
    })])
    .with_verdict(move |question| {
        let after = question.prompt.split(r#"with the result ""#).nth(1);
        let claim = after.and_then(|rest| rest.split('"').next());
        mine.lock()
            .unwrap()
            .push(claim.expect("a claim").to_owned());
        Ok(shows())
    });
    let out = set_up().go(&model);
    assert_eq!(ended(&out, Status::Done), "Found");
    assert_eq!(*claims.lock().unwrap(), ["Fou", "Found"]);
}
