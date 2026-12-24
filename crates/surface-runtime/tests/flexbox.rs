//! React Native layout rules, checked through a real session on a 390x844 phone.

use serde_json::{json, Value};
use surface_core::{Rect, Widget};
use surface_runtime::{load_app_json, load_source, Session};

const LONG: &str = "a long sentence that cannot possibly fit on one line of a phone screen at all";

fn open(body: Value) -> Session {
    let app = json!({"name": "T", "entry": "home", "screens": {"home": {"body": body}}});
    Session::open(load_app_json(&app.to_string()).unwrap(), "phone").expect("screen opens")
}

fn frame(session: &Session, id: &str) -> Rect {
    let found = session.surface.nodes.iter().find(|n| n.test_id == id);
    found.unwrap_or_else(|| panic!("no node {id}")).frame
}

/// Where the screen shows solid red, the colour these tests give their text.
fn red_ink(session: &Session) -> Vec<(f32, f32)> {
    let shot = surface_core::paint(&session.surface, 1.0);
    let mut found = Vec::new();
    for y in 0..shot.height as i32 {
        for x in 0..shot.width as i32 {
            let c = shot.pixel(x, y).unwrap();
            if c.r > 200 && c.g < 80 && c.b < 80 {
                found.push((x as f32, y as f32));
            }
        }
    }
    found
}

fn close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() < 0.5,
        "{what}: got {actual}, expected {expected}"
    );
}

fn view(id: &str, style: Value) -> Value {
    json!({"type": "View", "testID": id, "style": style})
}

#[test]
fn flex_one_siblings_split_a_row_equally_whatever_their_text() {
    let s = open(
        json!({"type": "View", "style": {"flexDirection": "row"}, "children": [
            {"type": "Text", "testID": "a", "text": "Hi", "style": {"flex": 1}},
            {"type": "Text", "testID": "b", "text": "Much longer label", "style": {"flex": 1}},
        ]}),
    );
    close(frame(&s, "a").w, 195.0, "short label width");
    close(frame(&s, "b").w, 195.0, "long label width");
}

#[test]
fn flexible_text_wraps_and_keeps_its_neighbour_on_screen() {
    for (name, style) in [
        ("flex", json!({"flex": 1})),
        ("flexShrink", json!({"flexShrink": 1})),
        (
            "flexGrow+flexShrink",
            json!({"flexGrow": 1, "flexShrink": 1}),
        ),
    ] {
        let s = open(
            json!({"type": "View", "testID": "row", "style": {"flexDirection": "row"}, "children": [
                {"type": "Text", "testID": "t", "text": LONG, "style": style},
                view("icon", json!({"width": 40, "height": 40})),
            ]}),
        );
        close(frame(&s, "t").w, 350.0, &format!("{name}: text width"));
        close(frame(&s, "icon").x, 350.0, &format!("{name}: icon x"));
        // One line of this text is 27 tall.
        assert!(
            frame(&s, "t").h > 40.0,
            "{name}: text wraps to several lines"
        );
        assert!(
            frame(&s, "row").h >= frame(&s, "t").h,
            "{name}: row grows with the wrapped text"
        );
    }
}

#[test]
fn text_inside_a_flex_column_wraps_at_the_column_width() {
    let s = open(
        json!({"type": "View", "style": {"flexDirection": "row"}, "children": [
            {"type": "View", "testID": "col", "style": {"flex": 1}, "children": [{"type": "Text", "testID": "t", "text": LONG}]},
            view("icon", json!({"width": 40, "height": 40})),
        ]}),
    );
    close(frame(&s, "col").w, 350.0, "column width");
    close(frame(&s, "t").w, 350.0, "text width");
    close(
        frame(&s, "col").h,
        frame(&s, "t").h,
        "column wraps its text",
    );
}

#[test]
fn rigid_text_in_a_row_is_no_wider_than_the_row() {
    let s = open(
        json!({"type": "View", "style": {"flexDirection": "row"}, "children": [
            {"type": "Text", "testID": "t", "text": LONG},
        ]}),
    );
    close(frame(&s, "t").w, 390.0, "text width");
}

#[test]
fn flex_child_of_an_auto_height_column_keeps_its_content_height() {
    let s = open(json!({"type": "View", "children": [
        {"type": "View", "testID": "card", "children": [
            {"type": "View", "testID": "inner", "style": {"flex": 1}, "children": [view("box", json!({"height": 30}))]},
        ]},
        view("after", json!({"height": 10})),
    ]}));
    close(frame(&s, "card").h, 30.0, "card height");
    close(frame(&s, "after").y, 30.0, "next sibling y");
}

