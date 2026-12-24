//! One order for many phones.
mod common;
#[path = "common/http.rs"]
mod http;

use common::{plan, until, work, Phones, Scripted};
use http::{each, Client, Server};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use surface_agent::{
    model::{Model, Question},
    runner::Options,
    step::Usage,
    stop::Stop,
    store::{Ask, Customer},
    surface::Turns,
    voice::Voice,
    Fail,
};

fn tap(line: i64) -> Value {
    plan("tap", json!({ "line": line }))
}

fn wait() -> Scripted {
    Scripted::new([plan("wait", json!({}))])
}

/// Each phone's own next move, from what its own screen shows. `Scripted` cannot
/// work out two answers at once.
struct PerPhone<F>(F);

impl<F: Fn(&mut Question) -> Result<Value, Fail> + Send + Sync> Model for PerPhone<F> {
    fn vision(&self) -> bool {
        true
    }

    fn ask(&self, mut question: Question) -> Result<(Value, Usage), Fail> {
        let usage = |input, output| Usage { input, output };
        if question.schema.contains("achieved") {
            let value = json!({"achieved": true, "evidence": "it shows"});
            return Ok((value, usage(1, 1)));
        }
        let value = (self.0)(&mut question)?;
        question.stop.check()?;
        Ok((value, usage(10, 2)))
    }
}

struct Setup {
    server: Server,
    serials: Vec<String>,
    tasks: Client,
    approve: Client,
    ben: Client,
    ana: Customer,
}

fn set_up(
    count: usize,
    model: impl Model + 'static,
    voice: Option<Voice>,
    change: impl FnOnce(Options) -> Options,
) -> Setup {
    let serials: Vec<String> = (1..=count).map(|n| format!("P{n:03}")).collect();
    let mut all: Vec<&str> = serials.iter().map(String::as_str).collect();
    all.push("OTHER");
    let server = Server::new(Phones::new(&all), Arc::new(model), voice, |options| {
        change(Options {
            parallel: 100,
            ..options
        })
    });
    let ana = server.join("ana", &serials);
    let ben = server.join("ben", &["OTHER"]);
    Setup {
        server,
        serials,
        tasks: ana.tasks,
        approve: ana.approve,
        ben: ben.tasks,
        ana: ana.customer,
    }
}

