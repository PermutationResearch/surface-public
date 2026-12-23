mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{plan, Scripted};
use serde_json::{json, Value};
use std::sync::Arc;
use steps::{ended, proposed, taken, Steps};
use surface_agent::step::{Calls, Out, Status};

struct Two {
    fast: Arc<Scripted>,
    model: Scripted,
    steps: Steps,
}

impl Two {
    fn go(&mut self) -> Out {
        self.steps.go(&self.model)
    }
}

fn set_up<const Q: usize, const S: usize>(quick: [Value; Q], strong: [Value; S]) -> Two {
    let fast = Arc::new(Scripted::blind(quick));
    let mut steps = Steps::new("Tell Priya I am on my way");
    steps.fast = Some(Arc::clone(&fast));
    Two {
        fast,
        model: Scripted::blind(strong),
        steps,
    }
}

fn plans(who: &Scripted) -> usize {
    who.counts().0
}

fn tap(line: i64) -> Value {
    plan("tap", json!({"line": line}))
}

fn back() -> Value {
    plan("back", json!({}))
}

#[test]
fn the_fast_model_decides_ordinary_moves_and_the_strong_one_is_not_asked() {
    let mut two = set_up([tap(1)], [back()]);
    assert_eq!(taken(&two.go()).0, r#"tap "Chat""#);
    assert_eq!(two.steps.phones.world().phones["P1"].screen, "chat");
    assert_eq!((plans(&two.fast), plans(&two.model)), (1, 0));
    assert_eq!(two.steps.state.calls, Calls { fast: 1, strong: 0 });
}

#[test]
fn after_a_move_went_wrong_the_strong_model_decides() {
    let mut two = set_up([tap(9)], [tap(1)]);
    let out = two.go();
    assert!(
        taken(&out).1.starts_with("refused, there is no line 9"),
        "{out:?}"
    );
    assert_eq!(taken(&two.go()).0, r#"tap "Chat""#);
    assert_eq!((plans(&two.fast), plans(&two.model)), (1, 1));
}

#[test]
fn a_step_that_needs_the_owner_is_chosen_by_the_strong_model() {
    let mut two = set_up([tap(1), tap(4)], [tap(4)]);
    two.go();
    // A step, so nothing is proposed.
    let first = two.go();
    assert!(
        taken(&first).1.contains("the strong model decides it"),
        "{first:?}"
    );
    let second = two.go();
    assert_eq!(proposed(&second)["name"], r#"tap "Send""#);
    assert_eq!((plans(&two.fast), plans(&two.model)), (2, 1));
    assert_eq!(
        two.steps.phones.acts("P1").len(),
        1,
        "only Chat was touched"
    );
}

#[test]
fn when_the_fast_model_wants_a_person_the_strong_one_is_asked_at_once() {
    let mut two = set_up([plan("ask_person", json!({"text": "stuck"}))], [tap(1)]);
    assert_eq!(taken(&two.go()).0, r#"tap "Chat""#);
    assert_eq!((plans(&two.fast), plans(&two.model)), (1, 1));
}

#[test]
fn each_model_checks_the_other_s_report_that_the_goal_is_reached() {
    let done = plan("done", json!({"text": "Sent"}));
    let verdicts = |who: &Scripted| who.counts().1;
    let mut a = set_up([done.clone()], [back()]);
    ended(&a.go(), Status::Done);
    assert_eq!((verdicts(&a.fast), verdicts(&a.model)), (0, 1));
    let mut b = set_up([plan("ask_person", json!({"text": "?"}))], [done]);
    ended(&b.go(), Status::Done);
    assert_eq!((verdicts(&b.fast), verdicts(&b.model)), (1, 0));
}

#[test]
fn without_a_fast_model_the_strong_one_does_it_all() {
    let mut two = set_up([back()], [tap(1)]);
    two.steps.fast = None;
    two.go();
    assert_eq!(plans(&two.model), 1);
}
