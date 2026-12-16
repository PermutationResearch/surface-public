//! Text, corners, borders and images, checked on the pixels of a real session.

use std::path::PathBuf;
use std::sync::Once;

use serde_json::{json, Value};
use surface_core::{collect_stamps, encode_png, paint, rasterize_stamps, Color, Frame, Rect};
use surface_runtime::{load_app_json, Session};

const WHITE: Color = Color::rgb(255, 255, 255);
const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);
const GREEN: Color = Color::rgb(0, 255, 0);

/// Opens a screen whose children sit on a white sheet, at their own size.
fn open(children: Value) -> Session {
    let sheet =
        json!({"backgroundColor": "#ffffff", "padding": 20, "gap": 20, "alignItems": "flex-start"});
    let body = json!({"type": "View", "style": sheet, "children": children});
    let app = json!({"name": "T", "entry": "home", "screens": {"home": {"body": body}}});
    Session::open(load_app_json(&app.to_string()).unwrap(), "phone").expect("screen opens")
}

fn frame(session: &Session, id: &str) -> Rect {
    let found = session.surface.nodes.iter().find(|n| n.test_id == id);
    found.unwrap_or_else(|| panic!("no node {id}")).frame
}

fn shot(session: &Session) -> Frame {
    paint(&session.surface, 1.0)
}

fn at(shot: &Frame, x: f32, y: f32) -> Color {
    shot.pixel(x as i32, y as i32).expect("pixel is on screen")
}

fn pixels(shot: &Frame, rect: Rect) -> Vec<Color> {
    let mut found = Vec::new();
    for y in rect.y as i32..(rect.y + rect.h) as i32 {
        for x in rect.x as i32..(rect.x + rect.w) as i32 {
            found.push(shot.pixel(x, y).expect("pixel is on screen"));
        }
    }
    found
}

/// How much black ink sits on the white sheet inside `rect`.
fn ink(shot: &Frame, rect: Rect) -> u32 {
    pixels(shot, rect)
        .iter()
        .map(|c| 255 - u32::from(c.r))
        .sum()
}

fn text(id: &str, words: &str, style: Value) -> Value {
    let mut style = style;
    style["color"] = json!("#000000");
    json!({"type": "Text", "testID": id, "text": words, "style": style})
}

fn boxed(id: &str, style: Value) -> Value {
    json!({"type": "View", "testID": id, "style": style})
}

/// Folder the session may load images from, filled with small test pictures.
fn assets() -> PathBuf {
    static READY: Once = Once::new();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("drawing-assets");
    READY.call_once(|| {
        std::fs::create_dir_all(&dir).unwrap();
        let mut red = Frame::new(4, 4, RED);
        red.fill_rect(0.0, 0.0, 4.0, 4.0, RED, None);
        std::fs::write(dir.join("red.png"), encode_png(&red)).unwrap();
        // Four upright bands: green, red, blue, green.
        let mut bands = Frame::new(40, 10, GREEN);
        bands.fill_rect(10.0, 0.0, 10.0, 10.0, RED, None);
        bands.fill_rect(20.0, 0.0, 10.0, 10.0, BLUE, None);
        std::fs::write(dir.join("bands.png"), encode_png(&bands)).unwrap();
        std::fs::write(dir.join("blue.jpg"), include_bytes!("fixtures/blue.jpg")).unwrap();
        std::fs::write(dir.join("broken.png"), b"not a picture").unwrap();
        // A real picture one level above the folder, which must stay unread.
        std::fs::write(dir.parent().unwrap().join("outside.png"), encode_png(&red)).unwrap();
        std::env::set_var("SURFACE_ASSETS", &dir);
    });
    dir
}

fn image(id: &str, src: &str, style: Value) -> Value {
    json!({"type": "Image", "testID": id, "src": src, "style": style})
}

fn square(side: u32) -> Value {
    json!({"width": side, "height": side})
}

#[test]
fn narrow_letters_take_less_room_than_wide_ones() {
    let s = open(json!([
        text("narrow", "iiiiii", json!({})),
        text("wide", "WWWWWW", json!({}))
    ]));
    let (narrow, wide) = (frame(&s, "narrow").w, frame(&s, "wide").w);
    assert!(
        narrow * 2.0 < wide,
        "iiiiii is {narrow} wide, WWWWWW is {wide}"
    );
}

#[test]
fn letter_edges_are_smoothed() {
    let s = open(json!([text("t", "Sample", json!({"fontSize": 24}))]));
    let shot = shot(&s);
    let inside = pixels(&shot, frame(&s, "t"));
    let solid = inside.iter().filter(|c| c.r < 40).count();
    let soft = inside.iter().filter(|c| c.r > 60 && c.r < 200).count();
    assert!(solid > 0, "no solid ink was drawn");
    assert!(soft > 0, "every pixel is fully ink or fully paper");
}