#[test]
fn a_tall_scroll_view_shrinks_to_leave_room_for_its_sibling() {
    let s = open(
        json!({"type": "View", "testID": "body", "style": {"flex": 1}, "children": [
            {"type": "ScrollView", "testID": "s", "children": [view("tall", json!({"height": 2000}))]},
            {"type": "Button", "testID": "btn", "text": "Go"},
        ]}),
    );
    close(frame(&s, "body").h, 844.0, "body height");
    close(frame(&s, "s").h, 800.0, "scroll height");
    close(frame(&s, "tall").h, 2000.0, "content height");
    close(frame(&s, "btn").y, 800.0, "button y");
}

#[test]
fn padding_counts_once() {
    let s = open(
        json!({"type": "View", "style": {"alignItems": "flex-start"}, "children": [
            view("empty", json!({"padding": 10})),
            {"type": "Text", "testID": "plain", "text": "Hi"},
            {"type": "Text", "testID": "padded", "text": "Hi", "style": {"padding": 20}},
        ]}),
    );
    close(frame(&s, "empty").h, 20.0, "empty view height");
    // Unpadded text keeps a built-in 4px inset; 20px of padding replaces it.
    close(
        frame(&s, "padded").w - frame(&s, "plain").w,
        32.0,
        "extra text width",
    );
    close(
        frame(&s, "padded").h - frame(&s, "plain").h,
        32.0,
        "extra text height",
    );
}

#[test]
fn padded_text_is_painted_inside_its_padding() {
    let s = open(
        json!({"type": "View", "style": {"alignItems": "flex-start"}, "children": [
            {"type": "Text", "testID": "t", "text": "Hi", "style": {"padding": 20, "color": "#ff0000"}},
        ]}),
    );
    let t = frame(&s, "t");
    let ink = red_ink(&s);
    assert!(!ink.is_empty(), "the text is painted");
    for (x, y) in ink {
        assert!(x >= t.x + 19.0 && y >= t.y + 19.0, "ink at {x},{y}");
    }
}

#[test]
fn each_side_of_padding_is_separate_and_the_specific_one_wins() {
    let s = open(
        json!({"type": "View", "style": {"alignItems": "flex-start"}, "children": [
            {"type": "View", "testID": "box", "style": {"padding": 5, "paddingHorizontal": 10, "paddingVertical": 20, "paddingLeft": 30, "paddingTop": 0},
             "children": [view("in", json!({"width": 40, "height": 40}))]},
        ]}),
    );
    close(
        frame(&s, "in").x,
        30.0,
        "paddingLeft beats paddingHorizontal",
    );
    close(frame(&s, "in").y, 0.0, "paddingTop 0 beats paddingVertical");
    close(frame(&s, "box").w, 30.0 + 40.0 + 10.0, "box width");
    close(frame(&s, "box").h, 0.0 + 40.0 + 20.0, "box height");
}

#[test]
fn text_is_measured_and_painted_inside_uneven_padding() {
    let s = open(
        json!({"type": "View", "style": {"alignItems": "flex-start"}, "children": [
            {"type": "Text", "testID": "plain", "text": "Hi"},
            {"type": "Text", "testID": "t", "text": "Hi",
             "style": {"paddingLeft": 40, "paddingBottom": 24, "color": "#ff0000"}},
        ]}),
    );
    let (plain, t) = (frame(&s, "plain"), frame(&s, "t"));
    // The sides without padding keep the built-in 4px inset.
    close(t.w - plain.w, 36.0, "extra width");
    close(t.h - plain.h, 20.0, "extra height");
    let ink = red_ink(&s);
    assert!(!ink.is_empty(), "the text is painted");
    for (x, y) in ink {
        assert!(x >= t.x + 39.0, "ink at x {x}");
        assert!(y >= t.y && y <= t.y + t.h - 23.0, "ink at y {y}");
    }
}

#[test]
fn scroll_content_ends_with_its_bottom_padding() {
    let s = open(json!({"type": "View", "children": [
        {"type": "ScrollView", "testID": "s", "style": {"height": 100, "paddingTop": 10, "paddingBottom": 30},
         "children": [view("tall", json!({"height": 200}))]},
    ]}));
    let scroll = s.surface.nodes.iter().find(|n| n.test_id == "s").unwrap();
    close(scroll.content_h, 240.0, "content height");
}

