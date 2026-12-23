//! What a customer can ask of the service.
mod common;
#[path = "common/http.rs"]
mod http;

use common::{made, plan, until, Phones, Scripted};
use http::{each, reply, Client, Joined, Server};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    sync::Arc,
    thread,
    time::Duration,
};
use surface_agent::Fail;

struct Setup {
    server: Server,
    model: Arc<Scripted>,
    ana: Joined,
    ben: Joined,
}

fn set_up(model: Scripted) -> Setup {
    let model = Arc::new(model);
    let phones = Phones::new(&["P1", "P2"]);
    let server = Server::new(phones, model.clone(), None, |options| options);
    let ana = server.join("ana", &["P1"]);
    let ben = server.join("ben", &["P2"]);
    Setup {
        server,
        model,
        ana,
        ben,
    }
}

fn tap(line: i64) -> Value {
    plan("tap", json!({ "line": line }))
}

/// A model that answers only by being stopped.
fn thinks() -> Scripted {
    Scripted::new([made(|question| {
        question.stop.sleep(Duration::from_secs(3600))?;
        Err(Fail::service("nobody stopped it"))
    })])
}

fn done() -> Scripted {
    Scripted::new([plan("done", json!({}))])
}

fn str_of(value: &Value) -> &str {
    value.as_str().expect("a text")
}

impl Setup {
    fn status(&self, id: &str) -> String {
        self.server.store.get(id).expect("the task").status
    }

    fn comes_to(&self, what: &str, id: &str, status: &str) {
        until(what, || (self.status(id) == status).then_some(()));
    }
}

#[test]
fn a_customer_gives_a_task_follows_it_and_answers_for_it() {
    let set = set_up(Scripted::new([
        tap(1),
        tap(4),
        plan("done", json!({"text": "Sent"})),
    ]));
    let (tasks, approve) = (&set.ana.tasks, &set.ana.approve);
    let order = json!({"goal": "Tell Priya", "id": "order-7", "max_minutes": 5});
    let (status, made) = tasks.post("/v1/tasks", order);
    assert_eq!(status, 200);
    let path = format!("/v1/tasks/{}", str_of(&made["task"]));
    let order = json!({"goal": "Tell Priya", "id": "order-7"});
    let (_, again) = tasks.post("/v1/tasks", order);
    assert_eq!(again["task"], made["task"], "asking twice makes one task");
    let another = json!({"goal": "Another", "id": "order-7"});
    assert_eq!(tasks.post("/v1/tasks", another).0, 409);
    let follow = |mut task: Value, status: &str| {
        for _ in 0..400 {
            if task["status"] == status {
                break;
            }
            thread::sleep(Duration::from_millis(5));
            task = tasks.get(&path).1;
        }
        task
    };
    let task = follow(Value::Null, "waiting");
    assert_eq!(task["approval"]["step"], "tap \"Send\"");
    let (head, _) = tasks.whole(str_of(&task["approval"]["picture"]));
    assert!(head.contains("\r\nContent-Type: image/png\r\n"), "{head}");
    let answer = format!("{path}/approvals/{}", str_of(&task["approval"]["id"]));
    let yes = json!({"approve": true});
    assert_eq!(
        tasks.post(&answer, yes.clone()).0,
        403,
        "a task key cannot agree"
    );
    assert_eq!(approve.post(&answer, json!({"approve": "yes"})).0, 400);
    assert_eq!(approve.post(&answer, yes).0, 200);
    let task = follow(task, "done");
    assert_eq!(task["result"], "Sent");
    let (_, body) = tasks.get(&format!("{path}/events"));
    let events = body["events"].as_array().expect("events");
    assert!(events
        .iter()
        .any(|event| event["text"] == "tap \"Send\"" && event["outcome"] == "done"));
    let last = &events.last().expect("an event")["n"];
    let (_, later) = tasks.get(&format!("{path}/events?after={last}"));
    assert_eq!(later["events"], json!([]));
}