impl Setup {
    fn settled(&self, order: &Value, is: impl Fn(&Value) -> bool) -> Value {
        let path = format!("/v1/orders/{}", order.as_str().expect("an order"));
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            let (_, body) = self.tasks.get(&path);
            if is(&body["counts"]) {
                return body;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("the order did not get there in time");
    }

    fn all_given_back(&self) {
        until("giving every phone back", || {
            let mut claims = self
                .serials
                .iter()
                .map(|id| self.server.phones.claim_of(id));
            claims.all(|claim| claim.is_none()).then_some(())
        });
    }
}

#[test]
fn one_order_is_carried_out_by_a_hundred_phones_at_once_each_deciding_for_itself() {
    let now = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let (mine, top) = (Arc::clone(&now), Arc::clone(&most));
    // Each waits for enough others to think at the same time, so that a slow
    // machine passes too. If they cannot, the check at the end fails.
    let end = Instant::now() + Duration::from_secs(10);
    let model = PerPhone(move |question: &mut Question| {
        top.fetch_max(mine.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        while top.load(Ordering::SeqCst) <= 60 && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
        mine.fetch_sub(1, Ordering::SeqCst);
        Ok(if question.prompt.contains("See you at four") {
            plan("done", json!({"text": "The chat is open"}))
        } else {
            tap(1)
        })
    });
    let set = set_up(100, model, None, |options| options);
    let goal = json!({"goal": "Open the chat with Priya"});
    let (status, made) = set.tasks.post("/v1/orders", goal);
    assert_eq!(status, 200);
    assert_eq!(made["tasks"].as_array().map(Vec::len), Some(100));
    let done = set.settled(&made["order"], |counts| counts["done"] == 100);
    let results = each(&done["tasks"], "result");
    assert!(results.iter().all(|result| result == "The chat is open"));
    let phones = &set.server.phones;
    assert!(
        set.serials.iter().all(|id| phones.acts(id).len() == 1),
        "every phone was touched once"
    );
    assert_eq!(
        phones.acts("OTHER").len(),
        0,
        "another customer's phone was left alone"
    );
    let most = most.load(Ordering::SeqCst);
    assert!(
        most > 60,
        "the phones work side by side, at most {most} did"
    );
    set.all_given_back();
}

#[test]
fn of_a_hundred_phones_those_that_stop_show_where_and_are_sent_on() {
    let model = PerPhone(|_: &mut Question| Ok(plan("done", json!({"text": "Fine"}))));
    let set = set_up(100, model, None, |options| options);
    let lock = |on: bool| {
        let mut world = set.server.phones.world();
        for id in &set.serials[..30] {
            world.phones.get_mut(id).unwrap().locked = on;
        }
    };
    lock(true);
    let (_, made) = set.tasks.post("/v1/orders", json!({"goal": "Look around"}));
    let body = set.settled(&made["order"], |counts| {
        counts["done"] == 70 && counts["needs_person"] == 30
    });
    for task in body["tasks"].as_array().unwrap() {
        let path = format!("/v1/tasks/{}/ending.png", task["task"].as_str().unwrap());
        let stopped = task["status"] == "needs_person";
        assert_eq!(
            task["ending"],
            if stopped { json!(path) } else { json!(null) }
        );
        let (status, png) = set.tasks.send("GET", &path, None);
        assert_eq!(status, if stopped { 200 } else { 404 });
        assert_eq!(png.starts_with(b"\x89PNG"), stopped);
        assert_eq!(set.ben.get(&path).0, 404, "another customer's picture");
    }
    lock(false);
    let order = made["order"].as_str().unwrap();
    set.tasks
        .post(&format!("/v1/orders/{order}/resume"), json!({}));
    set.settled(&made["order"], |counts| counts["done"] == 100);
    set.all_given_back();
    assert_eq!(set.tasks.get("/v1/phones").1["at_once"], 100);
}

#[test]
fn an_order_goes_to_the_phones_that_are_on_or_to_those_named_or_to_none() {
    let set = set_up(3, wait(), None, |options| options);
    let phones = &set.server.phones;
    phones.world().phones.get_mut("P002").expect("a phone").on = false;
    let to = |body: Value| {
        let (_, made) = set.tasks.post("/v1/orders", body);
        each(&made["tasks"], "phone")
    };
    assert_eq!(to(json!({"goal": "Look"})), ["P001", "P003"]);
    let named = json!({"goal": "Look", "phones": ["P003", "P002", "P003"]});
    assert_eq!(to(named), ["P002", "P003"]);
    let count = || {
        let tasks = set.server.store.tasks(set.ana.id, None, None, 50);
        tasks.expect("her tasks").len()
    };
    let before = count();
    let status = |body: Value| set.tasks.post("/v1/orders", body).0;
    let wrong = json!({"goal": "Look", "phones": ["P001", "OTHER"]});
    assert_eq!(status(wrong), 404);
    assert_eq!(count(), before, "a wrong phone leaves no half an order");
    assert_eq!(status(json!({"goal": "Look", "phones": []})), 400);
    for phone in phones.world().phones.values_mut() {
        phone.on = false;
    }
    assert_eq!(status(json!({"goal": "Look"})), 409);
}

#[test]
fn a_phone_reserved_for_an_account_takes_part_under_its_account() {
    let model = Scripted::new([plan("done", json!({"text": "ok"}))]);
    let set = set_up(2, model, None, |options| options);
    let bound = set.server.store.bind_account(&set.ana, "qa-1", "P002");
    bound.expect("bound");
    let (_, body) = set.tasks.post("/v1/orders", json!({"goal": "Look"}));
    let accounts = each(&body["tasks"], "account");
    assert_eq!(accounts, [Value::Null, json!("qa-1")]);
    set.settled(&body["order"], |counts| counts["done"] == 2);
}

#[test]
fn asking_twice_with_the_same_id_makes_one_order() {
    let set = set_up(3, wait(), None, |options| options);
    let body = json!({"goal": "Look", "id": "o-1"});
    let (_, first) = set.tasks.post("/v1/orders", body.clone());
    let (_, again) = set.tasks.post("/v1/orders", body);
    assert_eq!(again["order"], first["order"]);
    let (_, all) = set.tasks.get("/v1/tasks");
    assert_eq!(all["tasks"].as_array().map(Vec::len), Some(3));
    let other = json!({"goal": "Else", "id": "o-1"});
    assert_eq!(set.tasks.post("/v1/orders", other).0, 409);
}

#[test]
fn stopping_an_order_stops_every_phone_before_its_next_touch() {
    let model = PerPhone(|question: &mut Question| {
        question.stop.sleep(Duration::from_secs(3600))?;
        Err(Fail::service("nobody stopped it"))
    });
    let set = set_up(20, model, None, |options| Options {
        parallel: 10,
        ..options
    });
    let (_, body) = set.tasks.post("/v1/orders", json!({"goal": "Look"}));
    set.settled(&body["order"], |counts| {
        counts["running"] == 10 && counts["queued"] == 10
    });
    let order = body["order"].as_str().expect("an order");
    let cancel = format!("/v1/orders/{order}/cancel");
    assert_eq!(
        set.ben.ask("POST", &cancel, None).0,
        404,
        "another customer cannot reach it"
    );
    let (_, stopped) = set.tasks.ask("POST", &cancel, None);
    assert_eq!(stopped["counts"], json!({"cancelled": 20}));
    set.all_given_back();
    let phones = &set.server.phones;
    assert!(set.serials.iter().all(|id| phones.acts(id).is_empty()));
}

#[test]
fn every_phone_still_asks_before_a_step_that_counts_and_one_yes_is_for_one_phone() {
    let model = PerPhone(|question: &mut Question| {
        Ok(if question.prompt.contains("On my way") {
            plan("done", json!({"text": "Sent"}))
        } else if question.prompt.contains("Send") {
            tap(4)
        } else {
            tap(1)
        })
    });
    let set = set_up(3, model, None, |options| options);
    let (_, body) = set.tasks.post("/v1/orders", json!({"goal": "Tell Priya"}));
    let asking = set.settled(&body["order"], |counts| counts["waiting"] == 3);
    let task = &asking["tasks"][0];
    let answer = format!(
        "/v1/tasks/{}/approvals/{}",
        task["task"].as_str().expect("a task"),
        task["approval"]["id"].as_str().expect("an approval")
    );
    let yes = json!({"approve": true});
    assert_eq!(set.tasks.post(&answer, yes.clone()).0, 403);
    set.approve.post(&answer, yes);
    let after = set.settled(&body["order"], |counts| counts["done"] == 1);
    assert_eq!(after["counts"]["waiting"], 2);
    let screens: Vec<String> = ["P001", "P002", "P003", "OTHER"]
        .iter()
        .map(|id| set.server.phones.world().phones[*id].screen.clone())
        .collect();
    assert_eq!(screens, ["sent", "chat", "chat", "home"]);
}

#[test]
fn a_plain_order_is_carried_out_without_a_model_and_any_other_waits_for_one() {
    let set = set_up(3, wait(), None, |options| Options {
        model: Box::new(|_| Err(Fail::fatal("Set ANTHROPIC_API_KEY"))),
        ..options
    });
    let goal = json!({"goal": "Open Settings."});
    let (_, plain) = set.tasks.post("/v1/orders", goal);
    set.settled(&plain["order"], |counts| counts["done"] == 3);
    assert_eq!(set.server.phones.acts("P001").len(), 1);
    let goal = json!({"goal": "Find the version"});
    let (_, other) = set.tasks.post("/v1/orders", goal);
    set.settled(&other["order"], |counts| counts["needs_person"] == 3);
    assert_eq!(set.server.phones.acts("P001").len(), 1);
}

#[test]
fn speech_becomes_text_and_starts_nothing_by_itself() {
    let without = set_up(3, wait(), None, |options| options);
    let (status, _) = without.tasks.send("POST", "/v1/voice", Some(b"sound"));
    assert_eq!(status, 501);
    assert_eq!(without.tasks.get("/v1/tasks").1["tasks"], json!([]));
    // Neither of these gets as far as running the speech program.
    #[cfg(target_os = "macos")]
    {
        let folder = common::Folder::new();
        let voice = Voice::new(&folder.0, "en-US").expect("the program is in place");
        assert!(voice.is_some(), "this was built with speech");
        let set = set_up(3, wait(), voice, |options| options);
        let (status, body) = set.tasks.ask("POST", "/v1/voice", Some("sound"));
        let why = json!({"error": "send the sound as a WAV file"});
        assert_eq!((status, body), (400, why));
        assert_eq!(set.tasks.get("/v1/tasks").1["tasks"], json!([]));
        let too_long = vec![0; 8 * 1024 * 1024 + 1];
        let (status, _) = set.tasks.send("POST", "/v1/voice", Some(&too_long));
        assert_eq!(status, 413);
    }
    let nobody = without.server.client(None);
    assert_eq!(nobody.send("POST", "/v1/voice", Some(b"x")).0, 401);
    let (_, page) = nobody.send("GET", "/", None);
    assert!(String::from_utf8_lossy(&page).contains("Phone commander"));
}

#[test]
fn only_so_many_requests_go_to_surface_at_once_and_one_that_is_stopped_gives_up_its_place_in_line()
{
    let turn = &Turns::new(2);
    let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (stop, never, release) = (&Stop::default(), &Stop::default(), &Stop::default());
    // Lasts until `time` is over or `end` is stopped.
    let work = &|time: Duration, end: &Stop| {
        most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        let _ = end.sleep(time);
        now.fetch_sub(1, Ordering::SeqCst);
    };
    let short = Duration::from_millis(30);
    let long = Duration::from_secs(5);
    let out = thread::scope(|scope| {
        // The first two keep both places until the third has given up.
        let held = || scope.spawn(move || turn.take(never, || work(long, release)));
        let next = |stop| scope.spawn(move || turn.take(stop, || work(short, never)));
        let (first, second) = (held(), held());
        until("both places taken", || {
            (now.load(Ordering::SeqCst) == 2).then_some(())
        });
        let third = next(stop);
        thread::sleep(Duration::from_millis(10));
        let (fourth, fifth) = (next(never), next(never));
        stop.stop();
        let third = third.join();
        release.stop();
        [
            first.join(),
            second.join(),
            third,
            fourth.join(),
            fifth.join(),
        ]
        .map(|out| out.expect("no panic").is_ok())
    });
    assert_eq!(out, [true, true, false, true, true]);
    assert_eq!(most.load(Ordering::SeqCst), 2);
    most.store(0, Ordering::SeqCst);
    thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(move || turn.take(never, || work(short, never)));
        }
    });
    assert_eq!(
        most.load(Ordering::SeqCst),
        2,
        "no place was lost to the one that was stopped"
    );
}

