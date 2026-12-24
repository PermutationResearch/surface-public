//! What no line names is told in words, and a small model finds it.
mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{no_stop, plan, png, screen, serve, Scripted};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use steps::{proposed, taken, Steps};
use surface_agent::{
    sight::{make_finder, Finder},
    surface::Picture,
    Fail,
};

type Sought = Arc<Mutex<Vec<String>>>;

fn finding(place: Place) -> (Finder, Sought) {
    let sought = Sought::default();
    let seen = Arc::clone(&sought);
    let finder: Finder = Box::new(move |_, _, what| {
        seen.lock().unwrap().push(what.into());
        place.clone()
    });
    (finder, sought)
}

/// A phone with a game that lists nothing.
fn game(place: Place) -> (Steps, Sought) {
    let mut steps = Steps::new("Like the first photo");
    let blank = screen("org.game", &[], &[]);
    steps.phones.world().screens.insert("home".into(), blank);
    let (finder, sought) = finding(place);
    steps.finder = Some(finder);
    (steps, sought)
}

fn tap(what: &str) -> Value {
    plan("tap", json!({"text": what}))
}

#[test]
fn a_thing_told_in_words_is_found_once_and_tapped() {
    let (mut steps, sought) = game(Ok(Some((95, 1430))));
    let model = Scripted::blind([tap("the heart button")]);
    let out = steps.go(&model);
    assert_eq!(
        taken(&out),
        (r#"tap "the heart button" at 95,1430"#, "done")
    );
    let act = json!({"type": "tap", "x": 95, "y": 1430});
    assert_eq!(steps.phones.acts("P1"), [act]);
    assert_eq!(*sought.lock().unwrap(), ["the heart button"]);
    assert!(model.asked()[0]
        .prompt
        .contains("find things on the picture"));
}

#[test]
fn a_model_that_sees_can_use_it_and_its_place_is_not_scaled() {
    let (mut steps, _) = game(Ok(Some((95, 1430))));
    steps.go(&Scripted::new([tap("the heart button")]));
    let act = json!({"type": "tap", "x": 95, "y": 1430});
    assert_eq!(steps.phones.acts("P1"), [act]);
}

#[test]
fn what_is_not_found_is_not_tapped() {
    for (place, why) in [
        (Ok(None), "was not found on the picture"),
        (Err(Fail::service("down")), "down"),
    ] {
        let (mut steps, _) = game(place);
        let out = steps.go(&Scripted::blind([tap("the heart button")]));
        let (_, outcome) = taken(&out);
        assert!(
            outcome.starts_with("refused, ") && outcome.contains(why),
            "{outcome}"
        );
        assert_eq!(steps.phones.acts("P1").len(), 0);
    }
}

#[test]
fn words_that_say_pay_wait_for_the_owner_though_nothing_on_the_screen_says_so() {
    let (mut steps, _) = game(Ok(Some((540, 2040))));
    steps.ask_every = false;
    let out = steps.go(&Scripted::blind([tap("the Pay now button")]));
    assert_eq!(
        proposed(&out)["name"],
        r#"tap "the Pay now button" at 540,2040"#
    );
    assert_eq!(steps.phones.acts("P1").len(), 0);
}

#[test]
fn without_a_finder_words_alone_are_no_place() {
    let (mut steps, _) = game(Ok(None));
    steps.finder = None;
    let model = Scripted::blind([tap("the heart button")]);
    let out = steps.go(&model);
    assert!(taken(&out).1.contains("a tap needs a line"));
    assert!(!model.asked()[0]
        .prompt
        .contains("find things on the picture"));
}

#[test]
fn a_line_is_tapped_by_its_number_whatever_the_words() {
    let (mut steps, sought) = game(Ok(Some((1, 1))));
    let list = screen(
        "org.shop",
        &[
            ("button", "Bags"),
            ("button", "Shoes"),
            ("button", "Hats"),
            ("button", "Belts"),
        ],
        &[],
    );
    steps.phones.world().screens.insert("home".into(), list);
    let out = steps.go(&Scripted::blind([plan(
        "tap",
        json!({"line": 1, "text": "the bags"}),
    )]));
    assert_eq!(taken(&out).1, "done");
    assert_eq!(sought.lock().unwrap().len(), 0);
}

#[test]
fn a_screen_that_changed_while_it_was_searched_is_not_tapped() {
    let (mut steps, _) = game(Ok(None));
    let lines = [
        ("button", "Bags"),
        ("button", "Shoes"),
        ("button", "Hats"),
        ("button", "Belts"),
    ];
    for name in ["home", "next"] {
        let shown = screen(
            if name == "home" {
                "org.shop"
            } else {
                "org.other"
            },
            &lines,
            &[],
        );
        steps.phones.world().screens.insert(name.into(), shown);
    }
    let world = steps.phones.shared();
    let finder: Finder = Box::new(move |_, _, _| {
        let mut world = world.lock().unwrap();
        world.phones.get_mut("P1").expect("the phone").screen = "next".into();
        Ok(Some((95, 1430)))
    });
    steps.finder = Some(finder);
    let out = steps.go(&Scripted::blind([tap("the heart button")]));
    assert!(taken(&out).1.contains("the screen changed"), "{out:?}");
    assert_eq!(steps.phones.acts("P1").len(), 0);
}

type Place = Result<Option<(i64, i64)>, Fail>;

/// The place, what was asked, and the key it came with.
fn asked(answers: Value) -> (Place, Value, Option<String>) {
    let heard = Arc::new(Mutex::new((Value::Null, None)));
    let kept = Arc::clone(&heard);
    let url = serve(move |asked| {
        let line = |line: &str| line.strip_prefix("Authorization: ").map(str::to_owned);
        let key = asked.head.lines().find_map(line);
        *kept.lock().unwrap() = (asked.body, key);
        let reply = json!({"answers": answers}).to_string();
        (200, "application/json", reply.into_bytes())
    });
    let settings = json!({"model": "d1", "url": url, "keyEnv": "K"});
    let env = |name: &str| (name == "K").then(|| "secret".to_owned());
    let finder = make_finder(serde_json::from_value(settings).unwrap(), &env).expect("a finder");
    let picture = Picture::read(png(1000, 2000)).expect("a picture");
    let place = finder(&picture, &no_stop(), "the red heart");
    let (body, key) = heard.lock().unwrap().clone();
    (place, body, key)
}

#[test]
fn a_box_becomes_the_place_of_its_middle() {
    let bounds = json!({"left": 0.1, "right": 0.3, "top": 0.5, "bottom": 0.6});
    let (place, body, key) =
        asked(json!({"there": {"noul": 0.9}, "where": {"box": bounds.clone()}}));
    assert_eq!(place.unwrap(), Some((200, 1100)));
    assert_eq!(key.as_deref(), Some("Bearer secret"));
    assert_eq!(body["model"], "d1");
    let question = body["questions"]["where"]["instructions"].as_str().unwrap();
    assert!(question.contains("the red heart"), "{question}");
    // Not there, refused, or outside the picture.
    for answers in [
        json!({"there": {"noul": 0.1}, "where": {"box": bounds}}),
        json!({"there": {"noul": 0.9}, "where": {"type": "refusal"}}),
        json!({"there": {"noul": 0.9}, "where": {"box": {"left": 0.1, "right": 3, "top": 0.5, "bottom": 0.6}}}),
    ] {
        assert_eq!(asked(answers).0.unwrap(), None);
    }
}

#[test]
fn a_finder_without_its_key_or_address_is_refused() {
    let make =
        |settings: Value| make_finder(serde_json::from_value(settings).unwrap(), &|_| None).err();
    let key = make(json!({"model": "d1", "url": "http://127.0.0.1:1", "keyEnv": "K"}));
    assert_eq!(key.as_deref(), Some("K is not set"));
    assert!(make(json!({"model": "d1", "url": "d1"})).is_some());
}
