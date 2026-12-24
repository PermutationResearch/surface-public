mod common;

use common::{made, plan, serve, temp_store, until, Answer, Asked, Desk, Folder, Phones, Scripted};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::{
        atomic::{AtomicI64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};
use surface_agent::{
    runner::{Options, Runner},
    store::{lock_folder, Ask, Customer, Store, Task, Work},
    surface::{Surface, Token},
    Fail,
};

const WAIT: Duration = Duration::from_secs(30);

fn tap(line: i64) -> Value {
    plan("tap", json!({"line": line}))
}

fn add(store: &Store, ana: &Customer, goal: &str, max_steps: i64) -> String {
    let work = Work {
        goal: goal.into(),
        reference: None,
        max_steps,
        max_ms: 60_000,
    };
    store
        .add_task(ana.id, &work, None, None)
        .expect("a task")
        .id
}

fn task(desk: &Desk, goal: &str) -> String {
    let id = add(&desk.store, &desk.ana, goal, 50);
    desk.runner.poke();
    id
}

fn reach(store: &Store, id: &str, status: &str) -> Task {
    until(status, || {
        Some(store.get(id).expect("the task")).filter(|task| task.status == status)
    })
}

fn steps(store: &Store, id: &str) -> Vec<String> {
    let events = store.events(id, 0, 200).expect("its events").into_iter();
    let steps = events.filter(|event| event.kind == "step");
    steps
        .map(|event| format!("{}: {}", event.text, event.outcome.unwrap_or_default()))
        .collect()
}

fn free(phones: &Phones) {
    until("the release", || {
        phones.claim_of("P1").is_none().then_some(())
    });
}

fn runner(store: &Arc<Store>, surface: &Arc<Surface>, model: &Arc<Scripted>) -> Runner {
    let model = Arc::clone(model);
    let options = Options {
        tick: Duration::from_millis(10),
        retry: Duration::from_millis(1),
        settle: Duration::from_millis(1),
        asks: true,
        log: Box::new(|_| {}),
        ask_every: true,
        ..Options::new(
            Arc::clone(store),
            Arc::clone(surface),
            Box::new(move |_| Ok(model.clone())),
        )
    };
    Runner::new(options).expect("a runner")
}

/// Ana with the phone P1, where the test needs the folder or its own store.
struct Own {
    phones: Phones,
    store: Arc<Store>,
    folder: Folder,
    ana: Customer,
}

fn own((store, folder): (Arc<Store>, Folder)) -> Own {
    let ana = store.add_customer("ana", None).expect("a customer");
    store.give_phone(&ana, "P1").expect("a phone");
    let phones = Phones::new(&["P1"]);
    Own {
        phones,
        store,
        folder,
        ana,
    }
}

/// The phone service at `url`, seen through one that passes everything on. After
/// a touch is done, `lose` can hold its answer back, or say that it is lost.
fn between(url: String, lose: impl Fn(&Value) -> bool + Send + Sync + 'static) -> Arc<Surface> {
    let pass = move |asked: Asked| {
        let mut to = TcpStream::connect(url.trim_start_matches("http://")).expect("the phones");
        let body = if asked.body.is_null() {
            String::new()
        } else {
            asked.body.to_string()
        };
        write!(
            to,
            "{} {} HTTP/1.1\r\nAuthorization: Bearer surface-key\r\nContent-Length: {}\r\n\r\n{body}",
            asked.method,
            asked.path,
            body.len()
        )
        .expect("passed on");
        let mut reply = Vec::new();
        to.read_to_end(&mut reply).expect("an answer");
        let end = reply
            .windows(4)
            .position(|four| four == b"\r\n\r\n")
            .expect("a head")
            + 4;
        let head = String::from_utf8_lossy(&reply[..end]);
        let status: u16 = head
            .split_whitespace()
            .nth(1)
            .and_then(|n| n.parse().ok())
            .expect("a status");
        let kind = if head.contains("image/png") {
            "image/png"
        } else {
            "application/json"
        };
        if lose(&asked.body["actions"][0]) {
            return (500, "application/json", b"{}".to_vec());
        }
        (status, kind, reply[end..].to_vec())
    };
    Arc::new(Surface::new(
        &serve(pass),
        Token::Known("surface-key".into()),
    ))
}

/// An answer that the test gives later, through what arrives at `at_work`.
fn held(at_work: mpsc::Sender<mpsc::Sender<Value>>) -> Answer {
    made(move |question| {
        let (give, given) = mpsc::channel();
        at_work.send(give).expect("the test listens");
        loop {
            if let Ok(value) = given.try_recv() {
                return Ok(value);
            }
            question.stop.sleep(Duration::from_millis(3))?;
        }
    })
}

#[test]
fn a_task_goes_step_by_step_to_a_checked_result_then_frees_its_phone() {
    let (desk, model) = Desk::new(
        &["P1"],
        Scripted::new([
            plan("tap", json!({"line": 1, "memory": "in the chat app"})),
            plan("done", json!({"text": "Four o'clock"})),
        ]),
    );
    let id = task(&desk, "When does Priya come?");
    desk.start();
    let done = reach(&desk.store, &id, "done");
    assert_eq!(done.result.as_deref(), Some("Four o'clock"));
    assert_eq!(done.steps, 1);
    assert_eq!((done.input_tokens, done.output_tokens), (21, 5));
    assert_eq!(steps(&desk.store, &id), [r#"tap "Chat": done"#]);
    let asked = model.asked();
    assert!(
        asked[1].prompt.contains("Your memory:\nin the chat app"),
        "{}",
        asked[1].prompt
    );
    assert!(
        asked[1].prompt.contains(r#"- tap "Chat": done"#),
        "{}",
        asked[1].prompt
    );
    assert!(asked[2].check, "the result was checked");
    free(&desk.phones);
    assert_eq!(desk.store.held().unwrap().len(), 0);
}

#[test]
fn far_more_than_twelve_steps_are_fine_the_tasks_own_limit_is_kept() {
    let mut turn = 0;
    let model = Scripted::new([made(move |_| {
        turn += 1;
        Ok(plan(if turn % 2 == 0 { "back" } else { "home" }, json!({})))
    })]);
    let (desk, _) = Desk::new(&["P1"], model);
    let id = add(&desk.store, &desk.ana, "keep going", 45);
    desk.start();
    let failed = reach(&desk.store, &id, "failed");
    assert_eq!(failed.steps, 45);
    let reason = failed.reason.unwrap();
    assert!(reason.contains("45 steps"), "{reason}");
}

#[test]
fn a_task_that_fails_shows_where_it_ended_before_the_phone_is_freed() {
    let (desk, _) = Desk::new(&["P1"], Scripted::new([tap(1)]));
    let id = add(&desk.store, &desk.ana, "Tap once", 1);
    desk.start();
    let reason = reach(&desk.store, &id, "failed").reason.unwrap();
    free(&desk.phones);
    let world = desk.phones.world();
    assert_eq!(world.phones["P1"].gave_up, [reason]);
}

#[test]
fn cancelling_during_the_last_picture_still_frees_the_phone() {
    let (desk, _) = Desk::new(&["P1"], Scripted::new([tap(1)]));
    let id = task(&desk, "When does Priya come?");
    let (store, runner, ana) = (desk.store.clone(), desk.runner.clone(), desk.ana.id);
    let mut world = desk.phones.world();
    world.phones.get_mut("P1").unwrap().locked = true;
    let cancelled = id.clone();
    world.on_gave_up = Some(Box::new(move || {
        let task = store.ask(ana, &cancelled, Ask::Cancel).unwrap();
        runner.free_task(&task);
    }));
    drop(world);
    desk.start();
    reach(&desk.store, &id, "cancelled");
    free(&desk.phones);
}

#[test]
fn sending_waits_for_the_owner_then_happens_once() {
    let (desk, _) = Desk::new(
        &["P1"],
        Scripted::new([
            tap(1),
            plan("type", json!({"text": "On my way"})),
            tap(4),
            plan("done", json!({"text": "Sent"})),
        ]),
    );
    let id = task(&desk, "Tell Priya I am on my way");
    desk.start();
    reach(&desk.store, &id, "waiting");
    assert_eq!(
        desk.phones.world().phones["P1"].screen,
        "chat",
        "nothing was sent"
    );
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    assert_eq!(asked.proposal["name"], r#"tap "Send""#);
    assert_eq!(asked.proposal["typed"], json!(["On my way"]));
    assert_eq!(
        desk.store.picture(&id, &asked.id).unwrap().unwrap()[..4],
        0x8950_4e47u32.to_be_bytes()
    );
    assert!(
        desk.phones.claim_of("P1").is_some(),
        "the phone is kept on this screen"
    );
    desk.store
        .answer(desk.ana.id, &id, &asked.id, true, None)
        .unwrap();
    reach(&desk.store, &id, "done");
    assert_eq!(
        desk.phones
            .acts("P1")
            .iter()
            .filter(|act| act["n"] == 4)
            .count(),
        1
    );
    assert_eq!(
        steps(&desk.store, &id),
        [
            r#"tap "Chat": done"#,
            r#"type "On my way": done"#,
            r#"tap "Send": done"#
        ]
    );
    let again = desk
        .store
        .answer(desk.ana.id, &id, &asked.id, true, None)
        .unwrap_err();
    assert!(again.message.contains("already"), "{again}");
}

#[test]
fn a_drag_onto_a_button_that_counts_waits_for_the_owner_too() {
    let (desk, _) = Desk::new(
        &["P1"],
        Scripted::new([
            tap(1),
            plan("drag", json!({"line": 5, "text": "line 4"})),
            plan("done", json!({"text": "Sent"})),
        ]),
    );
    let id = task(&desk, "Send Priya the picture");
    desk.start();
    reach(&desk.store, &id, "waiting");
    assert_eq!(desk.phones.acts("P1").len(), 1, "nothing was dragged");
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    assert_eq!(asked.proposal["name"], r#"drag "Attach" to "Send""#);
    desk.store
        .answer(desk.ana.id, &id, &asked.id, true, None)
        .unwrap();
    reach(&desk.store, &id, "done");
    let drag = json!({"type": "swipe", "from": [540, 450], "to": [540, 350], "ms": 800});
    assert_eq!(desk.phones.acts("P1").last(), Some(&drag));
}

#[test]
fn a_no_is_told_to_the_model_with_the_owners_words() {
    let (desk, model) = Desk::new(
        &["P1"],
        Scripted::new([tap(1), tap(4), plan("done", json!({"text": "Left it"}))]),
    );
    let id = task(&desk, "Tell Priya");
    desk.start();
    reach(&desk.store, &id, "waiting");
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    desk.store
        .answer(desk.ana.id, &id, &asked.id, false, Some("I will call her"))
        .unwrap();
    reach(&desk.store, &id, "done");
    assert_eq!(desk.phones.world().phones["P1"].screen, "chat");
    let prompt = &model.asked()[2].prompt;
    let told = r#"tap "Send", next to "See you at four", with "Priya" at the top of the screen: they said no, do not do it, and said: I will call her"#;
    assert!(prompt.contains(told), "{prompt}");
}

#[test]
fn what_was_agreed_is_not_done_on_another_screen() {
    let (desk, _) = Desk::new(
        &["P1"],
        Scripted::new([tap(1), tap(4), plan("done", json!({}))]),
    );
    let id = task(&desk, "Tell Priya");
    desk.start();
    reach(&desk.store, &id, "waiting");
    desk.phones.show("P1", "home");
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    desk.store
        .answer(desk.ana.id, &id, &asked.id, true, None)
        .unwrap();
    reach(&desk.store, &id, "done");
    let last = steps(&desk.store, &id).pop().unwrap();
    assert!(last.contains("not done, the screen had changed"), "{last}");
    assert_eq!(desk.phones.acts("P1").len(), 1);
}

#[test]
fn a_yes_does_not_carry_over_to_other_content_behind_the_same_button() {
    // Neither for a line, nor for Enter in a field of the same name.
    for next in [tap(4), plan("enter", json!({}))] {
        let (desk, _) = Desk::new(
            &["P1"],
            Scripted::new([tap(1), next, plan("done", json!({}))]),
        );
        let id = task(&desk, "Tell Priya");
        desk.start();
        reach(&desk.store, &id, "waiting");
        desk.phones.show("P1", "stranger");
        let asked = desk.store.proposal(&id).unwrap().unwrap();
        desk.store
            .answer(desk.ana.id, &id, &asked.id, true, None)
            .unwrap();
        reach(&desk.store, &id, "done");
        let last = steps(&desk.store, &id).pop().unwrap();
        assert!(last.contains("not done, the screen had changed"), "{last}");
        assert_eq!(
            desk.phones.acts("P1").len(),
            1,
            "nothing was sent to somebody else"
        );
        desk.runner.close();
    }
}

fn reply() -> Value {
    json!({"action": "type", "target": "Message", "text": "On my way", "weighty": false})
}

#[test]
fn a_planned_move_whose_answer_was_lost_is_not_made_again_unasked() {
    let mut scroll = reply();
    (scroll["action"], scroll["target"], scroll["text"]) =
        ("scroll".into(), "".into(), "down".into());
    let model = Arc::new(Scripted::new([
        plan("tap", json!({"line": 1, "then": [reply(), scroll]})),
        plan("done", json!({})),
    ]));
    let one = own(temp_store());
    let lossy = between(one.phones.url.clone(), |act| act["type"] == "type");
    let runner = runner(&one.store, &lossy, &model);
    let id = add(&one.store, &one.ana, "Tell Priya", 50);
    runner.start().unwrap();
    reach(&one.store, &id, "done");
    assert_eq!(one.phones.kinds("P1"), ["tap", "type"]);
    let prompt = &model.asked()[1].prompt;
    let told = r#"type "On my way" (planned): unknown, the phone did not answer"#;
    assert!(prompt.contains(told), "{prompt}");
    runner.close();
}

#[test]
fn a_planned_move_cut_off_by_a_crash_is_not_made_again_after_a_restart() {
    let model = Arc::new(Scripted::new([plan(
        "tap",
        json!({"line": 1, "then": [reply()]}),
    )]));
    let first = own(temp_store());
    let (typing, typed) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let slow = between(first.phones.url.clone(), move |act| {
        if act["type"] == "type" {
            typing.send(()).expect("the test listens");
            // It also ends when the test does.
            let _ = released.lock().unwrap().recv();
        }
        false
    });
    let one = runner(&first.store, &slow, &model);
    let id = add(&first.store, &first.ana, "Tell Priya", 50);
    one.start().unwrap();
    typed.recv_timeout(WAIT).expect("the typing");
    // As after a power cut: another program opens the same folder.
    let store = Arc::new(Store::open(&first.folder.0).unwrap());
    let next = Arc::new(Scripted::new([plan("done", json!({}))]));
    let two = runner(&store, &slow, &next);
    two.start().unwrap();
    reach(&first.store, &id, "done");
    assert_eq!(
        first
            .phones
            .kinds("P1")
            .iter()
            .filter(|kind| *kind == "type")
            .count(),
        1
    );
    let prompt = &next.asked()[0].prompt;
    assert!(
        prompt.contains(r#"type "On my way" (planned): the program stopped here"#),
        "{prompt}"
    );
    release.send(()).unwrap();
    two.close();
    one.close();
}

#[test]
fn text_typed_before_the_model_failed_is_still_shown_when_the_owner_is_asked() {
    let failing = made(|question| {
        if let Some((_, early)) = &mut question.early {
            early(&plan("type", json!({"text": "On my way"})));
        }
        Err(Fail::service("the model went away"))
    });
    let (desk, _) = Desk::new(
        &["P1"],
        Scripted::new([Answer::from(tap(1)), failing, tap(4).into()]),
    );
    let id = task(&desk, "Tell Priya");
    desk.start();
    reach(&desk.store, &id, "waiting");
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    assert_eq!(asked.proposal["typed"], json!(["On my way"]));
}

#[test]
fn typing_cannot_press_enter() {
    for action in ["type", "retype"] {
        for text in ["On my way\n", "a\rb", "a\tb", "a\u{2028}b"] {
            let model = Scripted::new([
                tap(1),
                plan(action, json!({"text": text})),
                plan("done", json!({})),
            ]);
            let (desk, _) = Desk::new(&["P1"], model);
            let id = task(&desk, "Tell Priya");
            desk.start();
            reach(&desk.store, &id, "done");
            let second = &steps(&desk.store, &id)[1];
            assert!(
                second.contains("refused, text cannot hold Enter"),
                "{second}"
            );
            assert_eq!(desk.phones.acts("P1").len(), 1);
            desk.runner.close();
        }
    }
}

#[test]
fn enter_in_a_message_and_a_step_the_model_calls_weighty_also_wait() {
    let seconds = [
        plan("enter", json!({})),
        plan("tap", json!({"line": 5, "weighty": true})),
        plan("tap", json!({"x": 500, "y": 350})),
    ];
    for second in seconds {
        let (desk, _) = Desk::new(&["P1"], Scripted::new([tap(1), second]));
        let id = task(&desk, "Tell Priya");
        desk.start();
        reach(&desk.store, &id, "waiting");
        assert_eq!(desk.phones.acts("P1").len(), 1);
        desk.runner.close();
    }
}

#[test]
fn a_model_that_calls_harmless_steps_weighty_does_not_wake_the_owner() {
    let model = Scripted::new([
        plan("home", json!({"weighty": true})),
        plan("scroll", json!({"text": "down", "weighty": true})),
        plan("back", json!({"weighty": true})),
        plan("done", json!({})),
    ]);
    let (desk, _) = Desk::new(&["P1"], model);
    let id = task(&desk, "look around");
    desk.start();
    reach(&desk.store, &id, "done");
    assert_eq!(steps(&desk.store, &id).len(), 3);
}

#[test]
fn an_app_that_forbids_pictures_is_worked_from_its_lines() {
    let model = Scripted::new([
        tap(1),
        plan("tap", json!({"x": 5, "y": 5})),
        tap(4),
        plan("done", json!({})),
    ]);
    let (desk, model) = Desk::new(&["P1"], model);
    desk.phones.world().phones.get_mut("P1").unwrap().secret = true;
    let id = task(&desk, "Tell Priya");
    desk.start();
    reach(&desk.store, &id, "waiting");
    assert!(!model.asked()[0].picture);
    let second = &steps(&desk.store, &id)[1];
    assert!(second.contains("there is no picture"), "{second}");
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    desk.store
        .answer(desk.ana.id, &id, &asked.id, true, None)
        .unwrap();
    reach(&desk.store, &id, "done");
}

#[test]
fn a_password_or_a_robot_check_stops_the_task_before_the_model_is_asked() {
    // Such screens often forbid pictures too, which must not get in the way.
    for (line, why) in [(2, "password"), (3, "not a robot")] {
        let (desk, model) = Desk::new(&["P1"], Scripted::new([tap(line), tap(2)]));
        desk.phones.world().phones.get_mut("P1").unwrap().secret = true;
        let id = task(&desk, "Get in");
        desk.start();
        let reason = reach(&desk.store, &id, "needs_person").reason.unwrap();
        assert!(reason.contains(why), "{reason}");
        assert!(
            desk.phones.claim_of("P1").is_some() && desk.store.held().unwrap().contains("P1"),
            "the phone is kept for the person on this screen"
        );
        assert_eq!(model.asked().len(), 1);
        assert_eq!(desk.phones.acts("P1").len(), 1);
        // Going on changes nothing while the check is still there.
        desk.store.ask(desk.ana.id, &id, Ask::Resume).unwrap();
        reach(&desk.store, &id, "needs_person");
        assert_eq!(desk.phones.acts("P1").len(), 1);
        desk.runner.close();
    }
}

/// Opens this screen from the phone's home, for a model that then says it is done.
fn on_screen(lines: &[(&str, &str)]) -> (Desk, Arc<Scripted>, String) {
    let done = plan("done", json!({"text": "Read it"}));
    let (desk, model) = Desk::new(&["P1"], Scripted::new([tap(3), done.clone(), done]));
    let shown = common::screen("org.shop", lines, &[]);
    desk.phones.world().screens.insert("robot".into(), shown);
    let id = task(&desk, "Read the page");
    desk.start();
    (desk, model, id)
}

#[test]
fn a_page_about_captchas_is_read_like_any_other() {
    for text in [
        "What is a captcha?",
        "Ana: the captcha on their site is awful",
        "How we verify that reviews are written by human beings",
        "reCAPTCHA and hCaptcha are the two that most sites use",
    ] {
        let (desk, _, id) = on_screen(&[
            ("text", "Help"),
            ("text", text),
            ("checkbox", "checkbox"),
            ("button", "Robot vacuums"),
        ]);
        reach(&desk.store, &id, "done");
        assert_eq!(desk.phones.kinds("P1"), ["tap"], "{text}");
        desk.runner.close();
    }
}

#[test]
fn a_challenge_is_answered_once_and_then_left_to_a_person() {
    for widget in [
        "reCAPTCHA requires verification",
        "hCaptcha challenge",
        "Please solve the reCAPTCHA to continue",
    ] {
        let (desk, model, id) = on_screen(&[("text", "One moment"), ("text", widget)]);
        let reason = reach(&desk.store, &id, "needs_person").reason.unwrap();
        assert!(reason.contains("checks who is there"), "{reason}");
        assert_eq!(model.asked().len(), 1, "only for the way there");
        assert_eq!(desk.phones.kinds("P1"), ["tap", "type"]);
        desk.runner.close();
    }
}

#[test]
fn nobody_answers_the_phone_is_freed_and_the_question_withdrawn() {
    let now = Arc::new(AtomicI64::new(1_000_000));
    let clock = Arc::clone(&now);
    let folder = Folder::new();
    let store =
        Store::with_clock(&folder.0, Box::new(move || clock.load(Ordering::SeqCst))).unwrap();
    let desk = own((Arc::new(store), folder));
    let model = Arc::new(Scripted::new([tap(1), tap(4)]));
    let runner = runner(&desk.store, &desk.phones.surface, &model);
    let id = add(&desk.store, &desk.ana, "Tell Priya", 50);
    runner.start().unwrap();
    reach(&desk.store, &id, "waiting");
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    now.fetch_add(16 * 60_000, Ordering::SeqCst);
    let reason = reach(&desk.store, &id, "paused").reason;
    assert!(
        reason.is_some_and(|reason| reason.contains("Nobody answered")),
        "whoever looks later is told why it stands still"
    );
    free(&desk.phones);
    let late = desk
        .store
        .answer(desk.ana.id, &id, &asked.id, true, None)
        .unwrap_err();
    assert!(late.message.contains("withdrawn"), "{late}");
    runner.close();
}

#[test]
fn a_stopped_program_goes_on_where_it_was_and_says_what_it_does_not_know() {
    let never = made(|question| {
        question.stop.sleep(Duration::from_secs(60))?;
        Err(Fail::service("never answered"))
    });
    let model = Arc::new(Scripted::new([Answer::from(tap(1)), never]));
    let first = own(temp_store());
    let one = runner(&first.store, &first.phones.surface, &model);
    let id = add(&first.store, &first.ana, "When does Priya come?", 50);
    one.start().unwrap();
    until("the second question", || {
        (model.asked().len() == 2).then_some(())
    });
    // As after a power cut: no goodbye, and one step without its outcome.
    first.store.say(&id, "step", "scroll down", None).unwrap();
    let store = Arc::new(Store::open(&first.folder.0).unwrap());
    let next = Arc::new(Scripted::new([plan("done", json!({"text": "Four"}))]));
    let two = runner(&store, &first.phones.surface, &next);
    two.start().unwrap();
    reach(&first.store, &id, "done");
    let prompt = &next.asked()[0].prompt;
    let told = "- tap \"Chat\": done\n- scroll down: the program stopped here";
    assert!(prompt.contains(told), "{prompt}");
    two.close();
    one.close();
}

#[test]
fn a_yes_is_used_up_before_the_phone_is_touched_so_a_crash_cannot_send_twice() {
    let (desk, _) = Desk::new(
        &["P1"],
        Scripted::new([tap(1), tap(4), plan("done", json!({}))]),
    );
    let id = task(&desk, "Tell Priya");
    desk.start();
    reach(&desk.store, &id, "waiting");
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    // The yes is gone by the time the phone is touched.
    let left = Arc::new(Mutex::new(None));
    let (look, store, mine) = (Arc::clone(&left), Arc::clone(&desk.store), id.clone());
    desk.phones.world().on_act = Some(Arc::new(move |_, _| {
        *look.lock().unwrap() = Some(store.approved(&mine).unwrap());
        None
    }));
    desk.store
        .answer(desk.ana.id, &id, &asked.id, true, None)
        .unwrap();
    reach(&desk.store, &id, "done");
    assert_eq!(
        *left.lock().unwrap(),
        Some(None),
        "it looked, and no yes was left"
    );
    assert!(!desk.store.use_up(&asked.id).unwrap());
    assert_eq!(
        desk.phones
            .acts("P1")
            .iter()
            .filter(|act| act["n"] == 4)
            .count(),
        1
    );
}

#[test]
fn pause_and_cancel_hold_before_the_next_touch() {
    let (at_work, questions) = mpsc::channel();
    let (desk, _) = Desk::new(&["P1"], Scripted::new([held(at_work)]));
    let id = task(&desk, "Open the chat");
    desk.start();
    let answer = questions.recv_timeout(WAIT).expect("the question");
    desk.store.ask(desk.ana.id, &id, Ask::Pause).unwrap();
    answer.send(tap(1)).unwrap();
    free(&desk.phones);
    assert_eq!(desk.phones.acts("P1").len(), 0);
    assert_eq!(desk.status(&id), "paused");
    desk.store.ask(desk.ana.id, &id, Ask::Resume).unwrap();
    let answer = questions.recv_timeout(WAIT).expect("the next question");
    desk.store.ask(desk.ana.id, &id, Ask::Cancel).unwrap();
    answer.send(tap(1)).unwrap();
    reach(&desk.store, &id, "cancelled");
    let over = desk.store.ask(desk.ana.id, &id, Ask::Resume).unwrap_err();
    assert!(over.message.contains("cannot resume"), "{over}");
}

#[test]
fn a_phone_locked_with_a_pin_is_left_to_a_person_at_once() {
    let (desk, model) = Desk::new(
        &["P1"],
        Scripted::new([plan("done", json!({"text": "Four"}))]),
    );
    desk.phones.world().phones.get_mut("P1").unwrap().locked = true;
    // A plain command would not notice by itself: it asks no model.
    for goal in ["When does Priya come?", "Go home"] {
        let id = task(&desk, goal);
        desk.start();
        let reason = reach(&desk.store, &id, "needs_person").reason.unwrap();
        assert!(reason.contains("locked"), "{reason}");
        assert_eq!(desk.phones.acts("P1").len(), 0);
        assert_eq!(model.asked().len(), 0);
        desk.store.ask(desk.ana.id, &id, Ask::Cancel).unwrap();
        desk.runner.free_task(&desk.store.get(&id).unwrap());
    }
    desk.phones.world().phones.get_mut("P1").unwrap().locked = false;
    reach(&desk.store, &task(&desk, "When does Priya come?"), "done");
}

#[test]
fn tasks_share_out_the_phones_one_at_a_time_on_each() {
    let (at_work, questions) = mpsc::channel();
    // One for each question, as two are waited for at once.
    let model = Scripted::new([held(at_work.clone()), held(at_work.clone()), held(at_work)]);
    let (desk, _) = Desk::new(&["P1", "P2"], model);
    let ids = ["a", "b", "c"].map(|goal| task(&desk, goal));
    desk.start();
    let next = |what: &str| questions.recv_timeout(WAIT).expect(what);
    let first = next("two tasks at work");
    let second = next("two tasks at work");
    assert_eq!(
        ids.each_ref().map(|id| desk.status(id)),
        ["running", "running", "queued"]
    );
    assert_ne!(
        desk.store.get(&ids[0]).unwrap().serial,
        desk.store.get(&ids[1]).unwrap().serial
    );
    first.send(plan("done", json!({}))).unwrap();
    let third = next("the third task");
    second.send(plan("done", json!({}))).unwrap();
    third.send(plan("done", json!({}))).unwrap();
    for id in &ids {
        reach(&desk.store, id, "done");
    }
}

#[test]
fn a_broken_phone_or_model_is_tried_again_then_left_to_a_person() {
    let mut turn = 0;
    let flaky = Scripted::new([made(move |_| {
        turn += 1;
        if turn <= 3 {
            return Err(Fail::service("http://10.0.0.5 answered 500"));
        }
        Ok(plan("done", json!({})))
    })]);
    let (one, _) = Desk::new(&["P1"], flaky);
    let id = task(&one, "a");
    one.start();
    reach(&one.store, &id, "done");
    let events = format!("{:?}", one.store.events(&id, 0, 200).unwrap());
    assert!(
        !events.contains("10.0.0.5"),
        "a customer does not see what is inside"
    );
    let (dead, _) = Desk::new(
        &["P1"],
        Scripted::new([made(|_| Err(Fail::fatal("bad key")))]),
    );
    let other = task(&dead, "b");
    dead.start();
    let reason = reach(&dead.store, &other, "needs_person").reason.unwrap();
    assert!(reason.contains("operator"), "{reason}");
}

#[test]
fn a_program_that_failed_frees_its_phone_at_once_nobody_on_the_screen_can_mend_it() {
    let (desk, _) = Desk::new(
        &["P1"],
        Scripted::new([made(|_| Err(Fail::fatal("no program")))]),
    );
    let id = task(&desk, "a");
    desk.start();
    reach(&desk.store, &id, "needs_person");
    free(&desk.phones);
    assert_eq!(desk.store.held().unwrap().len(), 0);
    assert_eq!(desk.store.holding().unwrap().len(), 0);
}

#[test]
fn a_task_whose_run_broke_frees_its_phone() {
    // The store cannot be swapped for one that throws, so the run is broken by a
    // panic inside it, which nothing in the step catches.
    let (desk, _) = Desk::new(
        &["P1"],
        Scripted::new([made(|_| panic!("the database broke"))]),
    );
    let id = task(&desk, "a");
    desk.start();
    let reason = reach(&desk.store, &id, "needs_person").reason.unwrap();
    assert!(reason.contains("program failed"), "{reason}");
    free(&desk.phones);
}

#[test]
fn the_same_useless_step_is_not_repeated_for_ever() {
    let (desk, _) = Desk::new(&["P1"], Scripted::new([tap(4)]));
    let id = task(&desk, "Find the settings for sound");
    desk.start();
    let reason = reach(&desk.store, &id, "needs_person").reason.unwrap();
    assert!(reason.contains("changed nothing 3 times"), "{reason}");
    assert_eq!(desk.phones.acts("P1").len(), 3);
}

#[test]
fn a_result_the_check_does_not_believe_is_worked_on_further() {
    let model = Scripted::new([plan("done", json!({"text": "All good"}))])
        .with_verdict(|_| Ok(json!({"achieved": false, "evidence": "this is the home screen"})));
    let (desk, _) = Desk::new(&["P1"], model);
    let id = task(&desk, "Find it");
    desk.start();
    let reason = reach(&desk.store, &id, "needs_person").reason.unwrap();
    assert!(reason.contains("home screen"), "{reason}");
    assert_eq!(steps(&desk.store, &id).len(), 2);
}

#[test]
fn an_answer_that_breaks_the_schema_never_reaches_the_phone() {
    let model = Scripted::new([
        json!({"action": "tap", "line": "1"}),
        plan("shell", json!({"text": "rm"})),
        tap(99),
        plan("open", json!({"text": "tel:911"})),
        plan("done", json!({})),
    ]);
    let (desk, _) = Desk::new(&["P1"], model);
    let id = task(&desk, "x");
    desk.start();
    reach(&desk.store, &id, "done");
    assert_eq!(desk.phones.acts("P1").len(), 0);
    let steps = steps(&desk.store, &id);
    assert!(
        steps.iter().all(|step| step.contains("refused")),
        "{steps:?}"
    );
    assert_eq!(steps.len(), 4);
}

#[test]
fn only_one_program_works_from_a_folder() {
    let (_store, folder) = temp_store();
    let unlock = lock_folder(&folder.0).unwrap();
    let second = lock_folder(&folder.0).map(drop).unwrap_err();
    assert!(second.message.contains("Another Surface agent"), "{second}");
    drop(unlock);
    drop(lock_folder(&folder.0).unwrap());
}

/// The tasks as another program with their file open sees and changes them.
fn file(folder: &Folder) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(folder.0.join("tasks.db")).expect("the file");
    db.busy_timeout(WAIT).expect("a wait");
    db
}

#[test]
fn an_answer_given_as_the_time_runs_out_still_counts() {
    let desk = own(temp_store());
    let model = Arc::new(Scripted::new([tap(1), tap(4)]));
    let runner = runner(&desk.store, &desk.phones.surface, &model);
    let id = add(&desk.store, &desk.ana, "Tell Priya", 50);
    runner.start().unwrap();
    reach(&desk.store, &id, "waiting");
    runner.close();
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    let answered = desk
        .store
        .answer(desk.ana.id, &id, &asked.id, true, None)
        .unwrap();
    assert!(!desk.store.expire(&id).unwrap());
    assert_eq!(desk.store.get(&id).unwrap().status, answered.status);
}

#[test]
fn a_picture_is_kept_only_while_its_question_is_open() {
    let desk = own(temp_store());
    let model = Arc::new(Scripted::new([tap(1), tap(4)]));
    let runner = runner(&desk.store, &desk.phones.surface, &model);
    let id = add(&desk.store, &desk.ana, "Tell Priya", 50);
    runner.start().unwrap();
    reach(&desk.store, &id, "waiting");
    runner.close();
    let kept = || {
        let sql = "SELECT count(*) FROM approvals WHERE picture IS NOT NULL";
        let count = file(&desk.folder).query_row(sql, [], |row| row.get::<_, i64>(0));
        count.expect("a count")
    };
    let asked = desk.store.proposal(&id).unwrap().unwrap();
    assert!(asked.picture);
    assert!(desk.store.picture(&id, &asked.id).unwrap().is_some());
    assert_eq!(kept(), 1);
    desk.store
        .answer(desk.ana.id, &id, &asked.id, false, None)
        .unwrap();
    assert_eq!(kept(), 0);
    assert!(desk.store.picture(&id, &asked.id).unwrap().is_none());
}

#[test]
fn a_task_whose_end_could_not_be_written_down_does_not_run_for_ever() {
    let desk = own(temp_store());
    let model = Arc::new(Scripted::new(Vec::<Value>::new()));
    let runner = runner(&desk.store, &desk.phones.surface, &model);
    let id = add(&desk.store, &desk.ana, "Look around", 50);
    desk.store.ask(desk.ana.id, &id, Ask::Pause).unwrap();
    runner.start().unwrap();
    // As a full disk leaves it: at work, with nobody working on it.
    let sql = "UPDATE tasks SET status = 'running' WHERE id = ?";
    assert_eq!(file(&desk.folder).execute(sql, [&id]).unwrap(), 1);
    let reason = reach(&desk.store, &id, "needs_person").reason.unwrap();
    assert!(reason.contains("program failed"), "{reason}");
    runner.close();
}

#[test]
fn a_task_goes_on_by_itself_when_a_person_has_done_the_check() {
    let done = || plan("done", json!({"text": "Four"}));
    let (desk, model) = Desk::new(&["P1"], Scripted::new([tap(3), done(), done()]));
    let id = task(&desk, "Get in");
    desk.start();
    let reason = reach(&desk.store, &id, "needs_person").reason.unwrap();
    assert!(reason.contains("not a robot"), "{reason}");
    // It waits as long as the check is there, and touches nothing.
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(desk.store.get(&id).unwrap().status, "needs_person");
    assert_eq!(desk.phones.acts("P1").len(), 1);
    assert_eq!(model.asked().len(), 1);
    desk.phones.show("P1", "home");
    reach(&desk.store, &id, "done");
    assert_eq!(desk.phones.acts("P1").len(), 1);
}