#[test]
fn one_customer_cannot_see_or_touch_what_is_anothers() {
    let set = set_up(Scripted::new([tap(1), tap(4)]));
    let (ana, ben) = (&set.ana, &set.ben);
    let order = json!({"goal": "Private", "id": "x"});
    let (_, body) = ana.tasks.post("/v1/tasks", order);
    let task = str_of(&body["task"]).to_owned();
    set.comes_to("the question", &task, "waiting");
    let (_, asked) = ana.tasks.get(&format!("/v1/tasks/{task}"));
    let approval = str_of(&asked["approval"]["id"]);
    let picture = format!("/approvals/{approval}.png");
    let answer = format!("/approvals/{approval}");
    for (method, path, body) in [
        ("GET", "", None),
        ("GET", "/events", None),
        ("POST", "/cancel", Some("{}")),
        ("POST", "/pause", Some("{}")),
        ("POST", "/resume", Some("{}")),
        ("GET", picture.as_str(), None),
        ("POST", answer.as_str(), Some(r#"{"approve":true}"#)),
    ] {
        let whole = format!("/v1/tasks/{task}{path}");
        let (status, _) = ben.approve.ask(method, &whole, body);
        assert_eq!(status, 404, "{method}{path}");
    }
    assert_eq!(ben.tasks.get("/v1/tasks").1["tasks"], json!([]));
    let (_, before) = ben.tasks.get(&format!("/v1/tasks?before={task}"));
    assert_eq!(before["tasks"], json!([]));
    let (_, phones) = ben.tasks.get("/v1/phones");
    assert_eq!(each(&phones["phones"], "id"), ["P2"]);
    let hers = json!({"goal": "Use hers", "phone": "P1"});
    assert_eq!(ben.tasks.post("/v1/tasks", hers).0, 404);
    let order = json!({"goal": "Mine", "id": "x"});
    let (_, mine) = ben.tasks.post("/v1/tasks", order);
    assert_ne!(mine["task"], task.as_str(), "the same id is free for each");
    assert_eq!(set.status(&task), "waiting");
    let given = set.server.store.give_phone(&ben.customer, "P1");
    let why = given.expect_err("it is taken").message;
    assert!(why.contains("belongs to ana"), "{why}");
    let taken = set.server.store.take_phone("P1");
    let why = taken.expect_err("it is busy").message;
    assert!(why.contains("still has the task"), "{why}");
}

#[test]
fn without_a_key_there_is_nothing_and_odd_requests_are_refused() {
    let set = set_up(thinks());
    let tasks = &set.ana.tasks;
    assert_eq!(set.server.client(None).get("/v1/tasks").0, 401);
    let wrong = set.server.client(Some("pa_tasks_wrong".into()));
    assert_eq!(wrong.get("/v1/tasks").0, 401);
    for body in [
        "{".to_owned(),
        "[]".to_owned(),
        json!({}).to_string(),
        json!({"goal": " "}).to_string(),
        json!({"goal": "x".repeat(4001)}).to_string(),
        json!({"goal": "x", "max_steps": 0}).to_string(),
        json!({"goal": "x", "max_minutes": 1.5}).to_string(),
        json!({"goal": "x", "shell": "id"}).to_string(),
    ] {
        let start: String = body.chars().take(40).collect();
        let (status, _) = tasks.ask("POST", "/v1/tasks", Some(&body));
        assert_eq!(status, 400, "{start}");
    }
    let long = json!({"goal": "x", "id": "y".repeat(70_000)});
    assert_eq!(tasks.post("/v1/tasks", long).0, 413);
    assert_eq!(tasks.get("/v1/tasks?status=odd").0, 400);
    assert_eq!(tasks.get("/v1/tasks?limit=0").0, 400);
    assert_eq!(tasks.get("/v1/nothing").0, 404);
    let dropped = set.server.store.drop_keys(&set.ana.customer, "tasks");
    dropped.expect("dropped");
    assert_eq!(
        tasks.get("/v1/tasks").0,
        401,
        "a dropped key is dead at once"
    );
}

#[test]
fn cancelling_ends_a_task_while_the_model_is_still_thinking() {
    let set = set_up(thinks());
    let tasks = &set.ana.tasks;
    let (_, body) = tasks.post("/v1/tasks", json!({"goal": "Think"}));
    let task = str_of(&body["task"]);
    until("the question", || {
        (!set.model.asked().is_empty()).then_some(())
    });
    let cancel = format!("/v1/tasks/{task}/cancel");
    let (_, cancelled) = tasks.ask("POST", &cancel, None);
    assert_eq!(cancelled["status"], "cancelled");
    until("the release", || {
        set.server.phones.claim_of("P1").is_none().then_some(())
    });
    let resume = format!("/v1/tasks/{task}/resume");
    assert_eq!(tasks.ask("POST", &resume, None).0, 409);
}

#[test]
fn account_routing_fences_unscoped_tasks_and_exposes_bindings_only_to_the_owner() {
    let set = set_up(done());
    let (ana, ben, store) = (&set.ana, &set.ben, &set.server.store);
    let bound = store.bind_account(&ana.customer, "fixture", "P1");
    bound.expect("bound");
    let list = |client: &Client| client.get("/v1/phones").1["phones"].take();
    assert_eq!(list(&ana.tasks)[0]["account"], "fixture");
    assert_eq!(list(&ben.tasks)[0].get("account"), None);
    let theirs = json!({"goal": "test", "account": "fixture"});
    assert_eq!(ben.tasks.post("/v1/tasks", theirs).0, 404);
    let unscoped = json!({"goal": "test", "phone": "P1"});
    assert_eq!(ana.tasks.post("/v1/tasks", unscoped).0, 409);
    let order = json!({"goal": "check the default test view"});
    let (_, general) = ana.tasks.post("/v1/tasks", order);
    let general = str_of(&general["task"]);
    until("no unbound phone", || {
        let reason = store.get(general).expect("the task").reason;
        (reason.as_deref() == Some("waiting for a matching phone")).then_some(())
    });
    assert_eq!(set.server.phones.world().phones["P1"].look, 0);
    let order = json!({"goal": "check a fixture", "account": "fixture"});
    let (_, scoped) = ana.tasks.post("/v1/tasks", order);
    assert_eq!(scoped["account"], "fixture");
    assert_eq!(scoped["phone"], "P1");
    set.comes_to("the bound job", str_of(&scoped["task"]), "done");
    assert_eq!(set.status(general), "queued");
    let unbound = store.unbind_account(&ana.customer, "fixture");
    unbound.expect("unbound");
    set.comes_to("the general job", general, "done");
}

#[test]
fn an_offline_account_phone_never_falls_back_to_an_online_sibling() {
    let set = set_up(done());
    let (ana, store) = (&set.ana, &set.server.store);
    store.take_phone("P2").expect("taken");
    store.give_phone(&ana.customer, "P2").expect("given");
    let bound = store.bind_account(&ana.customer, "fixture", "P1");
    bound.expect("bound");
    let on = |on: bool| {
        let mut world = set.server.phones.world();
        world.phones.get_mut("P1").expect("a phone").on = on;
    };
    on(false);
    let order = json!({"goal": "read the fixture title", "account": "fixture"});
    let (_, scoped) = ana.tasks.post("/v1/tasks", order);
    let order = json!({"goal": "read a test title"});
    let (_, general) = ana.tasks.post("/v1/tasks", order);
    let (scoped, general) = (str_of(&scoped["task"]), str_of(&general["task"]));
    set.comes_to("the general job on P2", general, "done");
    let serial = |id: &str| store.get(id).expect("the task").serial;
    assert_eq!(serial(general).as_deref(), Some("P2"));
    assert_eq!(set.status(scoped), "queued");
    on(true);
    set.comes_to("P1 back online", scoped, "done");
    assert_eq!(serial(scoped).as_deref(), Some("P1"));
}

#[test]
fn a_request_in_many_small_pieces_is_understood() {
    let set = set_up(thinks());
    let body = json!({"goal": "Arrive slowly"}).to_string();
    let length = format!("Content-Length: {}\r\n", body.len());
    let request = set.ana.tasks.head("POST", "/v1/tasks", &length) + &body;
    let mut stream = set.ana.tasks.connect();
    stream.set_nodelay(true).expect("no delay");
    for piece in request.as_bytes().chunks(5) {
        stream.write_all(piece).expect("sent");
        thread::sleep(Duration::from_millis(2));
    }
    let (head, body) = reply(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    let task: Value = serde_json::from_slice(&body).expect("JSON");
    assert_eq!(task["goal"], "Arrive slowly");
}

#[test]
fn a_body_longer_than_the_limit_gets_413_and_the_client_can_read_that_answer() {
    let set = set_up(thinks());
    let body = vec![b'x'; 4 * 1024 * 1024];
    let length = format!("Content-Length: {}\r\n", body.len());
    let head = set.ana.tasks.head("POST", "/v1/tasks", &length);
    let mut stream = set.ana.tasks.connect();
    stream.write_all(head.as_bytes()).expect("the head is sent");
    stream.write_all(&body).expect("the body is sent");
    let (head, body) = reply(&mut stream);
    assert!(head.starts_with("HTTP/1.1 413 "), "{head}");
    let said: Value = serde_json::from_slice(&body).expect("JSON");
    assert_eq!(said, json!({"error": "at most 64 KB"}));
}

#[test]
fn a_request_with_expect_100_continue_gets_the_interim_answer_and_then_the_real_one() {
    let set = set_up(thinks());
    let body = json!({"goal": "Wait to be asked"}).to_string();
    let more = format!("Expect: 100-continue\r\nContent-Length: {}\r\n", body.len());
    let head = set.ana.tasks.head("POST", "/v1/tasks", &more);
    let mut stream = set.ana.tasks.connect();
    stream.write_all(head.as_bytes()).expect("the head is sent");
    let mut interim = [0; 25];
    stream.read_exact(&mut interim).expect("the interim answer");
    assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
    stream.write_all(body.as_bytes()).expect("the body is sent");
    let (head, body) = reply(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    let task: Value = serde_json::from_slice(&body).expect("JSON");
    assert_eq!(task["goal"], "Wait to be asked");
}

#[test]
fn a_phone_whose_id_holds_a_colon_is_given_a_task_and_asked_for_under_that_id() {
    let serial = "192.168.1.5:5555";
    let phones = Phones::new(&[serial]);
    let server = Server::new(phones, Arc::new(done()), None, |options| options);
    let ana = server.join("ana", &[serial]);
    let order = json!({"goal": "Look", "phone": serial});
    let (status, task) = ana.tasks.post("/v1/tasks", order);
    assert_eq!(status, 200);
    assert_eq!(task["phone"], serial);
    let id = str_of(&task["task"]);
    until("the task done and the phone free", || {
        let done = server.store.get(id).expect("the task").status == "done";
        (done && server.phones.claim_of(serial).is_none()).then_some(())
    });
    let calls = server.phones.world().calls.clone();
    for (method, what) in [("GET", "look"), ("POST", "release")] {
        let wanted = format!("{method} /v1/devices/{serial}/{what}");
        assert!(calls.contains(&wanted), "{wanted} is not in {calls:?}");
    }
}
