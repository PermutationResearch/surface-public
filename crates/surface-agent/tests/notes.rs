//! What a model is told about an app: what worked before, and the owner's notes.
mod common;
#[path = "common/http.rs"]
mod http;

use common::{made, plan, until, Phones, Scripted};
use http::{each, Client, Server};
use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use surface_agent::{
    runner::Options,
    store::{Customer, Work},
};

/// Answers that take the place of the usual ones. The last one repeats.
type Instead = Arc<Mutex<VecDeque<Value>>>;

/// Opens the chat, writes something private, and reports.
fn writes(instead: Instead) -> Scripted {
    Scripted::new([made(move |question| {
        let mut instead = instead.lock().expect("the answers");
        let next = match instead.len() {
            0 | 1 => instead.front().cloned(),
            _ => instead.pop_front(),
        };
        Ok(next.unwrap_or_else(|| {
            if question.prompt.contains("- type ") {
                plan("done", json!({"text": "Written"}))
            } else if question.prompt.contains("\"Message\"") {
                plan("type", json!({"line": 3, "text": "my code is 4821"}))
            } else {
                plan("tap", json!({"line": 1}))
            }
        }))
    })])
}

struct Setup {
    server: Server,
    model: Arc<Scripted>,
    instead: Instead,
    ana: Customer,
    ben: Customer,
    as_ana: Client,
    as_ben: Client,
}

fn set_up() -> Setup {
    let instead = Instead::default();
    let model = Arc::new(writes(Arc::clone(&instead)));
    let phones = Phones::new(&["P1", "P2", "P3", "OTHER"]);
    phones.world().phones.get_mut("P2").expect("a phone").model = "Galaxy".into();
    let server = Server::new(phones, model.clone(), None, |options| Options {
        parallel: 1,
        tick: Duration::from_millis(5),
        retry: Duration::from_millis(1),
        ..options
    });
    let ana = server.join("ana", &["P1", "P2", "P3"]);
    let ben = server.join("ben", &["OTHER"]);
    Setup {
        server,
        model,
        instead,
        ana: ana.customer,
        ben: ben.customer,
        as_ana: ana.tasks,
        as_ben: ben.tasks,
    }
}

impl Setup {
    /// Every prompt but the check of the result, for one task from its start.
    fn go(&self, customer: &Customer, phone: &str, goal: &str, status: &str) -> Vec<String> {
        self.server.phones.show(phone, "home");
        let before = self.model.asked().len();
        let work = Work {
            goal: goal.into(),
            reference: None,
            max_steps: 5,
            max_ms: 60_000,
        };
        let store = &self.server.store;
        let task = store.add_task(customer.id, &work, Some(phone), None);
        let id = task.expect("a task").id;
        // The runner looks for work by itself at each tick.
        until(&format!("{goal}: {status}"), || {
            (store.get(&id).expect("the task").status == status).then_some(())
        });
        let asked = self.model.asked().split_off(before);
        let steps = asked.into_iter().filter(|asked| !asked.check);
        steps.map(|asked| asked.prompt).collect()
    }
}

#[test]
fn what_worked_in_an_app_is_told_the_next_time_there_and_on_such_a_phone_only() {
    let set = set_up();
    let (ana, ben) = (&set.ana, &set.ben);
    let first = set.go(ana, "P1", "Write my code", "done");
    assert!(first.iter().all(|prompt| !prompt.contains("What worked")));
    let notes = set.server.store.notes(ana.id).expect("notes");
    let notes: Vec<_> = notes
        .into_iter()
        .map(|note| (note.app, note.device, note.goal, note.text))
        .collect();
    let way = |app: &str, text: &str| {
        let (device, goal) = ("Pixel 14".to_owned(), "Write my code".to_owned());
        (app.to_owned(), Some(device), Some(goal), text.to_owned())
    };
    let ways = [
        way("org.chat", "type the text"),
        way("org.home", "tap \"Chat\""),
    ];
    assert_eq!(notes, ways);

    let prompts = set.go(ana, "P3", "Write it again", "done");
    let (home, chat) = (&prompts[0], &prompts[1]);
    let matches = |pattern: &str, text: &str| {
        let pattern = Regex::new(pattern).expect("a pattern");
        assert!(pattern.is_match(text), "{pattern} does not match {text}");
    };
    let told = "What worked in this app before.*\n- for \"Write my code\": tap \"Chat\"\n";
    matches(told, home);
    matches("- for \"Write my code\": type the text\n", chat);
    assert!(!home.contains("type the text"), "only of the app in front");
    assert!(!home.contains("4821"), "what was typed is not kept");

    let other = set.go(ana, "P2", "Write there", "done").join(",");
    assert!(
        !other.contains("What worked"),
        "another kind of phone has other menus"
    );
    let theirs = set.go(ben, "OTHER", "Write too", "done").join(",");
    assert!(
        !theirs.contains("What worked"),
        "nobody sees another customer's"
    );
}

