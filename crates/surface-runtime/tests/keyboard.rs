//! The keyboard of a phone: what it covers, what makes room for it, and what a
//! touch does while it is up. The behaviour was read from iOS 26.5 and React
//! Native 0.89 in Xcode's Simulator. See rn-host/IOS.md.

use serde_json::{json, Value};
use surface_runtime::{load_app_json, ActionReport, Session};

/// A list with a button and a field, and a bar with a field and a button below
/// it, on a 390 by 844 phone. The keyboard covers the lowest 335.
fn open(list: Value, body: Value, focus: &str) -> Session {
    let field = |name: &str, key: &str| {
        json!({"type": "TextInput", "name": name, "testID": name, "style": {"height": 40},
            "keyboard": {"height": 335, "return_key": key}})
    };
    let button = |name: &str| {
        json!({"type": "Button", "testID": name, "label": name, "style": {"height": 44},
            "on_press": {"go": "next"}})
    };
    let mut scroll = json!({"type": "ScrollView", "testID": "list", "style": {"flex": 1}, "children": [
        button("inside"), field("note", "newline"),
        {"type": "View", "testID": "blank", "style": {"height": 1500}}, button("last")]});
    let mut all = json!({"type": "View", "testID": "body", "style": {"flex": 1}});
    scroll
        .as_object_mut()
        .unwrap()
        .extend(list.as_object().unwrap().clone());
    all.as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    all["children"] = json!([{"type": "View", "testID": "column", "style": {"flex": 1}, "children":
        [button("outside"), scroll, field("message", "done"), button("send")]}]);
    let next = json!({"body": {"type": "Text", "text": "Next"}});
    let app = json!({"name": "t", "entry": "home", "text_inset": 0, "focus": focus,
        "screens": {"home": {"body": all}, "next": next}});
    Session::open(load_app_json(&app.to_string()).unwrap(), "phone").unwrap()
}

fn act(session: &mut Session, action: Value) -> ActionReport {
    session.act_json(&action, true)
}

fn tap(session: &mut Session, id: &str) -> ActionReport {
    act(session, json!({"type": "tap", "query": {"testID": id}}))
}

fn up(session: &Session) -> bool {
    !session.screen()["keyboard"].is_null()
}

fn bottom(session: &Session, id: &str) -> f64 {
    fn find(node: &Value, id: &str) -> Option<f64> {
        if node["testID"] == id {
            return Some(node["frame"]["y"].as_f64()? + node["frame"]["h"].as_f64()?);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|child| find(child, id))
    }
    find(&session.tree_json(), id).expect("on screen")
}

#[test]
fn a_field_brings_the_keyboard_up_and_it_covers_what_is_there() {
    let mut s = open(json!({}), json!({}), "");
    assert!(!up(&s));
    assert!(tap(&mut s, "message").ok);
    assert_eq!(
        s.screen()["keyboard"],
        json!({"y": 509.0, "h": 335.0, "return": "done"})
    );
    // "send" is under it, by name and by place. The field itself is too, and
    // still takes what is typed.
    for action in [
        json!({"type": "tap", "query": {"testID": "send"}}),
        json!({"type": "tap", "x": 200, "y": 820}),
    ] {
        let report = act(&mut s, action);
        assert_eq!(report.code, Some("NOT_ACTIONABLE"));
        assert!(report.detail.contains("keyboard"), "{}", report.detail);
    }
    assert!(act(&mut s, json!({"type": "type", "text": "hello"})).ok);
    assert_eq!(s.fields["message"], "hello");
    assert!(act(&mut s, json!({"type": "return"})).ok);
    assert!(!up(&s));
    assert!(tap(&mut s, "send").ok);
    assert_eq!(s.nav_names(), ["home", "next"]);
}

