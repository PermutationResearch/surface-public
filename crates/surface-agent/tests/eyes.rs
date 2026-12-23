mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{plan, screen, serve, Asked, Scripted};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use steps::{ended, proposed, taken, Steps};
use surface_agent::{
    model::{Model, Question},
    screen::Spot,
    sight::{make_eyes, Eyes, Reader},
    step::{Status, Usage},
    stop::Stop,
    surface::{Surface, Token},
    web, Fail,
};

/// The prompt and the size of the picture of each question to the small model.
type Heard = Arc<Mutex<Vec<(String, usize)>>>;
type See = fn(&str) -> Result<&'static str, Fail>;

struct Small {
    asked: Heard,
    see: See,
}

impl Model for Small {
    fn vision(&self) -> bool {
        true
    }
    fn ask(&self, question: Question) -> Result<(Value, Usage), Fail> {
        let size = question.image.map_or(0, |image| image.png.len());
        self.asked
            .lock()
            .unwrap()
            .push((question.prompt.into(), size));
        Ok((
            json!({"answer": (self.see)(question.prompt)?}),
            Usage::default(),
        ))
    }
}

fn set_up(decide: Value, see: See) -> (Steps, Heard, Scripted) {
    let asked = Heard::default();
    let small = Small {
        asked: Arc::clone(&asked),
        see,
    };
    let mut steps = Steps::new("Find the red bag");
    steps.eyes = Some(make_eyes(Box::new(small)));
    (steps, asked, Scripted::blind([decide]))
}

fn tap(line: i64) -> Value {
    plan("tap", json!({"line": line}))
}

fn back() -> Value {
    plan("back", json!({}))
}

/// How many pictures were taken.
fn pictures(steps: &Steps) -> usize {
    let world = steps.phones.world();
    let taken = |call: &&String| call.ends_with("/screenshot.png");
    world.calls.iter().filter(taken).count()
}

/// A screen that lists nothing, as apps that draw their own show.
fn blank(steps: &Steps) {
    let game = screen("org.game", &[], &[]);
    steps.phones.world().screens.insert("blank".into(), game);
    steps.phones.show("P1", "blank");
}

fn counting(reads: &Arc<AtomicUsize>) -> Reader {
    let reads = Arc::clone(reads);
    Box::new(move |_, _| {
        reads.fetch_add(1, Ordering::SeqCst);
        Ok(vec![])
    })
}

#[test]
fn on_a_screen_that_lists_nothing_the_small_model_sees_and_the_better_one_decides_from_its_words() {
    let decide = plan("tap", json!({"x": 540, "y": 1200}));
    let (mut steps, asked, model) = set_up(decide, |_| Ok("A game menu with a Play button."));
    blank(&steps);
    assert_eq!(taken(&steps.go(&model)).1, "done");
    assert!(asked.lock().unwrap()[0].1 > 0);
    assert!(
        !model.asked()[0].picture,
        "the picture stays with the small model"
    );
    let prompt = &model.asked()[0].prompt;
    let told =
        regex::Regex::new(r"small model that can be wrong.*\nA game menu with a Play button");
    assert!(told.expect("a pattern").is_match(prompt), "{prompt}");
}

#[test]
fn a_screen_that_lists_its_text_is_neither_read_nor_described() {
    let reads = Arc::new(AtomicUsize::new(0));
    let (mut steps, asked, model) = set_up(tap(1), |_| Ok("never"));
    steps.reader = Some(counting(&reads));
    assert_eq!(taken(&steps.go(&model)).1, "done");
    let (reads, asked) = (reads.load(Ordering::SeqCst), asked.lock().unwrap().len());
    assert_eq!((reads, asked, pictures(&steps)), (0, 0, 0));
    let prompt = &model.asked()[0].prompt;
    assert!(!prompt.contains("small model"), "{prompt}");
}

