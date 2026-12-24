//! Lower a screen spec into a retained surface. Unknown component names become
//! stub nodes and are returned so the session can log them once.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use surface_core::{AxisSize, Direction, Fit, Node, Style, Surface, Widget, ACCENT, INK, PAPER};

use crate::keyboard::Rules;
use crate::spec::{screen_spec, AppSpec, NodeSpec, PressSpec, StyleSpec};

pub struct Built {
    pub surface: Surface,
    pub missing: Vec<String>,
    pub keyboard: Rules,
}

/// What is gathered on the way through the spec, besides the nodes.
#[derive(Default)]
struct Found {
    missing: Vec<String>,
    keyboard: Rules,
}

#[derive(Clone)]
struct Ctx<'a> {
    storage: &'a Map<String, Value>,
    fields: &'a BTreeMap<String, String>,
    param: &'a str,
    item: Option<&'a Value>,
    /// The app's own room around the words of a `Text`, when it sets one.
    text_inset: Option<f32>,
    /// The node that a finger is on, by its place in the tree.
    pressed: Option<usize>,
}

pub fn build(
    app: &AppSpec,
    screen: &str,
    param: &str,
    storage: &Map<String, Value>,
    fields: &BTreeMap<String, String>,
    (focused, pressed): (&str, Option<usize>),
    (width, height): (f32, f32),
) -> Result<Built, String> {
    let spec = screen_spec(app, screen)?;
    let mut surface = Surface::new(width, height);
    surface.nodes[0].style.background = Some(PAPER);
    surface.nodes[0].style.direction = Direction::Column;
    let mut found = Found::default();
    let ctx = Ctx {
        storage,
        fields,
        param,
        item: None,
        text_inset: app.text_inset,
        pressed,
    };
    if let Some(chrome) = &spec.chrome {
        add_chrome(&mut surface, 0, chrome, screen);
    }
    let mut wrapper = Node::new(Widget::View);
    wrapper.style.flex_grow = 1.0;
    wrapper.style.flex_basis = AxisSize::Px(0.0);
    wrapper.style.direction = Direction::Column;
    let body = surface.add(0, wrapper);
    build_node(&mut surface, body, &spec.body, &ctx, focused, &mut found)?;
    let apple_text = app.font.as_deref() == Some("apple");
    let phone_pixels = app.pixels.unwrap_or(1);
    let dress = |node: &mut Node| {
        node.style.apple_text = apple_text;
        node.style.phone_pixels = phone_pixels;
        node.style.plain_field = app.plain_fields;
    };
    surface.nodes.iter_mut().for_each(dress);
    surface_core::layout(&mut surface);
    let Found {
        missing,
        mut keyboard,
    } = found;
    if keyboard.raise(&mut surface)? {
        surface.nodes.last_mut().map(dress);
        surface_core::layout(&mut surface);
    }
    Ok(Built {
        surface,
        missing,
        keyboard,
    })
}

fn add_chrome(
    surface: &mut Surface,
    parent: usize,
    chrome: &crate::spec::ChromeSpec,
    screen: &str,
) {
    let mut bar = Node::new(Widget::View);
    bar.style.direction = Direction::Row;
    bar.style.align = surface_core::Align::Center;
    bar.style.height = AxisSize::Px(52.0);
    bar.style.padding = surface_core::Padding::all(8.0);
    bar.style.gap = 8.0;
    bar.style.background = Some(surface_core::Color::rgb(244, 245, 247));
    let bar_id = surface.add(parent, bar);
    if chrome.back {
        let mut back = Node::new(Widget::Button("Back".into()));
        back.label = "Back".into();
        back.test_id = "back".into();
        back.command = "back".into();
        style_button(&mut back);
        back.style.width = AxisSize::Px(72.0);
        surface.add(bar_id, back);
    } else {
        let mut spacer = Node::new(Widget::View);
        spacer.style.width = AxisSize::Px(72.0);
        surface.add(bar_id, spacer);
    }
    let mut title = Node::new(Widget::Text(chrome.title.clone()));
    title.label = chrome.title.clone();
    title.test_id = format!("chrome-{screen}");
    title.text_align = 0.5;
    title.style.flex_grow = 1.0;
    title.style.flex_basis = AxisSize::Px(0.0);
    title.style.font_size = 18.0;
    title.style.color = INK;
    surface.add(bar_id, title);
    let mut spacer = Node::new(Widget::View);
    spacer.style.width = AxisSize::Px(72.0);
    surface.add(bar_id, spacer);
}

