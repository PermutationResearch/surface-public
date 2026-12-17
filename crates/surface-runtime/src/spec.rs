//! Element-tree package. JSON is the IR. JSX and a SwiftUI subset lower into it.
//! A Kotlin file does not run here: it becomes a named stub so the missing
//! parser shows up in the session log.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::keyboard::{AvoidSpec, KeyboardSpec, Taps};
use crate::syntax::{parse_jsx, parse_swiftui};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSpec {
    pub name: String,
    pub entry: String,
    #[serde(default)]
    pub screens: Map<String, Value>,
    #[serde(default)]
    pub seed: Value,
    /// Room every `Text` keeps around its words, in place of Surface's own 4.
    /// A React Native screen sends 0, because a phone's `Text` keeps none.
    #[serde(default, alias = "textInset", skip_serializing_if = "Option::is_none")]
    pub text_inset: Option<f32>,
    /// Whose typeface the app's text is in. `"apple"` is an iPhone's, measured
    /// and drawn by the Mac's own text engine, so only a Mac shows it. On other
    /// computers, and without it, the text is in Surface's Inter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// How many pixels the phone being matched has to a unit: 3 for an
    /// iPhone. Boxes, corners and pictures are placed on those pixels, as the
    /// phone places them, and averaged down to Surface's one. Without it, or
    /// with 1, they are drawn on Surface's own pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<u8>,
    /// Text fields have no look of their own, as on a phone: the app's style is
    /// all there is. Without it Surface gives them a background and a border.
    #[serde(
        default,
        alias = "plainFields",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub plain_fields: bool,
    /// The `name` of the field that has the focus when the app opens.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub focus: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScreenSpec {
    #[serde(default)]
    pub chrome: Option<ChromeSpec>,
    pub body: NodeSpec,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChromeSpec {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub back: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NodeSpec {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub style: StyleSpec,
    /// Resting `Pressable` style is `style`. This is the `pressed ?` branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressed_style: Option<StyleSpec>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, alias = "testID")]
    pub test_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default)]
    pub src: String,
    #[serde(default, alias = "repeatFrom")]
    pub repeat_from: String,
    #[serde(default, alias = "onPress")]
    pub on_press: Option<PressSpec>,
    /// The phone's keyboard this field brings up when it gets the focus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<KeyboardSpec>,
    /// What a touch in this scroll view does to a keyboard that is up.
    #[serde(
        default,
        alias = "keyboardTaps",
        skip_serializing_if = "Option::is_none"
    )]
    pub keyboard_taps: Option<Taps>,
    /// Dragging this scroll view puts the keyboard away.
    #[serde(
        default,
        alias = "dragHidesKeyboard",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub drag_hides_keyboard: bool,
    /// This view makes room for the keyboard.
    #[serde(
        default,
        alias = "avoidKeyboard",
        skip_serializing_if = "Option::is_none"
    )]
    pub avoid_keyboard: Option<AvoidSpec>,
    #[serde(default)]
    pub children: Vec<NodeSpec>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PressSpec {
    #[serde(default)]
    pub go: String,
    #[serde(default)]
    pub param: String,
    #[serde(default)]
    pub back: bool,
    #[serde(default)]
    pub submit: Vec<String>,
    #[serde(default)]
    pub send: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StyleSpec {
    #[serde(default, alias = "flexDirection")]
    pub flex_direction: Option<String>,
    #[serde(default)]
    pub flex: Option<f32>,
    #[serde(default)]
    pub padding: Option<f32>,
    #[serde(
        default,
        alias = "paddingHorizontal",
        skip_serializing_if = "Option::is_none"
    )]
    pub padding_horizontal: Option<f32>,
    #[serde(
        default,
        alias = "paddingVertical",
        skip_serializing_if = "Option::is_none"
    )]
    pub padding_vertical: Option<f32>,
    #[serde(default, alias = "paddingTop", skip_serializing_if = "Option::is_none")]
    pub padding_top: Option<f32>,
    #[serde(
        default,
        alias = "paddingRight",
        skip_serializing_if = "Option::is_none"
    )]
    pub padding_right: Option<f32>,
    #[serde(
        default,
        alias = "paddingBottom",
        skip_serializing_if = "Option::is_none"
    )]
    pub padding_bottom: Option<f32>,
    #[serde(
        default,
        alias = "paddingLeft",
        skip_serializing_if = "Option::is_none"
    )]
    pub padding_left: Option<f32>,
    #[serde(default)]
    pub gap: Option<f32>,
    #[serde(default, alias = "backgroundColor")]
    pub background_color: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default, alias = "fontSize")]
    pub font_size: Option<f32>,
    #[serde(default)]
    pub width: Option<Value>,
    #[serde(default)]
    pub height: Option<Value>,
    #[serde(default, alias = "alignItems")]
    pub align_items: Option<String>,
    #[serde(default, alias = "alignSelf", skip_serializing_if = "Option::is_none")]
    pub align_self: Option<String>,
    #[serde(default, alias = "justifyContent")]
    pub justify_content: Option<String>,
    #[serde(default, alias = "flexWrap", skip_serializing_if = "Option::is_none")]
    pub flex_wrap: Option<String>,
    #[serde(default, alias = "flexGrow", skip_serializing_if = "Option::is_none")]
    pub flex_grow: Option<f32>,
    #[serde(default, alias = "flexShrink", skip_serializing_if = "Option::is_none")]
    pub flex_shrink: Option<f32>,
    #[serde(default, alias = "flexBasis", skip_serializing_if = "Option::is_none")]
    pub flex_basis: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<Value>,
    #[serde(default, alias = "marginTop", skip_serializing_if = "Option::is_none")]
    pub margin_top: Option<Value>,
    #[serde(
        default,
        alias = "marginRight",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_right: Option<Value>,
    #[serde(
        default,
        alias = "marginBottom",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_bottom: Option<Value>,
    #[serde(default, alias = "marginLeft", skip_serializing_if = "Option::is_none")]
    pub margin_left: Option<Value>,
    #[serde(
        default,
        alias = "marginHorizontal",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_horizontal: Option<Value>,
    #[serde(
        default,
        alias = "marginVertical",
        skip_serializing_if = "Option::is_none"
    )]
    pub margin_vertical: Option<Value>,
    #[serde(
        default,
        alias = "aspectRatio",
        skip_serializing_if = "Option::is_none"
    )]
    pub aspect_ratio: Option<Value>,
    #[serde(
        default,
        alias = "borderRadius",
        skip_serializing_if = "Option::is_none"
    )]
    pub border_radius: Option<f32>,
    #[serde(
        default,
        alias = "borderWidth",
        skip_serializing_if = "Option::is_none"
    )]
    pub border_width: Option<f32>,
    #[serde(
        default,
        alias = "borderColor",
        skip_serializing_if = "Option::is_none"
    )]
    pub border_color: Option<String>,
    /// `"bold"` or a number, 400 being regular. Inter draws 600 and up semi-bold
    /// and the rest regular. Apple's typeface has every step.
    #[serde(default, alias = "fontWeight", skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<Value>,
    #[serde(default, alias = "textAlign", skip_serializing_if = "Option::is_none")]
    pub text_align: Option<String>,
    #[serde(default, alias = "minWidth", skip_serializing_if = "Option::is_none")]
    pub min_width: Option<Value>,
    #[serde(default, alias = "minHeight", skip_serializing_if = "Option::is_none")]
    pub min_height: Option<Value>,
    #[serde(default, alias = "maxWidth", skip_serializing_if = "Option::is_none")]
    pub max_width: Option<Value>,
    #[serde(default, alias = "maxHeight", skip_serializing_if = "Option::is_none")]
    pub max_height: Option<Value>,
    #[serde(default, alias = "lineHeight", skip_serializing_if = "Option::is_none")]
    pub line_height: Option<f32>,
    #[serde(default, alias = "maxLines", skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, alias = "zIndex", skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    #[serde(
        default,
        alias = "borderTopWidth",
        skip_serializing_if = "Option::is_none"
    )]
    pub border_top_width: Option<f32>,
    #[serde(
        default,
        alias = "borderRightWidth",
        skip_serializing_if = "Option::is_none"
    )]
    pub border_right_width: Option<f32>,
    #[serde(
        default,
        alias = "borderBottomWidth",
        skip_serializing_if = "Option::is_none"
    )]
    pub border_bottom_width: Option<f32>,
    #[serde(
        default,
        alias = "borderLeftWidth",
        skip_serializing_if = "Option::is_none"
    )]
    pub border_left_width: Option<f32>,
    /// `"contain"` shows the whole picture. Without it the picture covers its box.
    #[serde(default, alias = "resizeMode", skip_serializing_if = "Option::is_none")]
    pub resize_mode: Option<String>,
    /// `"hidden"` cuts off what sticks out of the box, and so does `"scroll"`,
    /// as on a phone's plain view. `"visible"`, the usual, lets it show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub hz: u32,
}

