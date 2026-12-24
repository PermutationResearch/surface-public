mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{made, plan, until, Scripted};
use serde_json::{json, Value};
use std::{sync::mpsc, thread};
use steps::{ended, proposed, taken, Steps};
use surface_agent::{model::Question, step::Status};

fn set_up() -> Steps {
    Steps::new("Tell Priya I am on my way")
}

fn ahead(action: &str, target: &str, text: &str, weighty: impl Into<Value>) -> Value {
    json!({"action": action, "target": target, "text": text, "weighty": weighty.into()})
}

fn early(question: &mut Question, part: Value) {
    if let Some((_, early)) = &mut question.early {
        early(&part);
    }
}

fn part(line: i64) -> Value {
    json!({"action": "tap", "line": line, "x": 0, "y": 0, "text": "", "weighty": false})
}

#[test]
fn moves_planned_ahead_are_made_without_asking_the_model_again() {
    let then = [ahead("type", "Message", "On my way", false)];
    let model = Scripted::blind([plan("tap", json!({"line": 1, "then": then}))]);
    let mut steps = set_up();
    assert_eq!(taken(&steps.go(&model)).0, r#"tap "Chat""#);
    assert_eq!(steps.phones.world().phones["P1"].screen, "chat");
    let out = steps.go(&model);
    assert_eq!(taken(&out).0, r#"type "On my way" (planned)"#);
    assert_eq!(taken(&out).1, "done");
    assert_eq!(model.asked().len(), 1);
    assert_eq!(
        steps.phones.acts("P1").last().expect("a touch")["text"],
        "On my way"
    );
}

#[test]
fn a_planned_move_that_needs_the_owner_goes_back_to_the_model() {
    let then = [ahead("tap", "Send", "", false)];
    let model = Scripted::blind([
        plan("tap", json!({"line": 1, "then": then})),
        plan("wait", json!({})),
    ]);
    let mut steps = set_up();
    steps.go(&model);
    let out = steps.go(&model);
    assert_eq!(taken(&out).0, "wait");
    assert_eq!(steps.phones.acts("P1").len(), 2, "Send was not touched");
    assert_eq!(model.asked().len(), 2);
    let prompt = &model.asked()[1].prompt;
    let why = r#"planned move tap "Send" was not made: the owner must agree to it first"#;
    assert!(prompt.contains(why), "{prompt}");
}

#[test]
fn a_planned_move_the_model_calls_weighty_or_does_not_say_so_of_goes_back_to_it() {
    for weighty in [json!(true), Value::Null] {
        let then = [ahead("tap", "Attach", "", weighty)];
        let model = Scripted::blind([
            plan("tap", json!({"line": 1, "then": then})),
            plan("wait", json!({})),
        ]);
        let mut steps = set_up();
        steps.go(&model);
        steps.go(&model);
        assert_eq!(
            steps
                .phones
                .kinds("P1")
                .iter()
                .filter(|kind| *kind == "tap")
                .count(),
            1
        );
        let prompt = &model.asked()[1].prompt;
        let why = r#"planned move tap "Attach" was not made: the owner must agree"#;
        assert!(prompt.contains(why), "{prompt}");
    }
}

#[test]
fn a_planned_ok_goes_back_to_the_model_which_sees_what_it_agrees_to() {
    let then = [ahead("tap", "OK", "", false)];
    let model = Scripted::blind([plan("home", json!({"then": then})), plan("wait", json!({}))]);
    let mut steps = set_up();
    steps.go(&model);
    steps.phones.show("P1", "empty");
    steps.go(&model);
    assert_eq!(
        steps
            .phones
            .kinds("P1")
            .iter()
            .filter(|kind| *kind == "tap")
            .count(),
        0
    );
    let prompt = &model.asked()[1].prompt;
    let why = r#"planned move tap "OK" was not made: its name does not say what it agrees to"#;
    assert!(prompt.contains(why), "{prompt}");
}

#[test]
fn a_planned_move_whose_line_is_not_there_goes_back_to_the_model() {
    let then = [
        ahead("tap", "Photos", "", false),
        ahead("back", "", "", false),
    ];
    let model = Scripted::blind([
        plan("tap", json!({"line": 1, "then": then})),
        plan("wait", json!({})),
    ]);
    let mut steps = set_up();
    steps.go(&model);
    steps.go(&model);
    let prompt = &model.asked()[1].prompt;
    let why = r#"planned move tap "Photos" was not made: no line is named "Photos""#;
    assert!(prompt.contains(why), "{prompt}");
    steps.go(&model);
    assert_eq!(model.asked().len(), 3, "the rest of the plan was dropped");
}

#[test]
fn a_password_screen_stops_planned_moves_for_a_person() {
    let then = [ahead("tap", "Next", "", false)];
    let model = Scripted::blind([plan("tap", json!({"line": 2, "then": then}))]);
    let mut steps = set_up();
    steps.go(&model);
    assert_eq!(steps.phones.world().phones["P1"].screen, "login");
    ended(&steps.go(&model), Status::NeedsPerson);
    assert_eq!(steps.phones.acts("P1").len(), 1);
    assert_eq!(model.asked().len(), 1);
}

#[test]
fn an_answer_with_a_broken_plan_ahead_is_refused() {
    let model = Scripted::blind([plan("tap", json!({"line": 1, "then": "tap Send"}))]);
    let mut steps = set_up();
    let out = steps.go(&model);
    assert!(
        taken(&out).1.contains("refused, then was missing or wrong"),
        "{out:?}"
    );
    assert_eq!(steps.phones.acts("P1").len(), 0);
}

#[test]
fn the_move_is_made_while_the_model_is_still_writing_the_rest_of_its_answer() {
    let (release, released) = mpsc::channel::<()>();
    let model = Scripted::blind([made(move |question| {
        early(question, part(1));
        // An error means the test has failed and let go of it.
        let _ = released.recv();
        Ok(plan("tap", json!({"line": 1})))
    })]);
    let steps = set_up();
    let out = thread::scope(|scope| {
        let release = release;
        let out = scope.spawn(|| steps.step(&model).expect("a step").0);
        // The model holds its answer back until it is released below.
        until("the tap before the answer is finished", || {
            (steps.phones.world().phones["P1"].screen == "chat").then_some(())
        });
        release.send(()).expect("the model waits");
        out.join().expect("the step ends")
    });
    assert_eq!(taken(&out).0, r#"tap "Chat""#);
    assert_eq!(steps.phones.acts("P1").len(), 1);
}

#[test]
fn a_move_that_needs_the_owner_is_never_made_early() {
    let model = Scripted::blind([made(|question| {
        early(question, part(4));
        Ok(plan("tap", json!({"line": 4})))
    })]);
    let mut steps = set_up();
    steps.phones.show("P1", "chat");
    let out = steps.go(&model);
    assert_eq!(proposed(&out)["name"], r#"tap "Send""#);
    assert_eq!(steps.phones.acts("P1").len(), 0);
}