fn build_node(
    surface: &mut Surface,
    parent: usize,
    spec: &NodeSpec,
    ctx: &Ctx,
    focused: &str,
    found: &mut Found,
) -> Result<(), String> {
    if spec.kind == "Fragment" {
        for child in &spec.children {
            build_node(surface, parent, child, ctx, focused, found)?;
        }
        return Ok(());
    }
    if !spec.repeat_from.is_empty() {
        let items = ctx
            .storage
            .get(&spec.repeat_from)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for item in items {
            let mut child_ctx = ctx.clone();
            child_ctx.item = Some(item);
            build_one(surface, parent, spec, &child_ctx, focused, found)?;
        }
        return Ok(());
    }
    build_one(surface, parent, spec, ctx, focused, found)
}

fn build_one(
    surface: &mut Surface,
    parent: usize,
    spec: &NodeSpec,
    ctx: &Ctx,
    focused: &str,
    found: &mut Found,
) -> Result<(), String> {
    if surface.nodes.len() >= 4096 {
        return Err("screen exceeds 4096 nodes".into());
    }
    let kind = map_kind(&spec.kind);
    let text = resolve(
        &if spec.text.is_empty() {
            spec.label.clone()
        } else {
            spec.text.clone()
        },
        ctx,
    );
    let label = resolve(
        &if spec.label.is_empty() {
            text.clone()
        } else {
            spec.label.clone()
        },
        ctx,
    );
    let test_id = resolve(&spec.test_id, ctx);
    let mut node = match &kind {
        Mapped::View(dir) => {
            let mut node = Node::new(Widget::View);
            node.style.direction = *dir;
            node
        }
        Mapped::Text => {
            let mut node = Node::new(Widget::Text(text.clone()));
            node.style.color = INK;
            if let Some(inset) = ctx.text_inset {
                node.style.text_inset = inset;
            }
            node
        }
        Mapped::Button => {
            let caption = if label.is_empty() {
                text.clone()
            } else {
                label.clone()
            };
            // A pressable around other views is a plain container, as in React
            // Native: they are its content, so it draws no caption of its own.
            let shown = if spec.children.is_empty() {
                caption.clone()
            } else {
                String::new()
            };
            let mut node = Node::new(Widget::Button(shown));
            node.label = caption;
            if spec.children.is_empty() {
                style_button(&mut node);
            }
            node
        }
        Mapped::Scroll => {
            // React Native's ScrollView gives way to its siblings and scrolls.
            let mut node = Node::new(Widget::Scroll);
            node.style.flex_shrink = 1.0;
            node
        }
        Mapped::Image => {
            let src = resolve(&spec.src, ctx);
            let image = crate::images::load(&src);
            let mut node = Node::new(Widget::Image {
                src,
                w: 48.0,
                h: 48.0,
            });
            node.image = image;
            node
        }
        Mapped::Field => {
            let name = spec.name.clone();
            // The spec's text is the starting value; typing replaces it.
            let value = ctx
                .fields
                .get(&name)
                .cloned()
                .unwrap_or_else(|| resolve(&spec.text, ctx));
            let placeholder = resolve(&spec.placeholder, ctx);
            Node::new(Widget::TextField {
                value,
                placeholder,
                focused: focused == name && !name.is_empty(),
            })
        }
        Mapped::Stub(api) => {
            if !found.missing.iter().any(|item| item == api) {
                found.missing.push(api.clone());
            }
            let mut node = Node::new(Widget::Stub { api: api.clone() });
            node.label = format!("missing {api}");
            if test_id.is_empty() {
                node.test_id = format!("stub-{api}");
            }
            node.style.min_height = AxisSize::Px(36.0);
            node
        }
    };
    // A field's text is its value, not its name.
    let unnamed_field = matches!(kind, Mapped::Field) && spec.label.is_empty();
    if !label.is_empty() && node.label.is_empty() && !unnamed_field {
        node.label = label;
    }
    if !test_id.is_empty() && node.test_id.is_empty() {
        node.test_id = test_id;
    }
    node.field_name = spec.name.clone();
    node.command = command(spec.on_press.as_ref(), ctx);
    let style = match &spec.pressed_style {
        Some(style) if ctx.pressed == Some(surface.nodes.len()) => style,
        _ => &spec.style,
    };
    apply_style(&mut node.style, style, &kind)?;
    if let Some(align) = &style.text_align {
        node.text_align = match align.as_str() {
            "center" => 0.5,
            "right" => 1.0,
            _ => 0.0,
        };
    }

    let id = surface.add(parent, node);
    let rules = &mut found.keyboard;
    if let Some(keyboard) = &spec.keyboard {
        rules.fields.insert(id, keyboard.clone());
    }
    if let Some(taps) = spec.keyboard_taps {
        rules.taps.insert(id, taps);
    }
    if spec.drag_hides_keyboard {
        rules.hides_on_drag.push(id);
    }
    if let Some(avoid) = &spec.avoid_keyboard {
        rules.avoids.insert(id, avoid.clone());
    }
    for child in &spec.children {
        build_node(surface, id, child, ctx, focused, found)?;
    }
    Ok(())
}