pub fn device(name: &str) -> Device {
    match name {
        "narrow" => Device {
            name: "narrow".into(),
            width: 320.0,
            height: 568.0,
            hz: 60,
        },
        "tablet" => Device {
            name: "tablet".into(),
            width: 768.0,
            height: 1024.0,
            hz: 60,
        },
        "phone120" => Device {
            name: "phone120".into(),
            width: 390.0,
            height: 844.0,
            hz: 120,
        },
        _ => Device {
            name: "phone".into(),
            width: 390.0,
            height: 844.0,
            hz: 60,
        },
    }
}

pub fn load_app_json(text: &str) -> Result<AppSpec, String> {
    let value: Value = serde_json::from_str(text).map_err(|err| err.to_string())?;
    normalize_app(value)
}

pub fn load_source(filename: &str, text: &str) -> Result<AppSpec, String> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".json") {
        return load_app_json(text);
    }
    if lower.ends_with(".kt") || lower.ends_with(".kts") {
        let body = NodeSpec {
            kind: "Compose".into(),
            label: "Kotlin Compose parser".into(),
            ..Default::default()
        };
        return Ok(single_screen("Compose", body));
    }
    let body = if lower.ends_with(".swift") {
        parse_swiftui(text)?
    } else {
        parse_jsx(text)?
    };
    Ok(single_screen("Screen", body))
}