#[test]
fn bold_text_is_heavier_and_wider() {
    let s = open(json!([
        text("plain", "Heavy water", json!({"fontSize": 20})),
        text(
            "bold",
            "Heavy water",
            json!({"fontSize": 20, "fontWeight": "600"})
        ),
        text(
            "named",
            "Heavy water",
            json!({"fontSize": 20, "fontWeight": "bold"})
        ),
    ]));
    let shot = shot(&s);
    let (plain, bold) = (
        ink(&shot, frame(&s, "plain")),
        ink(&shot, frame(&s, "bold")),
    );
    assert!(
        bold as f32 > plain as f32 * 1.1,
        "bold ink {bold}, plain ink {plain}"
    );
    assert!(
        frame(&s, "bold").w > frame(&s, "plain").w,
        "bold text is no wider"
    );
    assert_eq!(
        ink(&shot, frame(&s, "named")),
        bold,
        "\"bold\" and 600 differ"
    );
}

#[test]
fn text_wraps_at_the_width_it_measures() {
    let words = "several plain words that need more than one line here";
    let s = open(json!([text("t", words, json!({"width": 150}))]));
    let shot = shot(&s);
    let f = frame(&s, "t");
    assert!(f.h > 30.0, "text stayed on one line, height {}", f.h);
    let beside = Rect::new(f.x + f.w, f.y, 390.0 - f.x - f.w, f.h);
    assert_eq!(ink(&shot, beside), 0, "ink runs past the text's own box");
    let last_line = Rect::new(f.x, f.y + f.h - 20.0, f.w, 20.0);
    assert!(ink(&shot, last_line) > 0, "the box is taller than its text");
}

#[test]
fn centred_text_sits_in_the_middle_of_its_box() {
    let s = open(json!([text(
        "t",
        "Hi",
        json!({"width": 200, "textAlign": "center"})
    )]));
    let shot = shot(&s);
    let f = frame(&s, "t");
    let left = ink(&shot, Rect::new(f.x, f.y, 80.0, f.h));
    let middle = ink(&shot, Rect::new(f.x + 80.0, f.y, 40.0, f.h));
    assert_eq!(left, 0, "ink in the left part of a centred label");
    assert!(middle > 0, "no ink in the middle of a centred label");
}

#[test]
fn rounded_corners_show_what_is_behind() {
    let s = open(json!([boxed(
        "dot",
        json!({"width": 100, "height": 100, "backgroundColor": "#ff0000", "borderRadius": 50})
    )]));
    let shot = shot(&s);
    let f = frame(&s, "dot");
    assert_eq!(
        at(&shot, f.x + 50.0, f.y + 50.0),
        RED,
        "centre of the circle"
    );
    assert_eq!(at(&shot, f.x + 50.0, f.y + 1.0), RED, "top of the circle");
    for (dx, dy) in [(3.0, 3.0), (96.0, 3.0), (3.0, 96.0), (96.0, 96.0)] {
        assert_eq!(at(&shot, f.x + dx, f.y + dy), WHITE, "corner at {dx},{dy}");
    }
    let edge = pixels(&shot, f)
        .iter()
        .filter(|c| **c != RED && **c != WHITE)
        .count();
    assert!(edge > 0, "the circle's edge is not smoothed");
}

#[test]
fn borders_use_their_width_colour_and_radius() {
    let ring = json!({"width": 100, "height": 100, "borderWidth": 4, "borderColor": "#0000ff", "borderRadius": 50});
    let frame_style =
        json!({"width": 100, "height": 100, "borderWidth": 4, "borderColor": "#0000ff"});
    let s = open(json!([boxed("ring", ring), boxed("frame", frame_style)]));
    let shot = shot(&s);
    let r = frame(&s, "ring");
    assert_eq!(at(&shot, r.x + 2.0, r.y + 50.0), BLUE, "left of the ring");
    assert_eq!(
        at(&shot, r.x + 50.0, r.y + 97.0),
        BLUE,
        "bottom of the ring"
    );
    assert_eq!(at(&shot, r.x + 50.0, r.y + 50.0), WHITE, "inside the ring");
    assert_eq!(
        at(&shot, r.x + 3.0, r.y + 3.0),
        WHITE,
        "outside the ring's corner"
    );
    let f = frame(&s, "frame");
    assert_eq!(
        at(&shot, f.x + 1.0, f.y + 1.0),
        BLUE,
        "corner of the square border"
    );
    assert_eq!(
        at(&shot, f.x + 3.0, f.y + 50.0),
        BLUE,
        "fourth pixel of the border"
    );
    assert_eq!(
        at(&shot, f.x + 5.0, f.y + 50.0),
        WHITE,
        "just inside the border"
    );
}

