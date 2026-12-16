use serde_json::{json, Value};
use surface_runtime::{condo_app, condo_script, load_app_json, report_json, Session};

fn sample(body: Value) -> Result<Session, String> {
    let app=load_app_json(&json!({"name":"test","entry":"home","screens":{"home":{"body":body},"next":{"body":{"type":"View"}}}}).to_string())?;
    Session::open(app, "phone")
}

#[test]
fn malformed_script_does_not_succeed() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    for script in [
        json!({}),
        json!({"actions":[]}),
        json!({"actions":"wrong"}),
        json!({"actions":[{"type":"tap","query":{}}]}),
    ] {
        assert!(!s.run_script(&script).ok, "{script}");
    }
}

#[test]
fn clipped_control_is_not_a_visible_assertion_or_a_tap() {
    let mut s=sample(json!({"type":"View","style":{"height":100},"children":[{"type":"View","style":{"height":110}},{"type":"Button","testID":"hidden","onPress":{"go":"next"}}]})).unwrap();
    for kind in ["assert", "tap"] {
        let r = s.act_json(&json!({"type":kind,"query":{"testID":"hidden"}}), true);
        assert!(!r.ok, "{kind} passed for hidden control");
    }
    assert_eq!(s.nav_names(), ["home"]);
}

#[test]
fn child_hit_activates_parent_control() {
    let mut s=sample(json!({"type":"Pressable","testID":"press","onPress":{"go":"next"},"children":[{"type":"Text","text":"Go"}]})).unwrap();
    let r = s.act_json(&json!({"type":"tap","x":5,"y":5}), true);
    assert!(r.ok, "{}", r.detail);
    assert_eq!(r.nav, ["home", "next"]);
}

#[test]
fn ambiguous_selector_does_not_navigate() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    let r = s.act_json(&json!({"type":"tap","query":{"role":"button"}}), true);
    assert!(!r.ok);
    assert_eq!(report_json(&r)["code"], "AMBIGUOUS_TARGET");
}

#[test]
fn focus_does_not_outlive_screen() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    assert!(s.run_script(&json!({"actions":[{"type":"open","url":"form"},{"type":"type","query":{"testID":"field-unit"},"text":"1"},{"type":"back"}]})).ok);
    assert!(!s.act_json(&json!({"type":"type","text":"2"}), true).ok);
    assert_eq!(s.recording()["fields"]["unit"], "1");
}

#[test]
fn recording_round_trips_device_actions_and_focus() {
    let mut s = Session::open(condo_app(), "phone120").unwrap();
    assert!(s.run_script(&json!({"actions":[{"type":"open","url":"form"},{"type":"type","query":{"testID":"field-unit"},"text":"1"}]})).ok);
    let restored = Session::resume(condo_app(), &s.recording()).unwrap();
    assert_eq!(restored.screen()["device"]["hz"], 120);
    assert_eq!(restored.recording(), s.recording());
    assert_eq!(restored.screen()["focused"], "unit");
}

#[test]
fn assertion_success_mentions_the_message_once() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    let r = s.run_script(&condo_script());
    assert!(r.ok, "{}", r.detail);
    assert_eq!(r.detail.matches("Hello desk").count(), 1);
}

#[test]
fn wait_respects_frame_deadline() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    assert!(s.act_json(&json!({"type":"open","url":"form"}), false).ok);
    let timeout = s.act_json(&json!({"type":"wait","until":"idle","max_frames":1}), true);
    assert!(!timeout.ok);
    assert_eq!(report_json(&timeout)["code"], "WAIT_TIMEOUT");
    assert!(s.animating());
    assert!(
        s.act_json(&json!({"type":"wait","until":"idle","max_frames":10}), true)
            .ok
    );
    assert!(!s.animating());
}

#[test]
fn stale_revision_rejects_navigation() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    let r = s.act_json(
        &json!({"type":"tap","query":{"testID":"ticket-t1"},"revision":99}),
        true,
    );
    assert_eq!(report_json(&r)["code"], "STALE_REVISION");
    assert_eq!(s.nav_names(), ["tickets"]);
}

#[test]
fn action_history_is_bounded() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    for i in 0..1200 {
        assert!(
            s.act_json(&json!({"type":"memory","key":"n","value":i}), true)
                .ok
        );
    }
    let saved = s.recording();
    assert!(saved["actions"].as_array().unwrap().len() <= 1024);
    assert_eq!(saved["memory"]["n"], 1199);
}

