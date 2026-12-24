//! What a tap presses, whatever the model chose it by.
mod common;

use common::plan;
use serde_json::{json, Value};
use surface_agent::{
    resolve::{resolve, Move, On, Plan},
    screen::{hit_at, is_search, Frame, Layer, Line},
    surface::Look,
};

const PAGE: [f64; 4] = [0., 0., 1000., 2000.];

/// A layer as Surface lists it. A button without a label of its own goes by the
/// first text in it.
fn layer(role: &str, name: &str, label: &str, at: [f64; 4]) -> Layer {
    let [x, y, w, h] = at;
    Layer {
        role: role.into(),
        name: name.into(),
        label: label.into(),
        clickable: role != "text",
        password: false,
        frame: Frame { x, y, w, h },
        ..Layer::default()
    }
}

fn button(name: &str, at: [f64; 4]) -> Layer {
    layer("view", name, "", at)
}

fn text(name: &str, at: [f64; 4]) -> Layer {
    layer("text", name, name, at)
}

/// A tap on a layer, chosen by its line and by a place on the picture.
fn taps(layers: &[Layer], chosen: usize) -> [Move; 2] {
    let line = |(i, layer): (usize, &Layer)| Line {
        n: i as i64 + 1,
        role: layer.role.clone(),
        name: layer.name.clone(),
        x: (layer.frame.x + layer.frame.w / 2.0) as i64,
        y: (layer.frame.y + layer.frame.h / 2.0) as i64,
        focused: false,
    };
    let lines: Vec<Line> = layers.iter().enumerate().map(line).collect();
    let look = Look {
        width: PAGE[2],
        height: PAGE[3],
        ..Look::default()
    };
    let on = On {
        lines: &lines,
        look: &look,
        layers,
        goal: "",
        place: &|x, y| Ok((x, y)),
        at: &|x, y| hit_at(layers, x, y),
    };
    let tap = |more: Value| {
        let plan = Plan::read(&plan("tap", more)).expect("a plan");
        resolve(&plan, &on).expect("a tap")
    };
    let line = &lines[chosen];
    [
        tap(json!({"line": line.n})),
        tap(json!({"x": line.x, "y": line.y})),
    ]
}

#[test]
fn a_price_in_a_pay_button_waits_for_the_owner_like_the_button() {
    let pay = [
        button("Pay", [0., 1800., 1000., 150.]),
        text("Pay", [100., 1850., 200., 50.]),
        text("$12.00", [700., 1850., 200., 50.]),
    ];
    for made in taps(&pay, 2) {
        assert!(made.weighty, "{}", made.name);
        assert!(made.name.contains("Pay"), "{}", made.name);
        assert_eq!(made.target.expect("a target").name, "Pay");
    }
}

#[test]
fn a_button_named_by_its_price_waits_for_the_owner_too() {
    for (first, second) in [
        ("$12.00", "Confirm and pay with your card"),
        ("Total $12", "Place your order"),
    ] {
        let pay = [
            button(first, [0., 1800., 1000., 150.]),
            text(first, [100., 1850., 200., 50.]),
            text(second, [600., 1850., 300., 50.]),
        ];
        for made in taps(&pay, 0).into_iter().chain(taps(&pay, 1)) {
            assert!(made.weighty, "{}", made.name);
            assert!(made.name.contains(second), "{}", made.name);
        }
    }
}

#[test]
fn rows_and_pages_that_mention_such_words_do_not_wake_the_owner() {
    let screen = [
        button("whole page", PAGE),
        text("Delete", [0., 1900., 200., 50.]),
        button("Ana", [0., 200., 1000., 150.]),
        text("Ana", [100., 210., 200., 50.]),
        text("Your order has shipped", [100., 280., 600., 50.]),
        button("Buy", [800., 210., 150., 100.]),
        text("Photos", [0., 600., 200., 50.]),
    ];
    for chosen in [2, 3, 6] {
        for made in taps(&screen, chosen) {
            assert!(!made.weighty, "{}", made.name);
        }
    }
    // A word on the page that is itself touched still counts.
    for made in taps(&screen, 1) {
        assert!(made.weighty, "{}", made.name);
    }
}

#[test]
fn only_a_field_to_search_in_takes_enter_unasked() {
    for name in [
        "Search",
        "search_box",
        "Searchbar",
        "Search messages",
        "Type to search",
        "YouTube search",
        "Find a recipe",
        "url_bar",
        "Search or type web address",
        "Address bar",
        "Rechercher",
    ] {
        assert!(is_search(name), "{name}");
    }
    for name in [
        "",
        "Message",
        "Message Findlay",
        "Message Curly",
        "Message Find My Dog",
        "Message Search Team",
        "Findlay",
        "Write a comment to find out more",
        "Répondre à Url",
    ] {
        assert!(!is_search(name), "{name}");
    }
}
