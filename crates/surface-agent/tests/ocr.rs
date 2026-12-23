mod common;
#[path = "common/steps.rs"]
mod steps;

use common::{plan, screen, Scripted};
use serde_json::json;
use steps::{ended, proposed, taken, Plain, Steps};
use surface_agent::{
    screen::Spot,
    sight::{read_spots, Reader},
    step::Status,
    Fail,
};

fn spot(at: [u32; 8]) -> String {
    at.iter().map(|n| format!("<|LOC_{n}|>")).collect()
}

fn found(text: &str, x: i64, y: i64) -> Spot {
    Spot {
        text: text.into(),
        at: Some((x, y)),
    }
}

#[test]
fn paddle_ocr_s_corners_become_places_on_the_picture() {
    // As the model wrote it for a picture of an inbox, 1170 by 2532.
    let answer = format!(
        "Messages{}\n09:41{}\nno place\n\n</s>",
        spot([39, 70, 470, 70, 470, 107, 39, 107]),
        spot([869, 191, 956, 191, 956, 204, 869, 204])
    );
    let unplaced = Spot {
        text: "no place".into(),
        at: None,
    };
    assert_eq!(
        read_spots(&answer, 1170, 2532),
        [
            found("Messages", 298, 224),
            found("09:41", 1068, 500),
            unplaced
        ]
    );
}

fn reads(spots: Vec<Spot>) -> Reader {
    Box::new(move |_, _| Ok(spots.clone()))
}

/// A phone in a game that lists nothing, with a reader.
fn bare(reader: Reader) -> Steps {
    let mut steps = Steps::new("Start the game");
    let game = screen("org.game", &[], &[]);
    steps.phones.world().screens.insert("home".into(), game);
    steps.reader = Some(reader);
    steps
}

fn play() -> Reader {
    reads(vec![found("Play", 540, 1200)])
}

#[test]
fn a_model_that_cannot_see_works_a_screen_that_lists_nothing_from_its_text() {
    let model = Scripted::blind([plan("tap", json!({"x": 540, "y": 1200}))]);
    let mut steps = bare(play());
    assert_eq!(taken(&steps.go(&model)).1, "done");
    let tap = json!({"type": "tap", "x": 540, "y": 1200});
    assert_eq!(steps.phones.acts("P1"), [tap]);
    let prompt = &model.asked()[0].prompt;
    assert!(prompt.contains(r#""Play" at 540,1200"#), "{prompt}");
    assert!(!model.asked()[0].picture);
}

#[test]
fn a_check_for_robots_is_seen_in_the_picture_s_text_too() {
    let model = Scripted::new([plan("tap", json!({"x": 1, "y": 1}))]);
    let mut steps = bare(reads(vec![found("I'm not a robot", 5, 5)]));
    ended(&steps.go(&model), Status::NeedsPerson);
    assert_eq!(steps.phones.acts("P1").len() + model.asked().len(), 0);
}

#[test]
fn only_a_model_that_sees_goes_on_when_the_reader_is_down() {
    let down = || -> Reader { Box::new(|_, _| Err(Fail::service("down"))) };
    let seeing = Scripted::new([plan("back", json!({}))]);
    assert_eq!(taken(&bare(down()).go(&seeing)).1, "done");
    let blind = Scripted::blind([plan("back", json!({}))]);
    let failed = bare(down())
        .step(&blind)
        .expect_err("a blind model cannot go on");
    assert!(failed.to_string().contains("down"), "{failed}");
}

#[test]
fn a_button_that_is_only_drawn_is_judged_by_the_text_under_the_finger() {
    let model = Plain(Scripted::new([plan("tap", json!({"x": 560, "y": 2040}))]));
    let drawn = vec![
        found("Book the cabin", 584, 2042),
        found("Total", 111, 1781),
    ];
    let mut steps = bare(reads(drawn));
    let out = steps.go(&model);
    assert_eq!(
        proposed(&out)["name"],
        r#"tap "Book the cabin" at 560,2040"#
    );
    assert_eq!(steps.phones.acts("P1").len(), 0);
}
