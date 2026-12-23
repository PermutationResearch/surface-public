//! Accounts that another program warns about.
mod common;
#[path = "common/http.rs"]
mod http;

use common::{plan, temp_store, until, Phones, Scripted};
use http::{Client, Server};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};
use surface_agent::{monitor::Monitor, runner::Options, store};

/// A database as `rn-host/src/ban_signal_runner.py` makes it, as far as it is read.
fn database(path: &PathBuf) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch("CREATE TABLE accounts (account_id TEXT PRIMARY KEY, is_flagged INTEGER DEFAULT 0, signals TEXT)")
        .unwrap();
    db
}

fn say(db: &Connection, account: &str, flagged: bool, at: &[f64]) {
    let signals: Vec<Value> = at
        .iter()
        .map(|at| json!({"detected_at": at, "severity": "medium"}))
        .collect();
    let row = params![account, flagged, json!(signals).to_string()];
    db.execute("INSERT OR REPLACE INTO accounts VALUES (?, ?, ?)", row)
        .unwrap();
}

#[test]
fn only_a_flagged_account_has_a_warning_and_the_latest_one_counts() {
    let (_store, folder) = temp_store();
    let path = folder.0.join("monitor.db");
    let monitor = Monitor::new(&path);
    assert!(monitor.warning("qa-1").is_err(), "there is no database");
    assert!(!path.exists(), "and none is made");
    let db = database(&path);
    say(&db, "fine", false, &[5.0]);
    say(&db, "flagged", true, &[5.0, 9.5, 7.0]);
    let trifle = r#"[{"severity": "low", "detected_at": 99}]"#;
    db.execute("INSERT INTO accounts VALUES ('trifle', 1, ?)", [trifle])
        .unwrap();
    for (account, warning) in [
        ("unknown", None),
        ("fine", None),
        ("flagged", Some(9500)),
        ("trifle", None),
    ] {
        assert_eq!(monitor.warning(account), Ok(warning), "{account}");
    }
}

fn reach(tasks: &Client, task: &Value, status: &str) -> Value {
    let path = format!("/v1/tasks/{}", task["task"].as_str().unwrap());
    until(status, || {
        Some(tasks.get(&path).1).filter(|task| task["status"] == status)
    })
}

#[test]
fn a_warning_stops_a_task_until_a_person_resumes_it_and_a_newer_one_stops_it_again() {
    let (_store, folder) = temp_store();
    let path = folder.0.join("monitor.db");
    let db = database(&path);
    say(&db, "qa-1", true, &[1.0]);
    let model = Arc::new(Scripted::new([plan("wait", json!({}))]));
    let server = Server::new(Phones::new(&["P1"]), model.clone(), None, |options| {
        Options {
            monitor: Some(Monitor::new(&path)),
            ..options
        }
    });
    let ana = server.join("ana", &["P1"]);
    server
        .store
        .bind_account(&ana.customer, "qa-1", "P1")
        .unwrap();
    let body = json!({"goal": "check", "account": "qa-1"});
    let task = ana.tasks.post("/v1/tasks", body).1;
    let stopped = reach(&ana.tasks, &task, "needs_person");
    let reason = stopped["reason"].as_str().unwrap();
    assert!(reason.contains("account monitor warns"), "{reason}");
    assert_eq!(model.asked().len(), 0, "before the model is asked");
    assert_eq!(server.phones.acts("P1").len(), 0);

    let resume = format!("/v1/tasks/{}/resume", task["task"].as_str().unwrap());
    ana.tasks.post(&resume, json!({}));
    until("work after the person agreed", || {
        (!model.asked().is_empty()).then_some(())
    });
    let later = store::now() as f64 / 1000.0 + 1.0;
    say(&db, "qa-1", true, &[1.0, later]);
    let stopped = reach(&ana.tasks, &task, "needs_person");
    assert_eq!(stopped["reason"], reason, "and not for another reason");
}

#[test]
fn a_monitor_that_cannot_be_read_is_not_taken_for_a_healthy_account() {
    let (_store, folder) = temp_store();
    let model = Arc::new(Scripted::new([plan("wait", json!({}))]));
    let server = Server::new(Phones::new(&["P1", "P2"]), model, None, |options| Options {
        monitor: Some(Monitor::new(folder.0.join("gone.db"))),
        ..options
    });
    let ana = server.join("ana", &["P1", "P2"]);
    server
        .store
        .bind_account(&ana.customer, "qa-1", "P1")
        .unwrap();
    let post = |body: Value| ana.tasks.post("/v1/tasks", body).1;
    let task = post(json!({"goal": "check", "account": "qa-1"}));
    let stopped = reach(&ana.tasks, &task, "needs_person");
    let reason = stopped["reason"].as_str().unwrap();
    assert!(reason.contains("cannot be read"), "{reason}");
    // A phone without an account has nothing to do with it.
    reach(&ana.tasks, &post(json!({"goal": "check"})), "running");
}