#[test]
fn pressable_around_other_views_adds_nothing_of_its_own() {
    let dot = boxed(
        "dot",
        json!({"width": 24, "height": 24, "backgroundColor": "#ff0000"}),
    );
    let press = json!({"type": "Pressable", "testID": "press", "label": "Like", "children": [dot]});
    let s = open(json!([press]));
    let shot = shot(&s);
    let f = frame(&s, "press");
    assert_eq!(
        (f.w, f.h),
        (24.0, 24.0),
        "the pressable is the size of what it holds"
    );
    let other = pixels(&shot, f).iter().filter(|c| **c != RED).count();
    assert_eq!(
        other, 0,
        "a caption or a button colour was painted over the content"
    );
    let node = s
        .surface
        .nodes
        .iter()
        .find(|n| n.test_id == "press")
        .unwrap();
    assert_eq!(
        node.a11y_label(),
        "Like",
        "the pressable keeps its accessible name"
    );
}

#[test]
fn png_and_jpeg_files_are_painted() {
    assets();
    let s = open(json!([
        image("png", "red.png", square(60)),
        image("jpg", "blue.jpg", square(60))
    ]));
    let shot = shot(&s);
    let png = frame(&s, "png");
    assert_eq!(at(&shot, png.x + 30.0, png.y + 30.0), RED);
    assert_eq!(
        at(&shot, png.x + 1.0, png.y + 58.0),
        RED,
        "the picture fills its box"
    );
    let jpg = frame(&s, "jpg");
    let seen = at(&shot, jpg.x + 30.0, jpg.y + 30.0);
    let near = |a: u8, b: u8| a.abs_diff(b) < 12;
    assert!(
        near(seen.r, 0x20) && near(seen.g, 0x50) && near(seen.b, 0xc0),
        "jpeg painted as {seen:?}"
    );
}

#[test]
fn picture_given_by_its_full_path_is_painted() {
    let full = assets().join("red.png");
    let s = open(json!([image("i", full.to_str().unwrap(), square(60))]));
    let f = frame(&s, "i");
    assert_eq!(at(&shot(&s), f.x + 30.0, f.y + 30.0), RED);
}

#[test]
fn picture_covers_its_box_without_stretching() {
    assets();
    let s = open(json!([image("i", "bands.png", square(100))]));
    let shot = shot(&s);
    let f = frame(&s, "i");
    // A 40x10 picture in a square shows its middle 10 columns: red then blue.
    assert_eq!(at(&shot, f.x + 2.0, f.y + 50.0), RED, "left edge");
    assert_eq!(at(&shot, f.x + 97.0, f.y + 50.0), BLUE, "right edge");
    assert_eq!(at(&shot, f.x + 25.0, f.y + 2.0), RED, "top");
}

#[test]
fn rounded_picture_loses_its_corners() {
    assets();
    let style = json!({"width": 80, "height": 80, "borderRadius": 40});
    let s = open(json!([image("i", "red.png", style)]));
    let shot = shot(&s);
    let f = frame(&s, "i");
    assert_eq!(at(&shot, f.x + 40.0, f.y + 40.0), RED, "centre");
    assert_eq!(at(&shot, f.x + 3.0, f.y + 3.0), WHITE, "corner");
}

#[test]
fn unreadable_pictures_leave_a_plain_box() {
    assets();
    let inside = image("ok", "red.png", square(40));
    let outside = image("outside", "../outside.png", square(40));
    let broken = image("broken", "broken.png", square(40));
    let missing = image("missing", "nothing-here.png", square(40));
    let remote = image("remote", "https://example.org/a.png", square(40));
    let s = open(json!([inside, outside, broken, missing, remote]));
    let shot = shot(&s);
    let ok = frame(&s, "ok");
    assert_eq!(
        at(&shot, ok.x + 20.0, ok.y + 20.0),
        RED,
        "the readable picture"
    );
    for id in ["outside", "broken", "missing", "remote"] {
        let f = frame(&s, id);
        let seen = at(&shot, f.x + 20.0, f.y + 30.0);
        assert!(seen != RED && seen != WHITE, "{id} painted as {seen:?}");
    }
}

#[test]
fn recorded_draw_calls_replay_to_the_same_pixels() {
    assets();
    let s = open(json!([
        text("t", "Replay me", json!({"fontWeight": "600"})),
        boxed(
            "ring",
            json!({"width": 60, "height": 60, "borderWidth": 3, "borderColor": "#0000ff", "borderRadius": 30, "backgroundColor": "#ff0000"})
        ),
        image(
            "i",
            "bands.png",
            json!({"width": 80, "height": 80, "borderRadius": 12})
        ),
    ]));
    let direct = paint(&s.surface, 1.0);
    let (w, h) = (direct.width, direct.height);
    let replayed = rasterize_stamps(w, h, &collect_stamps(&s.surface, 1.0));
    assert!(
        direct.pixels == replayed.pixels,
        "replaying the draw calls gave different pixels"
    );
}