#[test]
fn align_self_overrides_the_parent_for_one_child() {
    let item =
        |id: &str, align: &str| view(id, json!({"width": 30, "height": 30, "alignSelf": align}));
    let s = open(
        json!({"type": "View", "style": {"alignItems": "center"}, "children": [
            item("start", "flex-start"), item("end", "flex-end"), item("auto", "auto"),
            view("stretch", json!({"height": 30, "alignSelf": "stretch"})),
        ]}),
    );
    close(frame(&s, "start").x, 0.0, "flex-start x");
    close(frame(&s, "end").x, 360.0, "flex-end x");
    close(frame(&s, "auto").x, 180.0, "auto follows the parent");
    close(frame(&s, "stretch").w, 390.0, "stretch width");
}

#[test]
fn a_jsx_source_file_accepts_side_padding_and_align_self() {
    let jsx = r#"
const styles = StyleSheet.create({ row: { paddingHorizontal: 12, paddingTop: 6 } });
export default () => (
  <View><View testID="row" style={[styles.row, { paddingLeft: 20, alignSelf: 'flex-start' }]}><View testID="in" style={{ width: 40, height: 40 }} /></View></View>
);
"#;
    let s = Session::open(
        surface_runtime::load_source("Row.jsx", jsx).unwrap(),
        "phone",
    )
    .expect("screen opens");
    close(frame(&s, "row").w, 20.0 + 40.0 + 12.0, "row width");
    close(frame(&s, "in").x, 20.0, "child x");
    close(frame(&s, "in").y, 6.0, "child y");
}

#[test]
fn wrapped_lines_pack_at_the_start() {
    let item = |id| view(id, json!({"width": 40, "height": 20}));
    let s = open(
        json!({"type": "View", "style": {"flexDirection": "row", "flexWrap": "wrap", "height": 200, "width": 100},
        "children": [item("a"), item("b"), item("c")]}),
    );
    close(frame(&s, "c").y, 20.0, "second line y");
}

#[test]
fn end_and_space_alignment() {
    let item = |id| view(id, json!({"width": 30, "height": 30}));
    let column = |justify: &str| {
        open(
            json!({"type": "View", "style": {"height": 200, "alignItems": "flex-end", "justifyContent": justify},
        "children": [item("a"), item("b")]}),
        )
    };
    let end = column("flex-end");
    close(frame(&end, "a").x, 360.0, "flex-end x");
    close(frame(&end, "a").y, 140.0, "flex-end y");
    close(
        frame(&column("space-around"), "a").y,
        35.0,
        "space-around y",
    );
    close(
        frame(&column("space-evenly"), "a").y,
        140.0 / 3.0,
        "space-evenly y",
    );
}

#[test]
fn offsets_and_margins_accept_negatives_percentages_and_auto() {
    let s = open(
        json!({"type": "View", "style": {"height": 200}, "children": [
            view("badge", json!({"position": "absolute", "top": -8, "right": "-10%", "width": 16, "height": 16})),
            view("auto", json!({"marginLeft": "auto", "width": 16, "height": 16})),
            view("percent", json!({"marginHorizontal": "10%", "marginTop": -4, "height": 16})),
        ]}),
    );
    close(frame(&s, "badge").y, -8.0, "negative top");
    close(
        frame(&s, "badge").x,
        390.0 + 39.0 - 16.0,
        "negative percent right",
    );
    close(frame(&s, "auto").x, 374.0, "auto margin pushes right");
    close(frame(&s, "percent").x, 39.0, "percent margin");
    close(frame(&s, "percent").y, 12.0, "negative margin overlaps");
}

#[test]
fn aspect_ratio_accepts_react_natives_string_forms() {
    for (ratio, height) in [
        (json!(2), 80.0),
        (json!("16/9"), 90.0),
        (json!("16 / 9"), 90.0),
        (json!("2"), 80.0),
    ] {
        let s = open(
            json!({"type": "View", "children": [view("a", json!({"width": 160, "aspectRatio": ratio}))]}),
        );
        close(frame(&s, "a").h, height, &format!("aspectRatio {ratio}"));
    }
}

#[test]
fn a_text_field_shows_its_spec_value_until_the_user_types() {
    let mut s = open(json!({"type": "View", "children": [
        {"type": "TextInput", "testID": "f", "name": "f", "text": "hello"},
    ]}));
    let shown = |s: &Session| match &s
        .surface
        .nodes
        .iter()
        .find(|n| n.test_id == "f")
        .unwrap()
        .widget
    {
        Widget::TextField { value, .. } => value.clone(),
        other => panic!("not a field: {other:?}"),
    };
    assert_eq!(shown(&s), "hello");
    s.act_json(
        &json!({"type": "type", "query": {"testID": "f"}, "text": "bye"}),
        true,
    );
    assert_eq!(shown(&s), "bye");
    let field = s.surface.nodes.iter().find(|n| n.test_id == "f").unwrap();
    assert_eq!(
        field.a11y_label(),
        "bye",
        "the accessible name follows the value"
    );
}

