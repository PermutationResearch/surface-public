//! Steps that the goal itself agrees to are made without asking the owner.
mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{plan, Scripted};
use serde_json::json;
use steps::{proposed, taken, Steps};
use surface_agent::screen::{is_routine, is_weighty, Layer};

fn shows(texts: &[&str]) -> Vec<Layer> {
    let layer = |text: &&str| Layer {
        role: "text".into(),
        name: (*text).into(),
        label: (*text).into(),
        ..Layer::default()
    };
    texts.iter().map(layer).collect()
}

#[test]
fn what_others_only_see_is_routine_and_the_rest_is_not() {
    let feed = shows(&["Feed", "Ana Roy", "The lamp costs $40"]);
    for name in [
        "Follow",
        "Like",
        "1,204 likes, like",
        "Post",
        "Reply",
        "Comment",
        "Share",
        "Repost",
        "Suivre",
        "Publier",
        "Répondre",
        "J'aime",
    ] {
        assert!(is_routine(name, &feed), "{name}");
    }
    for name in [
        "Pay",
        "Buy now",
        "Delete post",
        "Block",
        "Report",
        "Accept",
        "Log out",
        "Sign up",
        "Install",
        "Place order",
        "Confirm",
        "Share location",
        "Send code",
        "Send money",
        "Post and pay",
        "Join free trial",
        "Supprimer",
        "Acheter",
        "Continue",
        "",
    ] {
        assert!(!is_routine(name, &feed), "{name}");
        assert!(is_weighty(name) || !name.contains("Pay"), "{name}");
    }
}

#[test]
fn a_send_on_a_screen_about_money_is_not_routine() {
    for name in ["Send", "Envoyer", "Subscribe", "S'abonner", "Join"] {
        assert!(
            is_routine(name, &shows(&["Priya", "See you at four"])),
            "{name}"
        );
        for text in ["$", "12,00 €", "0.5 ETH", "Wallet", "Solde", "7-day trial"] {
            assert!(
                !is_routine(name, &shows(&["Priya", text])),
                "{name}, {text}"
            );
        }
    }
}

fn at(screen: &str, ask_every: bool) -> Steps {
    let mut steps = Steps::new("Tell Priya I am on my way");
    steps.phones.show("P1", screen);
    steps.ask_every = ask_every;
    steps
}

/// The model says that it counts, as it should.
fn send() -> Scripted {
    Scripted::blind([plan("tap", json!({"line": 4, "weighty": true}))])
}

#[test]
fn a_message_is_sent_without_asking_and_the_history_says_to_whom() {
    let (mut steps, model) = (at("chat", false), send());
    let out = steps.go(&model);
    let (text, outcome) = taken(&out);
    assert!(
        text.starts_with(r#"tap "Send", "#) && text.contains("Priya"),
        "{text}"
    );
    assert_eq!(outcome, "done");
    assert_eq!(steps.phones.world().phones["P1"].screen, "sent");
    // What other tasks learn from it names nobody.
    assert_eq!(steps.state.route[0].name, r#"tap "Send""#);
    assert!(model.asked()[0].system.contains("is not asked again"));
}

#[test]
fn the_owner_is_still_asked_when_set_so_or_when_money_is_near() {
    for (screen, ask_every) in [("chat", true), ("stranger", false)] {
        let (mut steps, model) = (at(screen, ask_every), send());
        assert_eq!(proposed(&steps.go(&model))["name"], r#"tap "Send""#);
        assert!(steps.phones.acts("P1").is_empty(), "nothing was touched");
        let told = model.asked()[0].system.contains("asked before such a step");
        assert_eq!(told, ask_every);
    }
}

#[test]
fn a_button_that_does_not_say_so_still_waits_when_the_model_calls_it_weighty() {
    let mut steps = at("chat", false);
    let model = Scripted::blind([plan("tap", json!({"line": 5, "weighty": true}))]);
    assert_eq!(proposed(&steps.go(&model))["name"], r#"tap "Attach""#);
}