/// Six phones, of which so many show a check for robots.
fn with_checks(checks: usize, free: &Arc<AtomicUsize>) -> (Setup, Value) {
    let free = Arc::clone(free);
    let model = PerPhone(move |_: &mut Question| {
        Ok(match free.load(Ordering::SeqCst) {
            0 => plan("wait", json!({})),
            _ => plan("done", json!({"text": "Fine"})),
        })
    });
    let set = set_up(6, model, None, |options| Options {
        parallel: 4,
        ..options
    });
    for id in &set.serials[..checks] {
        set.server.phones.show(id, "robot");
    }
    let (_, made) = set.tasks.post("/v1/orders", json!({"goal": "Look around"}));
    (set, made["order"].clone())
}

#[test]
fn the_same_warning_on_three_phones_pauses_the_rest_until_a_person_resumes() {
    let free = Arc::new(AtomicUsize::new(0));
    let (set, order) = with_checks(3, &free);
    let body = set.settled(&order, |counts| {
        counts["needs_person"] == 3 && counts["paused"] == 3
    });
    for task in body["tasks"].as_array().unwrap() {
        if task["status"] == "paused" {
            let reason = task["reason"].as_str().unwrap();
            assert!(reason.contains("3 phones"), "{reason}");
        }
    }
    until("the paused phones to be free", || {
        let mut rest = set.serials[3..].iter();
        rest.all(|id| set.server.phones.claim_of(id).is_none())
            .then_some(())
    });
    for id in &set.serials {
        set.server.phones.show(id, "home");
    }
    free.store(1, Ordering::SeqCst);
    let path = format!("/v1/orders/{}/resume", order.as_str().unwrap());
    set.tasks.post(&path, json!({}));
    set.settled(&order, |counts| counts["done"] == 6);
}

