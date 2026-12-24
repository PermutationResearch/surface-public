//! What a React Native screen opened as an iPhone's needs of Surface. The
//! numbers come from iOS 26.5 in Xcode's Simulator. See rn-host/IOS.md.

use serde_json::{json, Value};
use surface_core::Frame;
use surface_runtime::{load_app_json, Session};

fn open(children: Value, plain: bool) -> Session {
    let app = json!({"name": "t", "entry": "home", "text_inset": 0, "font": "apple", "pixels": 3,
        "plain_fields": plain, "screens": {"home": {"body":
            {"type": "View", "style": {"flex": 1, "backgroundColor": "#ffffff"}, "children": children}}}});
    Session::open(load_app_json(&app.to_string()).unwrap(), "phone").unwrap()
}

fn find(node: &Value, id: &str) -> Option<Value> {
    if node["testID"] == id {
        return Some(node["frame"].clone());
    }
    node["children"]
        .as_array()?
        .iter()
        .find_map(|child| find(child, id))
}

fn frame(session: &Session, id: &str) -> [f64; 4] {
    let frame = find(&session.tree_json(), id).expect("on screen");
    ["x", "y", "w", "h"].map(|side| (frame[side].as_f64().unwrap() * 100.0).round() / 100.0)
}

fn pixel(picture: &Frame, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * picture.width + x) * 4) as usize;
    picture.pixels[at..at + 3].try_into().unwrap()
}

/// The rows with ink in them, and the first and last column of it.
fn ink(picture: &Frame, rows: std::ops::Range<u32>) -> (u32, u32) {
    let columns: Vec<u32> = rows
        .flat_map(|y| (0..picture.width).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(picture, x, y)[0] < 200)
        .map(|(x, _)| x)
        .collect();
    (
        *columns.iter().min().unwrap(),
        *columns.iter().max().unwrap(),
    )
}

#[test]
fn least_and_most_sizes_hold() {
    let s = open(
        json!([{"type": "View", "testID": "a", "style": {"width": 200, "maxWidth": 90, "minHeight": 30}},
               {"type": "View", "testID": "b", "style": {"height": 80, "maxHeight": "5%", "minWidth": 12, "width": 4}}]),
        true,
    );
    assert_eq!(frame(&s, "a"), [0.0, 0.0, 90.0, 30.0]);
    assert_eq!(frame(&s, "b")[2..], [12.0, 42.33]);
}

#[test]
fn a_higher_z_index_is_drawn_over_and_touched_first() {
    let s = open(
        json!([{"type": "View", "testID": "low", "style": {"width": 40, "height": 40, "backgroundColor": "#ff0000", "zIndex": 2}},
               {"type": "View", "testID": "high", "style": {"position": "absolute", "top": 0, "left": 0, "width": 40, "height": 40, "backgroundColor": "#0000ff"}}]),
        true,
    );
    assert_eq!(pixel(&s.screenshot(), 20, 20), [255, 0, 0]);

    use surface_core::{hit_test, layout, AxisSize, Edges, Node, Position, Surface, Widget};
    let mut tree = Surface::new(40.0, 40.0);
    let mut ids = [2, 0].map(|z| {
        let mut node = Node::new(Widget::View);
        node.style.position = Position::Absolute;
        node.style.inset = Edges::all(AxisSize::Px(0.0));
        node.style.z_index = z;
        tree.add(0, node)
    });
    layout(&mut tree);
    assert_eq!(hit_test(&tree, 20.0, 20.0), Some(ids[0]));
    ids.iter().for_each(|&id| tree.nodes[id].style.z_index = 0);
    ids.reverse();
    assert_eq!(hit_test(&tree, 20.0, 20.0), Some(ids[0]));
}

#[test]
fn opacity_fades_a_view_and_what_is_in_it() {
    let s = open(
        json!([{"type": "View", "style": {"opacity": 0.5, "width": 40, "height": 40}, "children":
            [{"type": "View", "style": {"width": 40, "height": 40, "backgroundColor": "#000000"}}]}]),
        true,
    );
    assert!((126..=128).contains(&pixel(&s.screenshot(), 20, 20)[0]));
}

#[test]
fn a_border_on_one_side_takes_room_and_shows_there_only() {
    let s = open(
        json!([{"type": "View", "testID": "row", "style": {"borderBottomWidth": 1, "borderColor": "#000000"},
                "children": [{"type": "View", "style": {"height": 20}}]}]),
        true,
    );
    assert_eq!(frame(&s, "row")[3], 21.0);
    let picture = s.screenshot();
    assert_eq!(pixel(&picture, 100, 20), [0, 0, 0]);
    assert_eq!(pixel(&picture, 100, 0), [255, 255, 255]);
    assert_eq!(pixel(&picture, 0, 10), [255, 255, 255]);
}