#[test]
fn only_the_latest_ways_are_kept_and_only_of_tasks_that_ended_well_with_a_model() {
    let set = set_up();
    let ana = &set.ana;
    let notes = || set.server.store.notes(ana.id).expect("notes");
    let goals = || -> Vec<String> {
        let chat = notes().into_iter().filter(|note| note.app == "org.chat");
        chat.filter_map(|note| note.goal).collect()
    };
    set.go(ana, "P1", "Scroll down", "done");
    assert_eq!(notes(), [], "a plain command teaches nothing");
    for goal in ["a", "b", "c", "d", "e", "f", "c"] {
        set.go(ana, "P1", goal, "done");
    }
    assert_eq!(
        goals(),
        ["b", "d", "e", "f", "c"],
        "one for each goal, the oldest goes first"
    );
    set.instead.lock().expect("the answers").extend([
        plan("scroll", json!({"text": "down"})),
        plan("ask_person", json!({"text": "stuck"})),
    ]);
    set.go(ana, "P1", "stuck", "needs_person");
    let stuck = |note: &surface_agent::store::Note| note.goal.as_deref() == Some("stuck");
    assert!(!notes().iter().any(stuck), "it did not end well");
}

#[test]
fn the_owner_writes_reads_and_deletes_notes_about_an_app() {
    let set = set_up();
    let (as_ana, as_ben) = (&set.as_ana, &set.as_ben);
    let note = json!({"app": "org.chat", "text": " Priya is the one with the cat. "});
    let (status, body) = as_ana.post("/v1/notes", note);
    assert_eq!(status, 200);
    assert_eq!(
        [&body["app"], &body["text"]],
        ["org.chat", "Priya is the one with the cat."]
    );
    for bad in [
        json!({"app": "chat", "text": "x"}),
        json!({"app": "org.chat", "text": " "}),
        json!({"app": "org.chat", "text": "x".repeat(501)}),
        json!({"app": "org.chat", "text": "x", "more": 1}),
    ] {
        let start: String = bad.to_string().chars().take(60).collect();
        assert_eq!(as_ana.post("/v1/notes", bad).0, 400, "{start}");
    }

    let prompts = set.go(&set.ana, "P2", "Write", "done");
    let (home, chat) = (&prompts[0], &prompts[1]);
    assert!(!home.contains("the cat"));
    let told = "The owner's notes about this app:\n- Priya is the one with the cat\\.\n";
    let told = Regex::new(told).expect("a pattern");
    assert!(told.is_match(chat), "{chat}");

    assert_eq!(as_ben.get("/v1/notes").1, json!({"notes": []}));
    let path = |note: &Value| format!("/v1/notes/{note}");
    assert_eq!(as_ben.ask("DELETE", &path(&body["note"]), None).0, 404);
    let all = as_ana.get("/v1/notes").1["notes"].take();
    let pairs: Vec<[Value; 2]> = all
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| [note["app"].clone(), note["goal"].clone()])
        .collect();
    let wanted = [
        [json!("org.chat"), Value::Null],
        [json!("org.chat"), json!("Write")],
        [json!("org.home"), json!("Write")],
    ];
    assert_eq!(pairs, wanted);
    for note in each(&all, "note") {
        assert_eq!(as_ana.ask("DELETE", &path(&note), None).0, 200);
    }
    assert_eq!(as_ana.get("/v1/notes").1, json!({"notes": []}));

    for n in 0..20 {
        let text = format!("note {n}");
        as_ana.post("/v1/notes", json!({"app": "org.chat", "text": text}));
    }
    let more = json!({"app": "org.chat", "text": "one more"});
    assert_eq!(as_ana.post("/v1/notes", more).0, 409);
}