enum Mapped {
    View(Direction),
    Text,
    Button,
    Scroll,
    Image,
    Field,
    Stub(String),
}

fn map_kind(kind: &str) -> Mapped {
    match kind {
        "View" | "UIView" | "VStack" | "ZStack" => Mapped::View(Direction::Column),
        "HStack" => Mapped::View(Direction::Row),
        "Text" | "UILabel" => Mapped::Text,
        "Button" | "Pressable" | "UIButton" => Mapped::Button,
        "ScrollView" | "FlatList" | "List" | "UIScrollView" => Mapped::Scroll,
        "Image" | "UIImageView" => Mapped::Image,
        "TextInput" | "TextField" | "UITextField" => Mapped::Field,
        other => Mapped::Stub(other.to_string()),
    }
}

fn style_button(node: &mut Node) {
    node.style.background = Some(ACCENT);
    node.style.color = PAPER;
    node.style.min_height = AxisSize::Px(44.0);
    node.style.font_size = 16.0;
}

fn apply_style(style: &mut Style, spec: &StyleSpec, kind: &Mapped) -> Result<(), String> {
    if [
        spec.flex,
        spec.gap,
        spec.padding,
        spec.padding_horizontal,
        spec.padding_vertical,
        spec.padding_top,
        spec.padding_right,
        spec.padding_bottom,
        spec.padding_left,
        spec.flex_grow,
        spec.flex_shrink,
    ]
    .into_iter()
    .flatten()
    .any(|x| !(0.0..=65536.0).contains(&x))
        || spec.font_size.is_some_and(|x| !(1.0..=512.0).contains(&x))
    {
        return Err("invalid flex, gap, padding or font size".into());
    }
    if [spec.border_radius, spec.border_width]
        .into_iter()
        .flatten()
        .any(|x| !(0.0..=65536.0).contains(&x))
    {
        return Err("invalid border radius or width".into());
    }
    if let Some(dir) = &spec.flex_direction {
        style.reversed = dir.ends_with("-reverse");
        style.direction = if dir.starts_with("row") {
            Direction::Row
        } else {
            Direction::Column
        };
    }
    if matches!(kind, Mapped::View(Direction::Row)) && spec.flex_direction.is_none() {
        style.direction = Direction::Row;
    }
    if let Some(flex) = spec.flex {
        // As in Yoga, `flex: n` shares space by weight alone, not by content.
        style.flex_grow = flex;
        if flex > 0.0 {
            style.flex_basis = AxisSize::Px(0.0);
        }
    }
    if let Some(grow) = spec.flex_grow {
        style.flex_grow = grow;
    }
    // Like margin below: the shorthands first, then the specific sides.
    if let Some(p) = spec.padding {
        style.padding = surface_core::Padding::all(p);
    }
    if let Some(p) = spec.padding_horizontal {
        style.padding.left = p;
        style.padding.right = p;
    }
    if let Some(p) = spec.padding_vertical {
        style.padding.top = p;
        style.padding.bottom = p;
    }
    if let Some(p) = spec.padding_top {
        style.padding.top = p;
    }
    if let Some(p) = spec.padding_right {
        style.padding.right = p;
    }
    if let Some(p) = spec.padding_bottom {
        style.padding.bottom = p;
    }
    if let Some(p) = spec.padding_left {
        style.padding.left = p;
    }
    if let Some(gap) = spec.gap {
        style.gap = gap;
    }
    if let Some(color) = spec
        .background_color
        .as_deref()
        .and_then(surface_core::Color::parse)
    {
        style.background = Some(color);
    }
    if let Some(color) = spec.color.as_deref().and_then(surface_core::Color::parse) {
        style.color = color;
    }
    if let Some(size) = spec.font_size {
        style.font_size = size;
    }
    if let Some(width) = spec.width.as_ref() {
        style.width = parse_size(width)?;
    }
    if let Some(height) = spec.height.as_ref() {
        style.height = parse_size(height)?;
    }
    for (side, value) in [
        (&mut style.min_width, &spec.min_width),
        (&mut style.min_height, &spec.min_height),
        (&mut style.max_width, &spec.max_width),
        (&mut style.max_height, &spec.max_height),
    ] {
        if let Some(value) = value {
            *side = parse_size(value)?;
        }
    }
    if let Some(tall) = spec.line_height {
        if !(1.0..=1024.0).contains(&tall) {
            return Err("line height must be 1 to 1024".into());
        }
        style.line_height = Some(tall);
    }
    // React Native takes 0 lines to mean as many as it needs.
    style.max_lines = spec.max_lines.filter(|most| *most > 0);
    if let Some(opacity) = spec.opacity {
        style.opacity = opacity.clamp(0.0, 1.0);
    }
    style.z_index = spec.z_index.unwrap_or(0);
    style.fit = match spec.resize_mode.as_deref() {
        Some("contain") => Fit::Contain,
        Some("stretch") => Fit::Stretch,
        Some("center") => Fit::Center,
        Some("repeat") => Fit::Repeat,
        _ => Fit::Cover,
    };
    if let Some(align) = &spec.align_items {
        style.align = parse_align(align).unwrap_or(surface_core::Align::Stretch);
    }
    if let Some(align) = &spec.align_self {
        // `auto`, and any value Surface does not know, follows the parent.
        style.align_self = parse_align(align);
    }
    if let Some(justify) = &spec.justify_content {
        style.justify = match justify.as_str() {
            "center" => surface_core::Justify::Center,
            "flex-end" | "end" => surface_core::Justify::End,
            "space-between" => surface_core::Justify::SpaceBetween,
            "space-around" => surface_core::Justify::SpaceAround,
            "space-evenly" => surface_core::Justify::SpaceEvenly,
            _ => surface_core::Justify::Start,
        };
    }
    if let Some(wrap) = &spec.flex_wrap {
        style.wrap = wrap.starts_with("wrap");
        style.wrap_reversed = wrap == "wrap-reverse";
    }
    if let Some(shrink) = spec.flex_shrink {
        style.flex_shrink = shrink;
    }
    if let Some(basis) = spec.flex_basis.as_ref() {
        style.flex_basis = parse_size(basis)?;
    }
    if let Some(position) = &spec.position {
        style.position = if position == "absolute" {
            surface_core::Position::Absolute
        } else {
            surface_core::Position::Relative
        };
    }
    if let Some(value) = spec.top.as_ref() {
        style.inset.top = parse_offset(value)?;
    }
    if let Some(value) = spec.right.as_ref() {
        style.inset.right = parse_offset(value)?;
    }
    if let Some(value) = spec.bottom.as_ref() {
        style.inset.bottom = parse_offset(value)?;
    }
    if let Some(value) = spec.left.as_ref() {
        style.inset.left = parse_offset(value)?;
    }
    // Margin shorthands first, then the specific edges override them, matching
    // the cascade React Native applies to `margin`/`marginHorizontal`/`marginTop`.
    if let Some(m) = spec.margin.as_ref().map(parse_offset).transpose()? {
        style.margin = surface_core::Edges::all(m);
    }
    if let Some(m) = spec
        .margin_horizontal
        .as_ref()
        .map(parse_offset)
        .transpose()?
    {
        style.margin.left = m;
        style.margin.right = m;
    }
    if let Some(m) = spec
        .margin_vertical
        .as_ref()
        .map(parse_offset)
        .transpose()?
    {
        style.margin.top = m;
        style.margin.bottom = m;
    }
    if let Some(m) = spec.margin_top.as_ref().map(parse_offset).transpose()? {
        style.margin.top = m;
    }
    if let Some(m) = spec.margin_right.as_ref().map(parse_offset).transpose()? {
        style.margin.right = m;
    }
    if let Some(m) = spec.margin_bottom.as_ref().map(parse_offset).transpose()? {
        style.margin.bottom = m;
    }
    if let Some(m) = spec.margin_left.as_ref().map(parse_offset).transpose()? {
        style.margin.left = m;
    }
    if let Some(ratio) = spec.aspect_ratio.as_ref() {
        style.aspect_ratio = Some(parse_ratio(ratio).ok_or("invalid aspect ratio")?);
    }
    if let Some(radius) = spec.border_radius {
        style.radius = radius.max(0.0);
    }
    if let Some(width) = spec.border_width {
        style.border_width = width.max(0.0);
        // React Native draws a border without a colour in black.
        style
            .border
            .get_or_insert(surface_core::Color::rgb(0, 0, 0));
    }
    let sides = [
        spec.border_top_width,
        spec.border_right_width,
        spec.border_bottom_width,
        spec.border_left_width,
    ];
    if sides.iter().any(Option::is_some) {
        // A side without a width of its own has the one of the whole border.
        let all = std::mem::take(&mut style.border_width);
        let [top, right, bottom, left] = sides.map(|side| side.unwrap_or(all));
        if ![top, right, bottom, left]
            .iter()
            .all(|side| (0.0..=65536.0).contains(side))
        {
            return Err("invalid border width".into());
        }
        style.side_borders = surface_core::Padding {
            top,
            right,
            bottom,
            left,
        };
        style
            .border
            .get_or_insert(surface_core::Color::rgb(0, 0, 0));
    }
    if let Some(color) = spec
        .border_color
        .as_deref()
        .and_then(surface_core::Color::parse)
    {
        style.border = Some(color);
    }
    match spec.overflow.as_deref() {
        None | Some("visible") => {}
        Some("hidden" | "scroll") => style.cuts = true,
        Some(other) => {
            return Err(format!(
                "overflow must be visible, hidden or scroll, not {other}"
            ))
        }
    }
    if let Some(weight) = &spec.font_weight {
        let number = weight
            .as_f64()
            .or_else(|| weight.as_str().and_then(|text| text.parse().ok()));
        style.weight = match number {
            Some(number) => number.clamp(1.0, 1000.0) as u16,
            None if weight == "bold" => 700,
            None => 400,
        };
    }
    Ok(())
}