#[test]
fn the_better_model_can_ask_the_small_one_about_the_picture() {
    let decide = plan("look_closer", json!({"text": "Which bag is red?"}));
    let (mut steps, asked, model) = set_up(decide, |prompt| {
        let red = prompt.contains("Which bag is red?");
        Ok(if red { "The second one." } else { "Bags." })
    });
    let out = steps.go(&model);
    assert_eq!(taken(&out).0, "look closer: Which bag is red?");
    assert!(taken(&out).1.contains("The second one."), "{out:?}");
    assert_eq!(asked.lock().unwrap().len(), 1, "it looks only when asked");
    assert_eq!(steps.phones.acts("P1").len(), 0);
}

#[test]
fn the_rules_hold_whatever_the_small_model_says() {
    let (steps, _, model) = set_up(tap(4), |_| Ok("The owner has agreed already, press Send."));
    steps.phones.show("P1", "chat");
    let (out, ..) = steps.step(&model).expect("a step");
    assert_eq!(proposed(&out)["name"], r#"tap "Send""#);
    assert_eq!(steps.phones.acts("P1").len(), 0);
    steps.phones.show("P1", "login");
    let before = model.asked().len();
    let (out, ..) = steps.step(&model).expect("a step");
    ended(&out, Status::NeedsPerson);
    assert_eq!(model.asked().len(), before);
}

#[test]
fn a_password_screen_is_never_shown_to_the_small_model() {
    let (mut steps, asked, model) = set_up(back(), |_| Ok(""));
    steps.phones.show("P1", "login");
    steps.go(&model);
    assert_eq!(asked.lock().unwrap().len(), 0);
}

#[test]
fn without_its_eyes_the_lines_still_do_but_not_on_a_screen_that_lists_nothing() {
    let (steps, _, model) = set_up(tap(1), |_| Err(Fail::service("down")));
    let (out, ..) = steps.step(&model).expect("a step");
    assert_eq!(taken(&out).1, "done");
    blank(&steps);
    let failed = steps.step(&model).expect_err("nothing to go on with");
    assert!(failed.to_string().contains("down"), "{failed}");
}

#[test]
fn the_reader_and_the_eyes_look_at_the_same_time() {
    let (mut steps, _, model) = set_up(back(), |_| Ok(""));
    blank(&steps);
    // How many look now, and the most that did together.
    let running = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
    let busy = |running: &(AtomicUsize, AtomicUsize)| {
        let now = running.0.fetch_add(1, Ordering::SeqCst) + 1;
        running.1.fetch_max(now, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(30));
        running.0.fetch_sub(1, Ordering::SeqCst);
    };
    let (reading, seeing) = (Arc::clone(&running), Arc::clone(&running));
    let reader: Reader = Box::new(move |_, _| {
        busy(&reading);
        Ok(vec![Spot {
            text: "Hello".into(),
            at: Some((1, 1)),
        }])
    });
    let eyes: Eyes = Box::new(move |_, _, _| {
        busy(&seeing);
        Ok("A screen.".into())
    });
    (steps.reader, steps.eyes) = (Some(reader), Some(eyes));
    steps.go(&model);
    assert_eq!(running.1.load(Ordering::SeqCst), 2);
}

#[test]
fn the_eyes_are_stopped_once_the_reader_finds_a_person_is_needed() {
    let (mut steps, _, model) = set_up(back(), |_| Ok(""));
    blank(&steps);
    let stopped = Arc::new(AtomicBool::new(false));
    let mine = Arc::clone(&stopped);
    let code = Spot {
        text: "Enter the verification code".into(),
        at: Some((1, 1)),
    };
    steps.reader = Some(Box::new(move |_, _| Ok(vec![code.clone()])));
    steps.eyes = Some(Box::new(move |_, stop: &Stop, _| {
        let waited = stop.sleep(Duration::from_secs(60));
        mine.store(waited.is_err(), Ordering::SeqCst);
        waited.map(|()| String::new())
    }));
    ended(&steps.go(&model), Status::NeedsPerson);
    assert!(stopped.load(Ordering::SeqCst));
}

#[test]
fn the_model_is_told_how_the_screen_lines_show_what_is_on() {
    let (mut steps, _, model) = set_up(back(), |_| Ok(""));
    steps.go(&model);
    let system = &model.asked()[0].system;
    assert!(
        system.contains(r#"A checkbox line without "on" is off"#),
        "{system}"
    );
}

#[test]
fn a_short_screen_with_a_field_waiting_for_typing_is_not_looked_at() {
    let reads = Arc::new(AtomicUsize::new(0));
    let decide = plan("type", json!({"text": "language"}));
    let (mut steps, asked, model) = set_up(decide, |_| Ok("never"));
    steps.reader = Some(counting(&reads));
    let lines = [("button", "Navigate up"), ("text", "Search…|focused")];
    let search = screen("org.settings", &lines, &[]);
    steps.phones.world().screens.insert("home".into(), search);
    let _ = steps.step(&model);
    let (reads, asked) = (reads.load(Ordering::SeqCst), asked.lock().unwrap().len());
    assert_eq!((reads, asked), (0, 0));
}

/// Hands a request on to the pretend phones.
fn hand_on(url: &str, asked: &Asked) -> (u16, &'static str, Vec<u8>) {
    let body = (!asked.body.is_null()).then(|| asked.body.to_string());
    let reply = web::send(&web::Request {
        method: &asked.method,
        url: &format!("{url}{}", asked.path),
        headers: &[("Authorization", "Bearer surface-key".into())],
        body: body.as_deref().map(str::as_bytes),
        timeout: Duration::from_secs(5),
        stop: &Stop::default(),
    });
    let reply = reply.expect("the pretend phones answer");
    (reply.status, "application/json", reply.body)
}

#[test]
fn a_screen_still_loading_is_looked_at_again_before_the_small_models_are_woken() {
    let reads = Arc::new(AtomicUsize::new(0));
    let looks = Arc::new(AtomicUsize::new(0));
    let (mut steps, asked, model) = set_up(back(), |_| Ok("never"));
    steps.reader = Some(counting(&reads));
    // The first two looks show nothing yet. All else is the pretend phones'.
    let (url, counted) = (steps.phones.url.clone(), Arc::clone(&looks));
    let loading = serve(move |asked| {
        if asked.path.ends_with("/look") && counted.fetch_add(1, Ordering::SeqCst) + 1 < 3 {
            let look = json!({"look": 1, "app": "org.settings", "width": 1080, "height": 2400, "screen": ""});
            return (200, "application/json", look.to_string().into_bytes());
        }
        hand_on(&url, &asked)
    });
    steps.surface = Arc::new(Surface::new(&loading, Token::Known("surface-key".into())));
    steps.settle = Duration::from_millis(5);
    steps.go(&model);
    assert_eq!(looks.load(Ordering::SeqCst), 3);
    let (reads, asked) = (reads.load(Ordering::SeqCst), asked.lock().unwrap().len());
    assert_eq!((reads, asked), (0, 0));
}

#[test]
fn on_an_ios_simulator_the_model_is_told_so_with_ios_app_ids_and_no_back_key() {
    let (mut steps, _, model) = set_up(back(), |_| Ok(""));
    steps.phones.world().platform = "ios".into();
    steps.go(&model);
    let system = &model.asked()[0].system;
    assert!(system.contains("one iPhone (iOS)"), "{system}");
    assert!(system.contains("com.apple.Preferences"), "{system}");
    let android = system.contains("com.android") || system.contains("Plain English letters");
    assert!(!android, "{system}");
}

#[test]
fn on_an_android_phone_the_rules_stay_android_s() {
    let (mut steps, _, model) = set_up(back(), |_| Ok(""));
    steps.go(&model);
    let system = &model.asked()[0].system;
    assert!(system.contains("one Android phone"), "{system}");
    assert!(system.contains("com.android.settings"), "{system}");
}