#[test]
fn padded_text_that_wraps_fits_inside_its_frame() {
    let tab = |id: &str, text: &str| json!({"type": "Text", "testID": id, "text": text, "style": {"flex": 1, "padding": 8, "color": "#ff0000"}});
    let s = open(
        json!({"type": "View", "style": {"flexDirection": "row", "padding": 12, "gap": 8},
        "children": [tab("a", "All"), tab("b", "Opening hours now"), tab("c", "Done")]}),
    );
    let b = frame(&s, "b");
    let lowest = red_ink(&s)
        .into_iter()
        .filter(|(x, _)| *x >= b.x && *x <= b.x + b.w)
        .map(|(_, y)| y)
        .fold(0.0, f32::max);
    assert!(lowest > b.y + 25.0, "the label wraps to a second line");
    assert!(
        lowest <= b.y + b.h - 7.0,
        "text ends at {lowest}, frame at {}",
        b.y + b.h
    );
}

#[test]
fn a_caption_that_paints_on_one_line_gets_a_one_line_button() {
    let s = open(json!({"type": "View", "children": [
        {"type": "Button", "testID": "back", "text": "Back", "style": {"width": 72}},
    ]}));
    close(frame(&s, "back").h, 44.0, "button height");
}

#[test]
fn a_row_scrolled_out_of_view_paints_nothing() {
    let s = open(json!({"type": "View", "children": [
        {"type": "ScrollView", "style": {"height": 100}, "children": [
            view("shown", json!({"height": 150})),
            view("hidden", json!({"height": 20, "backgroundColor": "#ff0000"})),
        ]},
    ]}));
    let red = surface_core::Color::rgb(255, 0, 0);
    assert!(surface_core::collect_stamps(&s.surface, 1.0)
        .iter()
        .all(|stamp| stamp.color != red));
}

fn open_app(app: Value) -> Result<Session, String> {
    Session::open(load_app_json(&app.to_string())?, "phone")
}

fn one_label(text_inset: Option<f32>) -> Value {
    let mut app = json!({"name": "T", "entry": "home", "screens": {"home": {"body":
        {"type": "View", "style": {"alignItems": "flex-start"}, "children": [
            {"type": "Text", "testID": "t", "text": "Lago di Braies",
             "style": {"fontSize": 13, "color": "#ff0000"}},
        ]},
    }}});
    if let Some(inset) = text_inset {
        app["text_inset"] = json!(inset);
    }
    app
}

#[test]
fn an_app_can_take_away_the_room_around_its_text() {
    let words = surface_core::font::one_line_width("Lago di Braies", 13.0);
    let line = surface_core::font::line_height(13.0);

    let usual = open_app(one_label(None)).unwrap();
    close(frame(&usual, "t").w, words + 8.0, "usual width");
    close(frame(&usual, "t").h, line + 8.0, "usual height");

    let bare = open_app(one_label(Some(0.0))).unwrap();
    let t = frame(&bare, "t");
    close(t.w, words, "width of the words alone");
    close(t.h, line, "height of one line");
    let left = red_ink(&bare).iter().map(|p| p.0).fold(f32::MAX, f32::min);
    assert!(left < t.x + 3.0, "ink starts at {left}, frame at {}", t.x);
}

#[test]
fn padding_still_counts_when_the_room_around_text_is_gone() {
    let mut app = one_label(Some(0.0));
    app["screens"]["home"]["body"]["children"][0]["style"]["padding"] = json!(10);
    let s = open_app(app).unwrap();
    let line = surface_core::font::line_height(13.0);
    close(frame(&s, "t").h, line + 20.0, "padded height");
}

#[test]
fn a_room_around_text_out_of_range_is_refused() {
    for inset in [-1.0, 65.0] {
        let error = open_app(one_label(Some(inset))).err().expect("refused");
        assert!(error.contains("text_inset"), "{error}");
    }
}

/// `app` in the typeface of an iPhone.
fn apple(mut app: Value) -> Value {
    app["font"] = json!("apple");
    app
}

/// How much the red text of these tests has taken from the white screen.
fn ink(session: &Session) -> u64 {
    let shot = session.screenshot();
    shot.pixels
        .chunks(4)
        .map(|pixel| u64::from(255 - pixel[1]))
        .sum()
}