#[test]
fn a_text_on_the_right_ends_there_and_one_held_to_a_line_is_cut() {
    let words = "The quick brown fox jumps over the lazy dog and then keeps on running";
    let s = open(
        json!([{"type": "Text", "text": "End", "style": {"color": "#000000", "textAlign": "right", "height": 30}},
               {"type": "Text", "testID": "cut", "text": words, "style": {"color": "#000000", "width": 120, "maxLines": 1}},
               {"type": "Text", "testID": "all", "text": words, "style": {"color": "#000000", "width": 120, "maxLines": 0}}]),
        true,
    );
    assert!(ink(&s.screenshot(), 0..30).0 > 350);
    assert!(frame(&s, "cut")[3] < 21.0);
    assert!(frame(&s, "all")[3] > 60.0);
}

#[test]
fn a_plain_field_has_no_look_of_its_own() {
    let field = json!([{"type": "TextInput", "name": "f", "style": {"height": 40}}]);
    assert_eq!(
        pixel(&open(field.clone(), true).screenshot(), 100, 0),
        [255; 3]
    );
    assert_ne!(pixel(&open(field, false).screenshot(), 100, 0), [255; 3]);
}

#[test]
fn a_contained_picture_leaves_the_background_beside_it() {
    // The app's picture folder is fixed for the whole process, so the drawing
    // is checked on the tree itself.
    use surface_core::{layout, paint, AxisSize, Color, Node, Surface, Widget};
    let mut s = Surface::new(60.0, 20.0);
    let mut node = Node::new(Widget::Image {
        src: String::new(),
        w: 60.0,
        h: 20.0,
    });
    node.image = Some(std::sync::Arc::new(Frame {
        width: 2,
        height: 2,
        pixels: [9, 9, 9, 255].repeat(4),
    }));
    node.style.background = Some(Color::rgb(255, 255, 255));
    node.style.height = AxisSize::Px(20.0);
    node.style.fit = surface_core::Fit::Contain;
    s.add(0, node);
    layout(&mut s);
    let picture = paint(&s, 1.0);
    assert_eq!(pixel(&picture, 30, 10), [9, 9, 9]);
    assert_eq!(pixel(&picture, 5, 10), [255, 255, 255]);
}

/// iOS rounds a text with a line height up to its next pixel, always.
#[cfg(target_os = "macos")]
#[test]
fn a_line_height_takes_the_next_phone_pixel() {
    let text = |tall: f64| json!([{"type": "Text", "testID": "t", "text": "One line", "style": {"fontSize": 13, "lineHeight": tall}}]);
    for (tall, box_height) in [(16.0, 16.33), (19.0, 19.33), (20.5, 20.67), (26.0, 26.33)] {
        assert_eq!(
            frame(&open(text(tall), true), "t")[3],
            box_height,
            "line height {tall}"
        );
    }
}

/// In the middle of a taller row a box goes to the nearest pixel and a text to
/// the one above: 1.83 units down is 1.67 for a text and 2 for a box.
#[cfg(target_os = "macos")]
#[test]
fn a_text_between_two_pixels_goes_up() {
    let s = open(
        json!([{"type": "View", "style": {"flexDirection": "row", "alignItems": "center", "height": 19.333333}, "children": [
            {"type": "Text", "testID": "text", "text": "09:41", "style": {"fontSize": 13}},
            {"type": "View", "testID": "box", "style": {"width": 9, "height": 15.666667}}]}]),
        true,
    );
    assert_eq!((frame(&s, "text")[1], frame(&s, "box")[1]), (1.67, 2.0));
}

/// Two flicks recorded frame by frame in a `UIScrollView`: 322.8 units in
/// 200 ms came to rest 1094.7 units on, and 107.6 in 150 ms another 437.0.
#[test]
fn a_flick_rests_where_an_iphone_does() {
    for (moved, ms, rest) in [(322.8, 200, 1094.7), (107.6, 150, 437.0)] {
        let mut s = open(
            json!([{"type": "ScrollView", "testID": "list", "style": {"flex": 1}, "children":
                [{"type": "View", "testID": "long", "style": {"height": 20000}}]}]),
            true,
        );
        let swipe =
            json!({"type": "swipe", "from": [200, 600], "to": [200, 600.0 - moved], "ms": ms});
        assert!(s.act_json(&swipe, true).ok);
        let off = -frame(&s, "long")[1];
        assert!((off - rest).abs() / rest < 0.04, "{off} against {rest}");
    }
}