#[test]
fn the_first_touch_in_a_list_only_hides_the_keyboard() {
    let mut s = open(json!({}), json!({}), "message");
    assert!(up(&s));
    let report = tap(&mut s, "inside");
    assert!(
        report.ok && report.detail.contains("tap again"),
        "{}",
        report.detail
    );
    assert!(!up(&s));
    assert_eq!(s.nav_names(), ["home"]);
    assert!(tap(&mut s, "inside").ok);
    assert_eq!(s.nav_names(), ["home", "next"]);
}

#[test]
fn a_button_outside_the_list_works_at_once() {
    let mut s = open(json!({}), json!({}), "message");
    assert!(tap(&mut s, "outside").ok);
    assert_eq!(s.nav_names(), ["home", "next"]);
}

#[test]
fn a_list_can_let_touches_through() {
    let blank = json!({"type": "tap", "x": 200, "y": 300});
    for (taps, blank_hides) in [("handled", true), ("always", false)] {
        let mut s = open(json!({"keyboard_taps": taps}), json!({}), "message");
        act(&mut s, blank.clone());
        assert_eq!(up(&s), !blank_hides, "{taps}");
        let mut s = open(json!({"keyboard_taps": taps}), json!({}), "message");
        tap(&mut s, "inside");
        assert_eq!(s.nav_names(), ["home", "next"], "{taps}");
    }
}

#[test]
fn the_focus_moves_between_fields_and_return_can_add_a_line() {
    let mut s = open(json!({}), json!({}), "message");
    assert!(tap(&mut s, "note").ok);
    assert_eq!((s.focused.as_str(), up(&s)), ("note", true));
    act(&mut s, json!({"type": "type", "text": "one"}));
    assert!(act(&mut s, json!({"type": "return"})).ok);
    assert_eq!((s.fields["note"].as_str(), up(&s)), ("one\n", true));
}

#[test]
fn dragging_hides_it_only_where_the_list_says_so() {
    let swipe = json!({"type": "swipe", "from": [200, 400], "to": [200, 200]});
    for drag in [true, false] {
        let mut s = open(json!({"drag_hides_keyboard": drag}), json!({}), "message");
        assert!(act(&mut s, swipe.clone()).ok);
        assert_eq!(up(&s), !drag);
        assert!(s.scrolls.values().any(|&y| y > 0.0));
    }
}

#[test]
fn a_view_makes_room_for_it_in_three_ways() {
    for by in ["padding", "height", "position"] {
        let avoid = json!({"avoid_keyboard": {"by": by}});
        let mut s = open(json!({}), avoid.clone(), "");
        assert_eq!(bottom(&s, "send"), 844.0, "{by}");
        tap(&mut s, "message");
        assert_eq!(bottom(&s, "send"), 509.0, "{by}");
        assert!(tap(&mut s, "send").ok, "{by}");
    }
    let s = open(
        json!({}),
        json!({"avoid_keyboard": {"by": "padding", "offset": 20}}),
        "message",
    );
    assert_eq!(bottom(&s, "send"), 489.0);
}

#[test]
fn a_control_under_it_is_scrolled_into_view_first() {
    // The list makes no room, but it has enough below the button to scroll on.
    let mut s = open(
        json!({"keyboard_taps": "always"}),
        json!({"avoid_keyboard": {"by": "padding"}}),
        "message",
    );
    assert!(tap(&mut s, "last").ok);
    assert_eq!(s.nav_names(), ["home", "next"]);
}

#[test]
fn it_survives_a_recording_and_an_app_without_one_is_as_before() {
    let s = open(json!({}), json!({}), "message");
    let again = Session::resume(s.app.clone(), &s.recording()).unwrap();
    assert!(up(&again));
    let mut condo = Session::open(surface_runtime::condo_app(), "phone").unwrap();
    act(&mut condo, json!({"type": "open", "url": "condo://form"}));
    tap(&mut condo, "field-unit");
    assert!(!up(&condo));
    assert_eq!(
        act(&mut condo, json!({"type": "return"})).code,
        Some("NO_FOCUS")
    );
}