#[test]
fn an_app_in_an_iphones_typeface_is_drawn_in_it_on_a_mac_and_in_inter_elsewhere() {
    let inter = open_app(one_label(Some(0.0))).unwrap();
    let asked = open_app(apple(one_label(Some(0.0)))).unwrap();
    assert_eq!(inter.screen()["font"], "inter");
    let same = inter.screenshot().pixels == asked.screenshot().pixels;
    if !surface_core::font::APPLE_TEXT {
        assert!(same, "this computer has only Inter");
        assert_eq!(asked.screen()["font"], "inter");
        return;
    }
    assert!(!same, "the words are in another typeface");
    assert_eq!(asked.screen()["font"], "apple");
    // An iPhone's line is 2444/2048 of the font size, and it gives a text a
    // box of its own whole pixels, three to a unit, rounded up.
    let t = frame(&asked, "t");
    let line = 13.0 * 2444.0 / 2048.0;
    assert!(
        t.h >= line && t.h < line + 1.0 / 3.0 + 0.01,
        "height {}",
        t.h
    );
    for side in [t.w, t.h] {
        let pixels = side * 3.0;
        assert!(
            (pixels - pixels.round()).abs() < 0.01,
            "{side} is not whole pixels"
        );
    }
    let ink = red_ink(&asked);
    assert!(!ink.is_empty(), "the words are drawn");
    let inside = |&(x, y): &(f32, f32)| {
        x >= t.x - 1.0 && x <= t.x + t.w + 1.0 && y >= t.y - 1.0 && y <= t.y + t.h + 1.0
    };
    assert!(ink.iter().all(inside), "and stay in their box {t:?}");
}

#[test]
fn an_iphones_typeface_has_every_weight_and_inter_two() {
    let weighing = |font: fn(Value) -> Value, weight: &str| {
        let mut app = font(one_label(Some(0.0)));
        app["screens"]["home"]["body"]["children"][0]["style"]["fontWeight"] = json!(weight);
        ink(&open_app(app).unwrap())
    };
    let inter = |app| app;
    assert!(weighing(inter, "600") > weighing(inter, "400"));
    assert_eq!(weighing(inter, "700"), weighing(inter, "600"));
    assert_eq!(weighing(inter, "bold"), weighing(inter, "600"));
    if surface_core::font::APPLE_TEXT {
        let steps =
            ["200", "400", "500", "600", "700", "900"].map(|weight| weighing(apple, weight));
        assert!(steps.windows(2).all(|pair| pair[0] < pair[1]), "{steps:?}");
        assert_eq!(weighing(apple, "bold"), weighing(apple, "700"));
    }
}

#[test]
fn text_in_an_iphones_typeface_wraps_inside_its_box() {
    if !surface_core::font::APPLE_TEXT {
        return;
    }
    let words = "Early light on the lake, before the boats go out";
    let mut app = apple(one_label(Some(0.0)));
    let label = &mut app["screens"]["home"]["body"]["children"][0];
    label["text"] = json!(words);
    label["style"]["width"] = json!(120);
    let s = open_app(app).unwrap();
    let t = frame(&s, "t");
    let line = 13.0 * 2444.0 / 2048.0;
    let lines = (t.h / line).round();
    assert!(
        lines >= 3.0,
        "{words:?} takes several lines in 120 units, not {lines}"
    );
    close(t.h, lines * line, "as tall as its lines");
    let right = red_ink(&s).iter().map(|p| p.0).fold(0.0, f32::max);
    assert!(right <= t.x + 120.0, "ink reaches {right}, past the box");
}

#[test]
fn an_emoji_in_an_iphones_typeface_keeps_its_own_colours() {
    if !surface_core::font::APPLE_TEXT {
        return;
    }
    let mut app = apple(one_label(Some(0.0)));
    app["screens"]["home"]["body"]["children"][0]["text"] = json!("\u{1F600}");
    let shot = open_app(app).unwrap().screenshot();
    let yellow = |pixel: &[u8]| pixel[0] > 200 && pixel[1] > 150 && pixel[2] < 120;
    assert!(
        shot.pixels.chunks(4).any(yellow),
        "the face is yellow, not the text's red"
    );
}

#[test]
fn a_typeface_surface_does_not_know_is_refused() {
    let mut app = one_label(None);
    app["font"] = json!("comic");
    let error = open_app(app).err().expect("refused");
    assert!(error.contains("font") && error.contains("comic"), "{error}");
}