#[test]
fn a_warning_on_two_phones_leaves_the_others_at_work() {
    let free = Arc::new(AtomicUsize::new(1));
    let (set, order) = with_checks(2, &free);
    set.settled(&order, |counts| {
        counts["needs_person"] == 2 && counts["done"] == 4
    });
}

#[test]
fn a_phone_that_waits_for_its_owner_is_paused_with_the_rest_and_freed() {
    let shown = Arc::new(AtomicBool::new(false));
    let checks = Arc::clone(&shown);
    let model = PerPhone(move |question: &mut Question| {
        if question.prompt.contains("Send") {
            return Ok(tap(4));
        }
        // The others would stop by themselves after ten steps that change nothing.
        while !checks.load(Ordering::SeqCst) {
            question.stop.sleep(Duration::from_millis(5))?;
        }
        Ok(plan("wait", json!({})))
    });
    let set = set_up(4, model, None, |options| options);
    let phones = &set.server.phones;
    phones.show("P004", "chat");
    let (_, made) = set.tasks.post("/v1/orders", json!({"goal": "Tell Priya"}));
    set.settled(&made["order"], |counts| counts["waiting"] == 1);
    assert!(phones.claim_of("P004").is_some());
    for id in &set.serials[..3] {
        phones.show(id, "robot");
    }
    shown.store(true, Ordering::SeqCst);
    let body = set.settled(&made["order"], |counts| {
        counts["needs_person"] == 3 && counts["paused"] == 1
    });
    let tasks = body["tasks"].as_array().unwrap();
    let paused = tasks
        .iter()
        .find(|task| task["status"] == "paused")
        .unwrap();
    assert_eq!(paused["phone"], "P004");
    assert_eq!(paused["approval"], Value::Null, "the question is withdrawn");
    until("the phone to be free", || {
        phones.claim_of("P004").is_none().then_some(())
    });
}

