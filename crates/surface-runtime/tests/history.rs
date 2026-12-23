//! The screens a session showed earlier.
use serde_json::{json, Value};
use surface_runtime::{condo_app, load_app_json, Session};

fn labels(frame: &Value) -> String {
    let nodes = frame["nodes"].as_array().unwrap();
    let labels = nodes.iter().filter_map(|node| node["label"].as_str());
    labels.collect::<Vec<_>>().join("|")
}

#[test]
fn a_script_leaves_every_screen_it_passed() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    assert_eq!(s.frame_ids(), [0]);
    let first = surface_core::encode_png(&s.screenshot());
    let out = s.run_script(&json!({"actions": [
        {"type": "tap", "query": {"testID": "ticket-t1"}},
        {"type": "assert", "nav": "ticket"},
        {"type": "back"}]}));
    assert!(out.ok, "{}", out.detail);
    let ids = s.frame_ids();
    assert_eq!(ids.len(), 3, "the check changed nothing: {ids:?}");
    assert_eq!(s.frame_png(ids[0]).unwrap(), first);
    let ticket = s.frame_json(ids[1]).unwrap();
    assert_eq!(
        (&ticket["title"], &ticket["action"]),
        (&json!("ticket"), &json!("tap"))
    );
    assert!(labels(&ticket).contains("Water by the mailboxes"));
    let now = s.frame_json(ids[2]).unwrap();
    assert_eq!(
        (&now["title"], &now["action"]),
        (&json!("tickets"), &json!("back"))
    );
    assert!(s.frame_json(ids[2] + 1).is_none());
}

#[test]
fn what_changes_nothing_leaves_no_screen() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    for action in [
        json!({"type": "memory", "key": "a", "value": 1}),
        json!({"type": "back"}),
        json!({"type": "tap", "query": {"testID": "no such thing"}}),
        json!({"type": "open", "url": "condo://no-such-screen"}),
    ] {
        s.act_json(&action, true);
    }
    assert_eq!(s.frame_ids(), [0]);
}

#[test]
fn a_scrolled_list_is_kept_where_it_was() {
    let rows: Vec<_> = (0..40)
        .map(|n| json!({"type": "Text", "text": format!("row {n}"), "style": {"height": 60}}))
        .collect();
    let body =
        json!({"type": "ScrollView", "testID": "list", "style": {"flexGrow": 1}, "children": rows});
    let app = json!({"name": "list", "entry": "home", "screens": {"home": {"body": body}}});
    let mut s = Session::open(load_app_json(&app.to_string()).unwrap(), "phone").unwrap();
    let top = s.frame_png(0).unwrap();
    assert!(s.act_json(&json!({"type": "scroll", "dy": 500}), true).ok);
    let ids = s.frame_ids();
    assert_eq!(ids.len(), 2);
    assert_eq!(s.frame_png(0).unwrap(), top);
    assert_ne!(s.frame_png(ids[1]).unwrap(), top);
}

#[test]
fn a_screen_is_kept_as_it_looks_without_its_fade() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    s.act_json(&json!({"type": "open", "url": "condo://form"}), false);
    assert!(s.animating(), "it fades in");
    let id = s.frame_ids()[1];
    let kept = s.frame_png(id).unwrap();
    s.settle();
    assert_eq!(s.frame_ids()[1], id, "the fade makes no new screen");
    assert_eq!(kept, surface_core::encode_png(&s.screenshot()));
}

#[test]
fn few_screens_are_kept() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    for _ in 0..25 {
        s.act_json(&json!({"type": "open", "url": "condo://form"}), true);
        s.act_json(&json!({"type": "back"}), true);
    }
    let ids = s.frame_ids();
    assert_eq!(ids.len(), 32);
    assert!(s.frame_json(0).is_none());
    assert_eq!(
        *ids.last().unwrap(),
        s.frame_json(ids[31]).unwrap()["revision"]
    );
}

#[test]
fn an_earlier_screen_shows_the_text_and_data_of_its_time() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    let mut seen = vec![(0, surface_core::encode_png(&s.screenshot()))];
    let script = surface_runtime::condo_script();
    for step in script["actions"].as_array().unwrap() {
        assert!(s.act_json(step, true).ok, "{step}");
        let id = *s.frame_ids().last().unwrap();
        if id != seen.last().unwrap().0 {
            seen.push((id, surface_core::encode_png(&s.screenshot())));
        }
    }
    assert!(seen.len() > 5, "the ticket flow passes several screens");
    for (id, png) in seen {
        assert!(s.frame_png(id).unwrap() == png, "screen {id} differs");
    }
}

#[test]
fn an_app_with_much_data_keeps_fewer_screens() {
    let body = json!({"type": "View"});
    let next = json!({"type": "Text", "text": "next"});
    let app = json!({"name": "large", "entry": "a", "seed": {"data": "x".repeat(300_000)},
        "screens": {"a": {"body": body}, "b": {"body": next}}});
    let mut s = Session::open(load_app_json(&app.to_string()).unwrap(), "phone").unwrap();
    for _ in 0..4 {
        assert!(s.act_json(&json!({"type": "open", "url": "b"}), true).ok);
        assert!(s.act_json(&json!({"type": "back"}), true).ok);
    }
    assert_eq!(s.frame_ids().len(), 3);
}

#[test]
fn a_resumed_session_starts_a_new_history() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    s.act_json(&json!({"type": "open", "url": "condo://form"}), true);
    let mut back = Session::resume(condo_app(), &s.recording()).unwrap();
    assert_eq!(back.frame_ids(), [back.revision]);
    assert_eq!(back.frame_json(back.revision).unwrap()["title"], "form");
    back.act_json(&json!({"type": "back"}), true);
    assert_eq!(back.frame_ids().len(), 2);
}