#[test]
fn with_both_sizes_the_one_along_the_parent_stays_and_the_ratio_sets_the_other() {
    // Measured on a phone: React Native gives a bundled 1080x720 photo styled
    // `width: "100%", aspectRatio: 1` its own height, and the ratio then makes
    // it as wide as it is tall, past the edge of the screen.
    let photo = json!({"type": "Image", "testID": "photo",
        "style": {"width": "100%", "height": 720, "aspectRatio": 1}});
    let column = open(json!({"type": "ScrollView", "children": [
        {"type": "View", "children": [photo.clone()]},
    ]}));
    close(frame(&column, "photo").w, 720.0, "width in a column");
    close(frame(&column, "photo").h, 720.0, "height in a column");

    let row = open(
        json!({"type": "View", "style": {"flexDirection": "row"}, "children": [
            {"type": "View", "testID": "box", "style": {"width": 100, "height": 50, "aspectRatio": 2}},
        ]}),
    );
    close(frame(&row, "box").w, 100.0, "width in a row");
    close(frame(&row, "box").h, 50.0, "height in a row");
    let row = open(
        json!({"type": "View", "style": {"flexDirection": "row"}, "children": [
            {"type": "View", "testID": "box", "style": {"width": 100, "height": 80, "aspectRatio": 1}},
        ]}),
    );
    close(frame(&row, "box").w, 100.0, "width in a row");
    close(
        frame(&row, "box").h,
        100.0,
        "height from the ratio in a row",
    );
}

/// A screen drawn on a phone's pixels, `pixels` of them to a unit, on white.
fn open_on(pixels: Option<u8>, children: Value) -> Session {
    let body = json!({"type": "View", "children": children,
        "style": {"flex": 1, "backgroundColor": "#ffffff"}});
    let mut app = json!({"name": "T", "entry": "home", "screens": {"home": {"body": body}}});
    if let Some(pixels) = pixels {
        app["pixels"] = json!(pixels);
    }
    open_app(app).expect("screen opens")
}

fn painted(session: &Session, x: i32, y: i32) -> surface_core::Color {
    surface_core::paint(&session.surface, 1.0)
        .pixel(x, y)
        .unwrap()
}

fn near(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() < 0.01,
        "{what}: got {actual}, expected {expected}"
    );
}

#[test]
fn a_phones_pixels_must_be_a_count_surface_can_draw() {
    for pixels in [0, 5] {
        let mut app = one_label(None);
        app["pixels"] = json!(pixels);
        let refused = open_app(app).err().expect("refused");
        assert!(refused.contains("pixels"), "{refused}");
    }
    let mut app = one_label(None);
    app["pixels"] = json!(3);
    assert!(open_app(app).is_ok());
}

#[test]
fn boxes_sit_on_the_phones_pixels_where_react_native_puts_them() {
    // Measured on an iPhone with 3 pixels to a unit: React Native moves a
    // box's place in its parent to the nearest pixel, a half going up, and
    // makes it as wide as lies between its two edges once both are on a pixel.
    let row = json!([{"type": "View", "children": [
            view("a", json!({"width": 44, "height": 44})),
            view("b", json!({"width": 50.5, "height": 44})),
            view("c", json!({"width": 71, "height": 29})),
        ],
        "style": {"flexDirection": "row", "alignItems": "center", "gap": 9.5,
            "marginHorizontal": 12.4, "marginTop": 34.9}}]);
    let phone = open_on(Some(3), row.clone());
    near(frame(&phone, "a").x, 37.0 / 3.0, "first box, left");
    near(frame(&phone, "a").w, 132.0 / 3.0, "first box, width");
    near(frame(&phone, "b").x, 198.0 / 3.0, "second box, left");
    near(frame(&phone, "b").w, 151.0 / 3.0, "second box, width");
    near(frame(&phone, "c").y, 128.0 / 3.0, "low box, top");
    near(frame(&phone, "c").h, 87.0 / 3.0, "low box, height");

    let plain = open_on(None, row);
    near(frame(&plain, "b").x, 65.9, "second box, left, as laid out");
    near(frame(&plain, "c").y, 42.4, "low box, top, as laid out");
}