#[test]
fn repeated_rows_are_bounded() {
    let app=load_app_json(&json!({"name":"test","entry":"home","seed":{"rows":vec![1;100]},"screens":{"home":{"body":{"type":"View","repeatFrom":"rows","children":[{"type":"Text","repeatFrom":"rows"}]}}}}).to_string()).unwrap();
    assert!(Session::open(app, "phone").is_err());
}

#[test]
fn scroll_offset_round_trips_after_clamping() {
    let body = json!({"type":"ScrollView","style":{"height":100},"children":[{"type":"Text","style":{"height":100},"text":"a"},{"type":"Text","style":{"height":100},"text":"b"}]});
    let mut s = sample(body).unwrap();
    assert!(s.act_json(&json!({"type":"scroll","dy":500}), true).ok);
    let restored = Session::resume(s.app.clone(), &s.recording()).unwrap();
    let item = &restored.tree().children[0].children[0].children[1];
    assert_eq!(item.frame.y, 0.0);
    assert!(item.visible);
}

#[test]
fn malformed_action_is_rejected_before_mutation() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    let r=s.run_script(&json!({"actions":[{"type":"open","url":"form"},{"type":"type","query":{"testID":"field-unit"},"text":4}]}));
    assert!(!r.ok);
    assert_eq!(s.nav_names(), ["tickets"]);
}

#[test]
fn failed_navigation_does_not_change_routes() {
    let app = load_app_json(
        &json!({"name":"test","entry":"home","screens":{"home":{"body":{"type":"View"}},"bad":{}}})
            .to_string(),
    )
    .unwrap();
    let mut s = Session::open(app, "phone").unwrap();
    let r = s.act_json(&json!({"type":"open","url":"bad"}), true);
    assert!(!r.ok);
    assert_eq!(s.nav_names(), ["home"]);
}

#[test]
fn passive_tap_never_reports_success() {
    let mut s = sample(json!({"type":"Text","testID":"label","text":"idle"})).unwrap();
    assert!(
        !s.act_json(&json!({"type":"tap","query":{"testID":"label"}}), true)
            .ok
    );
}

#[test]
fn observation_keys_survive_rebuild_and_are_selectable() {
    let mut s = sample(json!({"type":"TextInput","name":"entry","testID":"note"})).unwrap();
    let view = s.observation();
    let input = &view["tree"]["children"][0]["children"][0];
    assert_eq!(input["actionable"], true);
    assert_eq!(input["key"], "home/id/note");
    let r=s.act_json(&json!({"type":"type","query":{"key":input["key"]},"text":"updated","revision":view["revision"]}),true);
    assert!(r.ok, "{}", r.detail);
    let refreshed = s.observation();
    let current = &refreshed["tree"]["children"][0]["children"][0];
    assert_eq!(input["key"], current["key"]);
    assert_eq!(current["value"], "updated");
    assert_ne!(view["revision"], refreshed["revision"]);
}

#[test]
fn wait_for_visible_uses_the_simulated_clock() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    let r = s.act_json(&json!({"type":"open","url":"form"}), false);
    assert!(r.ok);
    let r = s.act_json(
        &json!({"type":"wait","until":"visible","query":{"testID":"submit"},"max_frames":2}),
        false,
    );
    assert!(r.ok);
    assert_eq!(r.frame, 1);
    let r = s.act_json(
        &json!({"type":"wait","until":"visible","query":{"testID":"missing"},"max_frames":2}),
        false,
    );
    assert_eq!(r.code, Some("WAIT_TIMEOUT"));
    assert_eq!(r.frame, 3);
}

#[test]
fn invalid_geometry_is_rejected() {
    for style in [
        json!({"width":"NaN"}),
        json!({"height":"inf%"}),
        json!({"fontSize":1e24}),
        json!({"gap":-3}),
    ] {
        assert!(
            sample(json!({"type":"Text","style":style,"text":"hello"})).is_err(),
            "{style}"
        );
    }
}

#[test]
fn recorded_actions_stay_json_objects_across_resume() {
    let mut s = Session::open(condo_app(), "phone").unwrap();
    assert!(s.run_script(&condo_script()).ok);
    let recording = s.recording();
    let actions = recording["actions"].as_array().unwrap();
    assert!(!actions.is_empty(), "the script left no action history");
    assert!(actions.iter().all(Value::is_object), "{actions:?}");
    let restored = Session::resume(condo_app(), &recording).unwrap();
    assert_eq!(restored.recording()["actions"], recording["actions"]);
}