pub fn condo_app() -> AppSpec {
    load_app_json(include_str!("../../../examples/condo/app.json")).expect("condo app json")
}

pub fn condo_script() -> Value {
    serde_json::from_str(include_str!("../../../examples/condo/check-ticket.json"))
        .expect("condo script")
}

fn single_screen(name: &str, body: NodeSpec) -> AppSpec {
    let mut screens = Map::new();
    screens.insert(
        name.into(),
        serde_json::to_value(ScreenSpec { chrome: None, body }).unwrap(),
    );
    AppSpec {
        name: name.into(),
        entry: name.into(),
        screens,
        seed: Value::Object(Map::new()),
        text_inset: None,
        font: None,
        pixels: None,
        plain_fields: false,
        focus: String::new(),
    }
}

/// The typefaces an app can ask for.
const FONTS: [&str; 2] = ["inter", "apple"];

fn normalize_app(value: Value) -> Result<AppSpec, String> {
    let mut app: AppSpec = serde_json::from_value(value).map_err(|err| err.to_string())?;
    if app.entry.is_empty() {
        app.entry = "home".into();
    }
    if !app.seed.is_object() {
        app.seed = Value::Object(Map::new());
    }
    if app
        .text_inset
        .is_some_and(|inset| !(0.0..=64.0).contains(&inset))
    {
        return Err("text_inset must be between 0 and 64".into());
    }
    if app.pixels.is_some_and(|pixels| !(1..=4).contains(&pixels)) {
        return Err("pixels must be between 1 and 4".into());
    }
    if let Some(font) = app.font.as_deref().filter(|font| !FONTS.contains(font)) {
        return Err(format!(
            "font must be one of {}, not {font}",
            FONTS.join(", ")
        ));
    }
    Ok(app)
}

pub fn screen_spec(app: &AppSpec, name: &str) -> Result<ScreenSpec, String> {
    let raw = app
        .screens
        .get(name)
        .ok_or_else(|| format!("unknown screen {name}"))?;
    serde_json::from_value(raw.clone()).map_err(|err| err.to_string())
}
