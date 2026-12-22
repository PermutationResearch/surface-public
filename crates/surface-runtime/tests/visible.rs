//! What a check may count as seen: only what a person looking at the screen sees.

use serde_json::{json, Value};
use surface_runtime::{load_app_json, ActionReport, Session};

fn open(children: Value) -> Session {
    let next = json!({"body": {"type": "Text", "text": "Next"}});
    let app = json!({"name": "t", "entry": "home", "screens": {"next": next, "home": {"body":
        {"type": "View", "style": {"flex": 1}, "children": children}}}});
    Session::open(load_app_json(&app.to_string()).unwrap(), "phone").unwrap()
}

fn act(session: &mut Session, action: Value) -> ActionReport {
    session.act_json(&action, true)
}

/// Whether an assertion, a wait and the tree say that `text` is seen. They have
/// to agree.
fn seen(session: &mut Session, text: &str) -> bool {
    fn find(node: &Value, text: &str) -> Option<bool> {
        if node["label"] == text {
            return node["visible"].as_bool();
        }
        let children = node["children"].as_array()?;
        children.iter().find_map(|child| find(child, text))
    }
    let query = json!({"label": text});
    let in_tree = find(&session.tree_json(), text).expect("in the tree");
    let asserted = act(session, json!({"type": "assert", "query": query})).ok;
    let waited = act(
        session,
        json!({"type": "wait", "until": "visible", "query": query, "max_frames": 1}),
    );
    assert_eq!([asserted, waited.ok], [in_tree; 2], "{text}");
    in_tree
}

#[test]
fn what_is_fully_faded_is_not_seen() {
    let mut s = open(json!([
        {"type": "Text", "text": "Plain"},
        {"type": "Text", "text": "Faint", "style": {"opacity": 0.2}},
        {"type": "Text", "text": "Saved", "style": {"opacity": 0}},
        {"type": "View", "style": {"opacity": 0}, "children":
            [{"type": "View", "children": [{"type": "Text", "text": "Within"}]}]}]));
    let found = ["Plain", "Faint", "Saved", "Within"].map(|text| seen(&mut s, text));
    assert_eq!(found, [true, true, false, false]);
}

#[test]
fn text_in_a_see_through_colour_is_not_seen() {
    let mut s = open(json!([
        {"type": "Text", "text": "Ghost", "style": {"color": "#00000000", "backgroundColor": "#ff0000"}},
        {"type": "Text", "text": "Ink", "style": {"color": "#000000"}}]));
    assert!(!seen(&mut s, "Ghost"));
    assert!(seen(&mut s, "Ink"));
}

#[test]
fn a_faded_button_cannot_be_tapped_by_name() {
    let mut s = open(json!([{"type": "Button", "testID": "go", "label": "Go",
        "style": {"opacity": 0, "height": 44}, "on_press": {"go": "next"}}]));
    let report = act(&mut s, json!({"type": "tap", "query": {"testID": "go"}}));
    assert_eq!(report.code, Some("NOT_VISIBLE"));
}

#[test]
fn a_button_takes_a_tap_on_its_faded_label() {
    let mut s = open(
        json!([{"type": "Button", "testID": "go", "style": {"height": 60},
        "on_press": {"go": "next"}, "children":
            [{"type": "Text", "text": "Go", "style": {"opacity": 0, "height": 60}}]}]),
    );
    let report = act(&mut s, json!({"type": "tap", "x": 20, "y": 30}));
    assert!(report.ok, "{}", report.detail);
    assert!(seen(&mut s, "Next"));
}

#[test]
fn what_the_keyboard_covers_is_not_seen() {
    let mut s = open(json!([
        {"type": "TextInput", "name": "note", "testID": "note", "style": {"height": 40},
            "keyboard": {"height": 335, "return_key": "done"}},
        {"type": "Text", "text": "Above"},
        {"type": "View", "style": {"flex": 1}},
        {"type": "Text", "text": "Below", "style": {"height": 40}}]));
    assert!(seen(&mut s, "Below"));
    assert!(act(&mut s, json!({"type": "tap", "query": {"testID": "note"}})).ok);
    let found = ["Above", "Below", "Keyboard"].map(|text| seen(&mut s, text));
    assert_eq!(found, [true, false, true]);
}
