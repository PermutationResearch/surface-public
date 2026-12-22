mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{plan, Scripted};
use serde_json::json;
use std::sync::Arc;
use steps::{ended, past, taken, Steps};
use surface_agent::{
    resolve::{instant, Plan},
    step::{Out, State, Status},
};

fn known(action: &str, text: &str) -> Option<Plan> {
    Some(Plan {
        action: action.into(),
        text: text.into(),
        ..Plan::default()
    })
}

#[test]
fn plain_commands_are_known_without_a_model_and_nothing_else_is() {
    let android = |goal| instant(goal, "android");
    assert_eq!(android("Go home."), known("home", ""));
    assert_eq!(android("back"), known("back", ""));
    assert_eq!(android("Scroll down"), known("scroll", "down"));
    assert_eq!(
        android("Open Settings"),
        known("open", "com.android.settings")
    );
    assert_eq!(
        instant("Open Settings", "ios"),
        known("open", "com.apple.Preferences")
    );
    assert_eq!(
        instant("open safari", "ios"),
        known("open", "com.apple.mobilesafari")
    );
    assert_eq!(
        android("open com.example.app"),
        known("open", "com.example.app")
    );
    assert_eq!(
        android("Open https://example.com"),
        known("open", "https://example.com")
    );
    for (goal, app) in [
        ("Open WhatsApp.", "WhatsApp"),
        ("open the Google Maps app", "Google Maps"),
        ("Open Paramètres", "Paramètres"),
        ("Open Booking.com", "Booking.com"),
    ] {
        assert_eq!(android(goal), known("open", app), "{goal}");
    }
    assert_eq!(
        instant("Open WhatsApp", "ios"),
        None,
        "iOS opens apps by their bundle id only"
    );
    for goal in [
        "Open my bank and pay Ana",
        "Go home and call mom",
        "open the thing",
        "Open the chat",
        "Open WhatsApp, call Ana",
        "Open the chat with Ana about dinner",
        "Send a message",
    ] {
        assert_eq!(android(goal), None, "{goal}");
    }
}

#[test]
fn an_instant_command_is_made_and_reported_without_asking_the_model() {
    let model = Scripted::new([plan("back", json!({}))]);
    let mut steps = Steps::new("Go home");
    steps.phones.show("P1", "chat");
    let first = steps.go(&model);
    assert_eq!(taken(&first), ("go home", "done"));
    assert_eq!(steps.phones.world().phones["P1"].screen, "home");
    let second = steps.go(&model);
    assert_eq!(ended(&second, Status::Done), "Done: go home.");
    assert_eq!(model.asked().len(), 0);
}

#[test]
fn an_app_the_phone_does_not_know_by_that_name_is_left_to_the_model() {
    let model = Scripted::new([plan("open", json!({"text": "com.other.app"}))]);
    let mut steps = Steps::new("Open Telegram");
    let first = steps.go(&model);
    assert_eq!(
        steps.phones.acts("P1"),
        [json!({"type": "open", "app": "Telegram"})]
    );
    assert_eq!(model.asked().len(), 0);
    steps.past = vec![past(
        taken(&first).0,
        "failed, no app on this phone is named Telegram",
    )];
    let second = steps.go(&model);
    assert_eq!(taken(&second).0, "open com.other.app");
    let prompt = &model.asked()[0].prompt;
    assert!(
        prompt.contains("no app on this phone is named Telegram"),
        "{prompt}"
    );
    // The model's own move going well is not yet the goal: it says when it is.
    steps.past.last_mut().expect("the second step").outcome = Some("done".into());
    steps.go(&model);
    assert_eq!(model.asked().len(), 2);
}

#[test]
fn an_app_that_stops_as_it_starts_is_not_reported_as_opened() {
    let model = Scripted::new([plan("home", json!({}))]);
    let mut steps = Steps::new("");
    let mut open = |goal: &str, lands: &'static str| -> Out {
        steps.phones.show("P1", "home");
        steps.phones.world().on_act = Some(Arc::new(move |_, phone| {
            phone.screen = lands.into();
            Some("opened org.bank".into())
        }));
        (steps.goal, steps.state, steps.past) = (goal.into(), State::default(), vec![]);
        steps.go(&model);
        steps.go(&model)
    };
    let closed = open("Open My Bank", "home");
    let reason = ended(&closed, Status::Failed);
    assert!(reason.contains("did not stay open"), "{reason}");
    ended(&open("Open My Bank", "chat"), Status::Done);
    // What the app then shows is still looked at.
    ended(&open("Open My Bank", "robot"), Status::NeedsPerson);
    assert_eq!(model.asked().len(), 0);
}

#[test]
fn a_password_screen_still_stops_an_instant_command() {
    let model = Scripted::new([plan("back", json!({}))]);
    let mut steps = Steps::new("Go back");
    steps.phones.show("P1", "login");
    ended(&steps.go(&model), Status::NeedsPerson);
    assert_eq!(steps.phones.acts("P1").len(), 0);
}