#[test]
fn a_border_takes_room_in_its_box() {
    // Measured on an iPhone: of four boxes sharing a row, the one with a
    // border 2 thick is 4 wider, because a box is never narrower than its border.
    let share = |id: &str, more: Value| {
        let mut style = json!({"flex": 1});
        style
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        view(id, style)
    };
    let s = open_on(
        None,
        json!([{"type": "View", "children": [
            share("a", json!({})),
            share("b", json!({})),
            share("c", json!({})),
            share("d", json!({"borderWidth": 2, "borderColor": "#111111"})),
        ],
        "style": {"flexDirection": "row", "gap": 7, "marginHorizontal": 11, "height": 61}}]),
    );
    near(frame(&s, "a").w, 85.75, "plain box");
    near(frame(&s, "d").w, 89.75, "bordered box");

    let label = open_on(
        None,
        json!([{"type": "Text", "testID": "t", "text": "Lago",
        "style": {"borderWidth": 6, "borderColor": "#111111", "color": "#ff0000",
            "fontSize": 13, "alignSelf": "flex-start"}}]),
    );
    let left = red_ink(&label).iter().map(|p| p.0).fold(f32::MAX, f32::min);
    assert!(left >= 6.0, "the words start at {left}, inside the border");
    let words = surface_core::font::one_line_width("Lago", 13.0);
    assert!(
        frame(&label, "t").w >= words + 12.0,
        "the box holds its border and its words"
    );
}

#[test]
fn what_sticks_out_of_a_view_shows_unless_the_view_cuts_or_scrolls() {
    let tall = json!([view(
        "tall",
        json!({"height": 60, "backgroundColor": "#ff0000"})
    )]);
    let holder = |kind: &str| {
        json!([{"type": kind, "children": tall.clone(),
        "style": {"height": 20, "flexGrow": 0}}])
    };
    let view = open_on(None, holder("View"));
    assert!(
        red_ink(&view).iter().any(|p| p.1 >= 40.0),
        "the box shows below its holder"
    );
    let scroll = open_on(None, holder("ScrollView"));
    assert!(
        !red_ink(&scroll).is_empty(),
        "the box shows inside the scroll view"
    );
    assert!(
        red_ink(&scroll).iter().all(|p| p.1 < 20.0),
        "and nowhere below it"
    );

    let mut cutting = holder("View");
    cutting[0]["style"]["overflow"] = json!("hidden");
    let cut = open_on(None, cutting);
    assert!(
        !red_ink(&cut).is_empty(),
        "the box shows inside a view that cuts"
    );
    assert!(
        red_ink(&cut).iter().all(|p| p.1 < 20.0),
        "and nowhere below it"
    );

    let mut wrong = holder("View");
    wrong[0]["style"]["overflow"] = json!("sideways");
    let app = json!({"name": "T", "entry": "home", "screens": {"home": {"body": wrong[0]}}});
    assert!(open_app(app).err().expect("refused").contains("overflow"));
}

#[test]
fn a_third_of_a_unit_is_one_of_the_phones_pixels() {
    let line = json!([view(
        "line",
        json!({"height": 0.3333, "backgroundColor": "#000000"})
    )]);
    // One of the three phone pixels in Surface's pixel is black.
    let phone = painted(&open_on(Some(3), line.clone()), 5, 0);
    assert!((168..=172).contains(&phone.r), "a third black: {phone:?}");
    // Surface's own pixels colour every pixel the line touches.
    assert_eq!(painted(&open_on(None, line), 5, 0).r, 0);
}

#[test]
fn a_border_is_a_whole_number_of_the_phones_pixels_thick() {
    // Measured on an iPhone: a border 1.5 thick is 5 of its 3 pixels to a
    // unit, not 4.5, so the second pixel is two parts border and one part box.
    let boxed = json!([view(
        "box",
        json!({"width": 30, "height": 30, "borderWidth": 1.5,
        "borderColor": "#000000", "backgroundColor": "#ffffff"})
    )]);
    let phone = open_on(Some(3), boxed.clone());
    assert_eq!(painted(&phone, 0, 15).r, 0);
    let second = painted(&phone, 1, 15).r;
    assert!((83..=87).contains(&second), "two thirds border: {second}");
    assert_eq!(painted(&phone, 2, 15).r, 255);
    let plain = painted(&open_on(None, boxed), 1, 15).r;
    assert!(
        (125..=130).contains(&plain),
        "half border as laid out: {plain}"
    );
}

#[test]
fn a_border_over_a_background_keeps_a_clean_edge_between_the_phones_pixels() {
    // The box starts one phone pixel in, so Surface's first pixel is a third
    // screen and two thirds border. The dark background under the border
    // must not show through it there.
    let boxed = json!([view(
        "box",
        json!({"width": 30, "height": 30, "marginLeft": 0.3333,
        "borderWidth": 3, "borderColor": "#ffff00", "backgroundColor": "#000000"})
    )]);
    let edge = painted(&open_on(Some(3), boxed), 0, 15);
    assert!(edge.r >= 250 && edge.g >= 250, "yellow on white: {edge:?}");
    assert!((83..=87).contains(&edge.b), "two thirds yellow: {edge:?}");
}