fn parse_align(value: &str) -> Option<surface_core::Align> {
    match value {
        "stretch" => Some(surface_core::Align::Stretch),
        "center" => Some(surface_core::Align::Center),
        "flex-start" | "start" => Some(surface_core::Align::Start),
        "flex-end" | "end" => Some(surface_core::Align::End),
        _ => None,
    }
}

fn parse_size(value: &Value) -> Result<AxisSize, String> {
    match parse_offset(value)? {
        AxisSize::Percent(v) if !(0.0..=100.0).contains(&v) => {
            Err("expected 0–65536 px or 0–100%".into())
        }
        AxisSize::Px(v) if v < 0.0 => Err("expected 0–65536 px or 0–100%".into()),
        size => Ok(size),
    }
}

/// An inset or margin. Unlike a size it may be negative.
fn parse_offset(value: &Value) -> Result<AxisSize, String> {
    let (number, percent) = match value {
        Value::Number(n) => (n.as_f64().map(|v| v as f32), false),
        Value::String(s) if s == "auto" => return Ok(AxisSize::Auto),
        Value::String(s) => match s.strip_suffix('%') {
            Some(v) => (v.trim().parse::<f32>().ok(), true),
            None => (s.parse::<f32>().ok(), false),
        },
        _ => return Err("expected a numeric size, percentage or auto".into()),
    };
    match number {
        Some(v) if v.abs() <= 65536.0 => Ok(if percent {
            AxisSize::Percent(v)
        } else {
            AxisSize::Px(v)
        }),
        _ => Err("expected a length within 65536 px or percent".into()),
    }
}