#[test]
fn a_task_that_has_ended_does_not_keep_an_order_from_stopping_the_others() {
    let set = set_up(3, wait(), None, |options| options);
    let store = &set.server.store;
    let order = store
        .add_order(set.ana.id, &work("Look"), &set.serials)
        .unwrap();
    let tasks = store.tasks_of(&order.id).unwrap();
    // The first one ends after the order was read, and before it is told to stop.
    store
        .ask(set.ana.id, &tasks[0].0.id, Ask::Cancel)
        .expect("it ends");
    let asked = store.ask_order(&order.id, Ask::Cancel).unwrap();
    let asked: Vec<&String> = asked.iter().map(|task| &task.id).collect();
    assert_eq!(asked, [&tasks[1].0.id, &tasks[2].0.id]);
    let after = store.tasks_of(&order.id).unwrap();
    assert!(after.iter().all(|(task, _)| task.status == "cancelled"));
}

#[test]
fn a_goal_can_name_the_phone_it_goes_to() {
    let set = set_up(
        2,
        PerPhone(|_: &mut Question| Ok(plan("done", json!({"text": "Fine"})))),
        None,
        |options| options,
    );
    let goal = "Open http://127.0.0.1/{phone} there";
    let (_, made) = set.tasks.post("/v1/orders", json!({"goal": goal}));
    let body = set.settled(&made["order"], |counts| counts["done"] == 2);
    assert_eq!(body["goal"], goal);
    for task in body["tasks"].as_array().unwrap() {
        let own = goal.replace("{phone}", task["phone"].as_str().unwrap());
        assert_eq!(task["goal"], own);
    }
}
