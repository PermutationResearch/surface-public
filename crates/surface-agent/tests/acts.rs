//! The agent asks before a step that counts, unless the owner turned that off.
mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{plan, Desk, Scripted};
use serde_json::{json, Value};
use steps::{ended, taken, Steps};
use surface_agent::{runner::Options, step::Status};

fn tap(line: i64) -> Value {
    plan("tap", json!({ "line": line }))
}

fn alone(goal: &str) -> Steps {
    Steps {
        asks: false,
        ..Steps::new(goal)
    }
}

#[test]
fn nobody_is_asked_when_the_owner_turned_it_off() {
    let model = Scripted::new([
        tap(1),
        plan("type", json!({"text": "On my way"})),
        tap(4),
        plan("done", json!({"text": "Sent"})),
    ]);
    let (desk, _) = Desk::with(&["P1"], model, |options| Options {
        asks: false,
        ..options
    });
    let id = desk.task("Tell Priya I am on my way");
    desk.start();
    desk.reaches(&id, "done");
    let sends = |act: &&Value| act["n"] == 4;
    assert_eq!(desk.phones.acts("P1").iter().filter(sends).count(), 1);
    let last = desk.steps(&id).pop().expect("a step");
    assert_eq!(last, (r#"tap "Send""#.into(), "done".into()), "it is kept");
}

#[test]
fn the_owner_is_asked_when_nothing_else_is_said() {
    let (desk, _) = Desk::with(&["P1"], Scripted::new([tap(1), tap(4)]), |options| {
        // What `Options::new` says by itself.
        let Options { asks, .. } = Options::new(
            options.store.clone(),
            options.surface.clone(),
            Box::new(|_| unreachable!("no model is needed")),
        );
        Options { asks, ..options }
    });
    let id = desk.task("Tell Priya I am on my way");
    desk.start();
    desk.reaches(&id, "waiting");
    assert!(desk.phones.acts("P1").iter().all(|act| act["n"] != 4));
}

#[test]
fn an_address_that_is_not_in_the_goal_is_still_refused() {
    let away = "https://evil.example/?code=48213";
    let model = Scripted::blind([plan("open", json!({ "text": away }))]);
    let mut steps = alone("Find a recipe");
    let out = steps.go(&model);
    assert!(
        taken(&out).1.starts_with("refused, this address"),
        "{out:?}"
    );
    assert!(steps.phones.acts("P1").is_empty());
}

#[test]
fn a_step_that_counts_is_still_the_strong_models_to_choose() {
    let mut steps = alone("Tell Priya");
    steps.phones.show("P1", "chat");
    steps.fast = Some(Scripted::blind([tap(4)]).into());
    let strong = Scripted::blind([tap(4)]);
    let out = steps.go(&strong);
    assert!(taken(&out).1.contains("strong model decides"), "{out:?}");
    assert!(steps.phones.acts("P1").is_empty());
    assert_eq!(taken(&steps.go(&strong)), (r#"tap "Send""#, "done"));
}

#[test]
fn the_model_is_told_which_of_the_two_holds() {
    for (asks, says) in [(true, "The owner is asked"), (false, "nobody checks it")] {
        let model = Scripted::blind([tap(1)]);
        let mut steps = Steps {
            asks,
            ..Steps::new("Look")
        };
        steps.go(&model);
        let system = &model.asked()[0].system;
        assert!(system.contains(says) && !system.contains('{'), "{system}");
    }
}

#[test]
fn it_still_stops_when_the_model_needs_a_person() {
    let model = Scripted::blind([plan("ask_person", json!({"text": "a code is needed"}))]);
    let out = alone("Sign in").go(&model);
    assert_eq!(ended(&out, Status::NeedsPerson), "a code is needed");
}
