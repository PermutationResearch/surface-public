use regex::Regex;
use serde_json::{json, Value};
use surface_agent::{
    screen::{Layer, Spot},
    step::renew,
    surface::Look,
};

struct Now {
    look: Look,
    read: Vec<Spot>,
    layers: Vec<Layer>,
}

fn see(screen: &str) -> Now {
    let look = Look {
        app: "bank".into(),
        look: 9,
        screen: screen.into(),
        ..Look::default()
    };
    Now {
        look,
        read: vec![],
        layers: vec![],
    }
}

fn reading(mut now: Now, texts: &[&str]) -> Now {
    let spot = |text: &&str| Spot {
        text: text.to_string(),
        at: None,
    };
    now.read = texts.iter().map(spot).collect();
    now
}

fn labelled(mut now: Now, labels: &[&str]) -> Now {
    let layer = |label: &&str| Layer {
        label: (*label).into(),
        ..Layer::default()
    };
    now.layers = labels.iter().map(layer).collect();
    now
}

fn holds(yes: &Value, now: Now) -> Option<Value> {
    renew(yes, &now.look, &now.read, &now.layers)
}

const PAY: &str = "1 text \"Total $10\" at 540,50\n2 checkbox \"Every month\" at 540,150\n3 button \"Pay now\" at 540,250";

fn agreed() -> Value {
    json!({
        "act": {"type": "tap", "n": 3, "look": 1}, "app": "bank",
        "target": {"role": "button", "name": "Pay now"}, "screen": PAY, "read": [], "labels": [],
    })
}

#[test]
fn a_yes_holds_while_the_screen_says_the_same() {
    assert_eq!(
        holds(&agreed(), see(PAY)),
        Some(json!({"type": "tap", "n": 3, "look": 9}))
    );
    let places = Regex::new(",([0-9]+)").expect("a pattern");
    let moved = places.replace_all(PAY, ",9${1}");
    assert!(
        holds(&agreed(), see(&moved)).is_some(),
        "moved, as when the keyboard closes"
    );
}

#[test]
fn a_yes_is_dropped_when_anything_the_owner_read_is_different() {
    for (from, to) in [
        ("$10", "$1000"),
        (
            r#""Every month" at 540,150"#,
            r#""Every month" at 540,150 on"#,
        ),
        ("2 checkbox", "2 text \"To Mallory\" at 1,1\n4 checkbox"),
    ] {
        assert_eq!(
            holds(&agreed(), see(&PAY.replacen(from, to, 1))),
            None,
            "{to}"
        );
    }
    let mut shop = see(PAY);
    shop.look.app = "shop".into();
    assert_eq!(holds(&agreed(), shop), None);
}

#[test]
fn so_is_a_yes_when_the_change_is_in_text_that_the_short_lines_leave_out() {
    // A line is cut at 48 characters, and a field's line does not say what it holds.
    let mut yes = agreed();
    yes["labels"] = json!(["Message", "See you at four"]);
    assert!(holds(&yes, labelled(see(PAY), &["Message", "See you at four"])).is_some());
    assert_eq!(
        holds(&yes, labelled(see(PAY), &["Message", "Send me the money"])),
        None
    );
}

#[test]
fn so_is_a_yes_for_a_place_on_a_picture_whose_text_is_different() {
    let mut yes = agreed();
    yes["act"] = json!({"type": "tap", "x": 5, "y": 5});
    yes["screen"] = "".into();
    yes["read"] = json!(["Total $10", "Pay"]);
    assert!(holds(&yes, reading(see(""), &["Total $10", "Pay"])).is_some());
    let clock = |time| reading(see(""), &[time, "Total $10", "Pay"]);
    let mut timed = yes.clone();
    timed["read"] = json!(["10:41", "Total $10", "Pay"]);
    assert!(
        holds(&timed, clock("10:42")).is_some(),
        "the phone's clock went on"
    );
    assert_eq!(holds(&yes, reading(see(""), &["Total $1000", "Pay"])), None);
}
