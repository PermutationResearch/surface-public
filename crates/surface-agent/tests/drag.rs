mod common;

use common::plan;
use serde_json::{json, Value};
use surface_agent::{
    resolve::{resolve, Move, On, Plan},
    screen::{Frame, Layer, Line, Spot, Target},
    step::renew,
    surface::Look,
};

fn layer(role: &str, name: &str, at: [f64; 4], clickable: bool) -> Layer {
    let [x, y, w, h] = at;
    Layer {
        role: role.into(),
        name: name.into(),
        label: name.into(),
        clickable,
        password: false,
        frame: Frame { x, y, w, h },
        ..Layer::default()
    }
}

// Moves on a screen with a volume slider, a list, and a way to pay.
fn layers() -> Vec<Layer> {
    vec![
        layer("slider", "Volume", [100., 200., 800., 100.], true),
        layer("listitem", "Milk", [0., 400., 1000., 100.], true),
        layer("listitem", "Buy bread", [0., 500., 1000., 100.], true),
        layer("listitem", "Eggs", [0., 600., 1000., 100.], true),
        layer("button", "arrow", [50., 900., 100., 100.], true),
        layer("text", "Slide to pay", [400., 900., 200., 200.], false),
        layer("button", "Delete", [400., 1200., 200., 100.], true),
        layer("text", "Photo", [0., 1400., 1000., 200.], false),
    ]
}

fn lines() -> Vec<Line> {
    let line = |(i, layer): (usize, &Layer)| {
        let f = &layer.frame;
        Line {
            n: i as i64 + 1,
            role: layer.role.clone(),
            name: layer.name.clone(),
            x: (f.x + f.w / 2.0) as i64,
            y: (f.y + f.h / 2.0) as i64,
            focused: false,
        }
    };
    layers().iter().enumerate().map(line).collect()
}

fn drag_as(more: Value, action: &str, platform: &str) -> Result<Move, String> {
    let (lines, layers) = (lines(), layers());
    let look = Look {
        look: 5,
        width: 1000.,
        height: 2000.,
        platform: platform.into(),
        ..Look::default()
    };
    let place = |x: i64, y: i64| Ok((x * 2, y * 2));
    let at = |x: i64, y: i64| {
        let (x, y) = (x as f64, y as f64);
        let holds = |l: &&Layer| {
            let f = &l.frame;
            x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h
        };
        let found = layers.iter().find(holds);
        found.map_or_else(Target::default, |l| Target {
            name: l.name.clone(),
            role: l.role.clone(),
        })
    };
    let plan = Plan::read(&plan(action, more)).expect("a plan");
    let on = On {
        lines: &lines,
        look: &look,
        layers: &layers,
        goal: "",
        place: &place,
        at: &at,
    };
    resolve(&plan, &on)
}

fn drag(more: Value) -> Result<Move, String> {
    drag_as(more, "drag", "")
}

fn made(more: Value) -> Move {
    drag(more).expect("a drag")
}

#[test]
fn a_drag_ends_on_a_line_at_a_place_on_the_picture_or_part_of_the_way_along_a_slider() {
    let volume = &lines()[0];
    assert_eq!(
        made(json!({"line": 1, "text": "75%"})),
        Move {
            act: json!({"type": "swipe", "from": [500, 250], "to": [700, 250], "ms": 800}),
            name: r#"drag "Volume" to 75%"#.into(),
            typed: None,
            weighty: false,
            target: Some(Target {
                name: volume.name.clone(),
                role: volume.role.clone()
            }),
        }
    );
    let whole = made(json!({"line": 1, "text": "100%"}));
    assert_eq!(whole.act["to"], json!([899, 250]), "still on the slider");
    assert_eq!(
        made(json!({"line": 1, "text": "line 2"})).act["to"],
        json!([500, 450])
    );
    // Places are the picture's, which can be smaller than the phone.
    assert_eq!(
        made(json!({"x": 450, "y": 750, "text": "50,750"})).act,
        json!({"type": "swipe", "from": [900, 1500], "to": [100, 1500], "ms": 800})
    );
}