#[test]
fn a_picture_is_taken_from_between_its_pixels_as_a_phone_takes_it() {
    // A picture of one black and one white pixel, shown 6 wide. A phone with
    // 3 pixels to a unit fades from the middle of one to the middle of the
    // other; Surface's own pixels switch from black to white half way.
    let picture = json!([{"type": "Image", "testID": "p", "src": "none",
        "style": {"width": 6, "height": 3}}]);
    let shown = |pixels: Option<u8>| {
        let mut session = open_on(pixels, picture.clone());
        let mut two = surface_core::Frame::new(2, 1, surface_core::Color::rgb(0, 0, 0));
        two.pixels[4..8].copy_from_slice(&[255, 255, 255, 255]);
        let node = session.surface.nodes.iter_mut().find(|n| n.test_id == "p");
        node.expect("the picture").image = Some(std::sync::Arc::new(two));
        [2, 3].map(|x| painted(&session, x, 1).r)
    };
    let [third, fourth] = shown(Some(3));
    assert!((83..=87).contains(&third), "a third of the way: {third}");
    assert!(
        (168..=172).contains(&fourth),
        "two thirds of the way: {fourth}"
    );
    assert_eq!(shown(None), [0, 255]);
}

#[test]
fn a_jsx_screen_keeps_its_margins() {
    let source = r#"<View>
        <View testID="a" style={{ height: 20 }}/>
        <View testID="b" style={{ height: 20, marginTop: 30, marginLeft: 7 }}/>
    </View>"#;
    let s = Session::open(load_source("A.jsx", source).unwrap(), "phone").expect("screen opens");
    let (a, b) = (frame(&s, "a"), frame(&s, "b"));
    close(b.y - a.y, 50.0, "20 high and 30 below");
    close(b.x - a.x, 7.0, "left margin");
}

#[test]
fn reversed_directions_lay_out_from_the_other_end() {
    let three = |style: Value| {
        let child = |id| view(id, json!({"width": 100, "height": 20}));
        let children = [child("a"), child("b"), child("c")];
        let mut outer = view("outer", style);
        outer["children"] = json!(children);
        let s = open(outer);
        ["a", "b", "c"].map(|id| (frame(&s, id).x, frame(&s, id).y))
    };
    let row = three(json!({"flexDirection": "row-reverse", "width": 390}));
    assert_eq!(row, [(290.0, 0.0), (190.0, 0.0), (90.0, 0.0)]);
    let column = three(json!({"flexDirection": "column-reverse", "height": 100}));
    assert_eq!(column, [(0.0, 80.0), (0.0, 60.0), (0.0, 40.0)]);
    let wrap = three(json!({"flexDirection": "row", "flexWrap": "wrap-reverse", "width": 250}));
    assert_eq!(wrap, [(0.0, 20.0), (100.0, 20.0), (0.0, 0.0)]);
}

#[test]
fn a_held_press_shows_the_pressed_look_until_the_next_action() {
    let source = r##"<View><Pressable testID="go" onPress="go:Screen" style={({pressed}) =>
        [{height: 60, backgroundColor: "#ffffff"}, pressed && {backgroundColor: "#ff0000"}]}>
        <Text>Go</Text></Pressable></View>"##;
    let app = load_source("Home.tsx", source).unwrap();
    let mut s = Session::open(app, "phone").unwrap();
    let red = |s: &Session| {
        let at = frame(s, "go");
        let shot = surface_core::paint(&s.surface, 1.0);
        shot.pixel(at.x as i32 + 200, at.y as i32 + 30).unwrap().g == 0
    };
    assert!(!red(&s));
    let press = json!({"type": "press", "query": {"testID": "go"}});
    let report = s.act_json(&press, true);
    assert!(report.ok, "{}", report.detail);
    assert_eq!(report.nav.len(), 1, "it is held, not tapped");
    assert!(red(&s));
    assert!(s.act_json(&json!({"type": "wait", "frames": 2}), true).ok);
    assert!(red(&s), "waiting does not let go");
    let memory = json!({"type": "memory", "key": "k", "value": 1});
    assert!(s.act_json(&memory, true).ok);
    assert!(!red(&s));
    let nobody = json!({"type": "press", "query": {"testID": "none"}});
    assert!(!s.act_json(&nobody, true).ok);
}