/// `aspectRatio` is a number, a numeric string, or `"width/height"`.
fn parse_ratio(value: &Value) -> Option<f32> {
    let ratio = match value {
        Value::Number(n) => n.as_f64()? as f32,
        Value::String(text) => match text.split_once('/') {
            Some((w, h)) => w.trim().parse::<f32>().ok()? / h.trim().parse::<f32>().ok()?,
            None => text.trim().parse().ok()?,
        },
        _ => return None,
    };
    (ratio.is_finite() && ratio > 0.0).then_some(ratio)
}

fn command(press: Option<&PressSpec>, ctx: &Ctx) -> String {
    let Some(press) = press else {
        return String::new();
    };
    if press.back {
        return "back".into();
    }
    if !press.submit.is_empty() {
        return format!("submit:{}:{}", press.submit.join(","), press.go);
    }
    if !press.send.is_empty() {
        return format!("send:{}", press.send);
    }
    if !press.go.is_empty() {
        return format!("go:{}:{}", press.go, resolve(&press.param, ctx));
    }
    String::new()
}

fn resolve(raw: &str, ctx: &Ctx) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        out.push_str(&lookup(after[..end].trim(), ctx));
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn lookup(path: &str, ctx: &Ctx) -> String {
    if path == "param" {
        return ctx.param.to_string();
    }
    if let Some(item) = ctx.item {
        if !path.contains('.') {
            if let Some(value) = item.get(path) {
                return scalar(value);
            }
        }
    }
    let mut parts = path.split('.');
    let head = parts.next().unwrap_or("");
    if head == "ticket" {
        let field = parts.next().unwrap_or("");
        return ticket_field(ctx, field);
    }
    if let Some(value) = ctx.storage.get(head) {
        let mut current = value;
        for part in parts {
            match current.get(part) {
                Some(next) => current = next,
                None => return String::new(),
            }
        }
        return scalar(current);
    }
    ctx.fields.get(path).cloned().unwrap_or_default()
}

fn ticket_field(ctx: &Ctx, field: &str) -> String {
    let Some(list) = ctx.storage.get("tickets").and_then(|v| v.as_array()) else {
        return String::new();
    };
    for ticket in list {
        if ticket.get("id").and_then(|v| v.as_str()) == Some(ctx.param) {
            return ticket.get(field).map(scalar).unwrap_or_default();
        }
    }
    String::new()
}

fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}