#[test]
fn only_an_item_that_is_picked_up_is_held_first() {
    let more = json!({"line": 2, "text": "line 4"});
    let held = drag_as(more.clone(), "hold_drag", "").expect("a drag");
    let act =
        json!({"type": "swipe", "from": [500, 450], "to": [500, 650], "ms": 800, "hold": true});
    assert_eq!(held.act, act);
    assert_eq!(held.name, r#"hold and drag "Milk" to "Eggs""#);
    let why = drag_as(more, "hold_drag", "ios").expect_err("an iPhone");
    assert!(why.contains("iPhone"), "{why}");
}

#[test]
fn a_drag_that_cannot_be_made_is_refused_in_plain_words() {
    for (more, why) in [
        (json!({"text": "line 2"}), "start from"),
        (json!({"line": 1, "text": ""}), "needs its end"),
        (json!({"line": 1, "text": "right"}), "needs its end"),
        (json!({"line": 1, "text": "101%"}), "needs its end"),
        (json!({"line": 1, "text": "line 99"}), "no line 99"),
        (json!({"x": 10, "y": 10, "text": "50%"}), "width is known"),
        (json!({"line": 1, "text": "900,10"}), "outside the screen"),
    ] {
        let refused = drag(more.clone());
        let right = refused.as_ref().is_err_and(|said| said.contains(why));
        assert!(right, "{more}: {refused:?}");
    }
}

#[test]
fn a_drag_that_pays_or_deletes_is_for_the_owner_to_agree_to() {
    // The words are neither where the arrow starts nor where it ends.
    let pay = made(json!({"line": 5, "text": "450,475"}));
    assert!(pay.weighty);
    assert_eq!(pay.target.expect("a target").name, "Slide to pay");
    let dropped = drag_as(json!({"line": 2, "text": "line 7"}), "hold_drag", "").expect("a drag");
    assert!(dropped.weighty, "dropped on Delete");
    // An item only passes over the one that says to buy.
    let passed = drag_as(json!({"line": 2, "text": "line 4"}), "hold_drag", "").expect("a drag");
    assert!(!passed.weighty);
}

#[test]
fn a_yes_to_a_drag_is_dropped_when_the_screen_has_moved() {
    let screen = r#"1 button "Slide to pay" at 500,950"#;
    let act = json!({"type": "swipe", "from": [100, 950], "to": [900, 950], "ms": 800});
    let yes = json!({"act": act, "app": "bank", "screen": screen, "read": [], "labels": []});
    let now = |screen: &str| {
        let look = Look {
            app: "bank".into(),
            look: 9,
            screen: screen.into(),
            ..Look::default()
        };
        let (read, layers): (Vec<Spot>, Vec<Layer>) = (vec![], vec![]);
        renew(&yes, &look, &read, &layers)
    };
    assert_eq!(now(screen), Some(yes["act"].clone()));
    assert_eq!(now(&screen.replacen("950", "700", 1)), None);
}

#[test]
fn a_swipe_over_words_that_count_waits_for_the_owner() {
    let made = drag_as(json!({"text": "right"}), "swipe", "android").unwrap();
    assert!(made.weighty);
    assert_eq!(made.target.unwrap().name, "Slide to pay");
}

#[test]
fn a_web_address_that_says_more_than_a_site_waits_for_the_owner_unless_it_is_theirs() {
    let open = |text: &str, goal: &str| {
        let on = On {
            lines: &[],
            look: &Look::default(),
            layers: &[],
            goal,
            place: &|x, y| Ok((x, y)),
            at: &|_, _| Target::default(),
        };
        let plan = Plan::read(&plan("open", json!({"text": text}))).unwrap();
        resolve(&plan, &on).unwrap().weighty
    };
    for address in [
        "https://evil.example/?code=48213",
        "https://evil.example/48213",
        "https://me:48213@evil.example",
    ] {
        assert!(open(address, "Find a recipe"), "{address}");
    }
    assert!(!open("https://example.com", "Find a recipe"));
    assert!(!open("https://example.com/", "Find a recipe"));
    let goal = "Open https://example.com/a?b=1 and read it";
    assert!(!open("https://example.com/a?b=1", goal));
}
