//! View tree, flex subset, hit testing, accessibility, and paint.
//!
//! Layout is a single column/row pass. A child with `flex_grow` and an auto
//! main size takes free space in the parent. Scroll views keep an offset and
//! clip their children to the viewport. Off-screen rows stay in the
//! accessibility tree with `visible: false`.

use std::sync::Arc;

use crate::font::{
    block_height, box_side, glyphs, layout_text, line_height, one_line_width, TextStyle,
};
use crate::frame::Frame;
use crate::geom::{
    Align, AxisSize, Color, Direction, Justify, Padding, Position, Rect, Style, DESK, TEXT_INSET,
};
use taffy::geometry::{Point as TPoint, Rect as TRect, Size as TSize};
use taffy::style::{
    AlignContent, AlignItems, Dimension, Display, FlexDirection, FlexWrap, JustifyContent,
    LengthPercentage, LengthPercentageAuto, Overflow, Position as TPosition,
};
use taffy::style_helpers::{auto, length, percent};
use taffy::{AvailableSpace, NodeId, Style as TStyle, TaffyTree};

#[derive(Clone, Debug)]
pub enum Widget {
    View,
    Text(String),
    Button(String),
    Scroll,
    Image {
        src: String,
        w: f32,
        h: f32,
    },
    TextField {
        value: String,
        placeholder: String,
        focused: bool,
    },
    Stub {
        api: String,
    },
}

#[derive(Clone, Debug)]
pub struct Node {
    pub widget: Widget,
    pub style: Style,
    pub children: Vec<usize>,
    pub parent: Option<usize>,
    pub test_id: String,
    pub label: String,
    pub command: String,
    pub field_name: String,
    pub center_text: bool,
    pub frame: Rect,
    pub clip: Rect,
    pub scroll_y: f32,
    pub content_h: f32,
    /// Decoded pixels of an `Image`. Without them it paints as a plain box.
    pub image: Option<Arc<Frame>>,
}

impl Node {
    pub fn new(widget: Widget) -> Self {
        Self {
            widget,
            style: Style::default(),
            children: Vec::new(),
            parent: None,
            test_id: String::new(),
            label: String::new(),
            command: String::new(),
            field_name: String::new(),
            center_text: false,
            frame: Rect::new(0.0, 0.0, 0.0, 0.0),
            clip: Rect::new(0.0, 0.0, 0.0, 0.0),
            scroll_y: 0.0,
            content_h: 0.0,
            image: None,
        }
    }

    pub fn a11y_label(&self) -> String {
        if !self.label.is_empty() {
            return self.label.clone();
        }
        match &self.widget {
            Widget::Text(text) | Widget::Button(text) => text.clone(),
            Widget::Stub { api } => api.clone(),
            Widget::TextField {
                value, placeholder, ..
            } => {
                if value.is_empty() {
                    placeholder.clone()
                } else {
                    value.clone()
                }
            }
            Widget::Image { src, .. } => src.clone(),
            Widget::View | Widget::Scroll => String::new(),
        }
    }

    pub fn focused(&self) -> bool {
        matches!(self.widget, Widget::TextField { focused: true, .. })
    }
}

pub fn role_name(widget: &Widget) -> &'static str {
    match widget {
        Widget::View => "view",
        Widget::Text(_) => "text",
        Widget::Button(_) => "button",
        Widget::Scroll => "scrollview",
        Widget::Image { .. } => "image",
        Widget::TextField { .. } => "textbox",
        Widget::Stub { .. } => "stub",
    }
}

#[derive(Clone, Debug)]
pub struct A11yNode {
    pub id: usize,
    pub role: String,
    pub label: String,
    pub test_id: String,
    pub frame: Rect,
    pub visible: bool,
    pub focused: bool,
    pub command: String,
    pub children: Vec<A11yNode>,
}

#[derive(Clone, Debug)]
pub struct Surface {
    pub nodes: Vec<Node>,
    pub root: usize,
    pub width: f32,
    pub height: f32,
}

impl Surface {
    pub fn new(width: f32, height: f32) -> Self {
        let mut root = Node::new(Widget::View);
        root.frame = Rect::new(0.0, 0.0, width, height);
        root.clip = root.frame;
        Self {
            nodes: vec![root],
            root: 0,
            width,
            height,
        }
    }

    pub fn add(&mut self, parent: usize, mut node: Node) -> usize {
        node.parent = Some(parent);
        let id = self.nodes.len();
        self.nodes.push(node);
        self.nodes[parent].children.push(id);
        id
    }
}

pub fn layout(surface: &mut Surface) {
    let width = surface.width;
    let height = surface.height;
    let root = surface.root;

    // Build a Taffy mirror of the view tree, let Taffy run the flexbox pass,
    // then copy the computed rectangles back onto our nodes. Taffy owns size
    // resolution (width/height/flex/wrap/basis/margins/absolute/aspect-ratio);
    // leaves report their content size through `measure_leaf`.
    let mut tree: TaffyTree<usize> = TaffyTree::new();
    // Keep exact subpixel geometry; Surface paints and hit-tests in float space
    // and its text insets are fractional, so Taffy's default integer rounding
    // would shift frames off the measured values.
    tree.disable_rounding();
    let root_t = build_taffy(&mut tree, surface, root, false);

    // Pin the root to the viewport so flex children resolve against a definite
    // box (an auto root under finite available space would shrink to content).
    if let Ok(mut rstyle) = tree.style(root_t).cloned() {
        rstyle.size = TSize {
            width: length(width),
            height: length(height),
        };
        rstyle.min_size = TSize {
            width: length(width),
            height: length(height),
        };
        let _ = tree.set_style(root_t, rstyle);
    }

    {
        let view: &Surface = surface;
        let avail = TSize {
            width: AvailableSpace::Definite(width),
            height: AvailableSpace::Definite(height),
        };
        tree.compute_layout_with_measure(root_t, avail, |inputs, _node, ctx, style| {
            taffy::compute_leaf_layout(
                inputs,
                style,
                |_, _| 0.0,
                |_, space| match ctx {
                    Some(id) => {
                        let (w, h) = measure_leaf(view, *id, space);
                        TSize {
                            width: w,
                            height: h,
                        }
                    }
                    None => TSize::ZERO,
                },
            )
        })
        .expect("taffy layout");
    }

    read_back(
        &tree,
        surface,
        root_t,
        root,
        0.0,
        0.0,
        Rect::new(0.0, 0.0, width, height),
    );
}

/// Map one node's style onto a Taffy style. `scroll` turns on vertical
/// overflow so the content keeps its natural height instead of being squashed.
///
/// Taffy follows CSS. Four things are set to match React Native (Yoga) instead:
/// a flex item may shrink below its content, wrapped lines pack at the start,
/// an auto-width child of a row is measured no wider than the row, and an
/// aspect ratio is kept even when both sizes are given.
fn to_taffy(style: &Style, scroll: bool, in_row: bool) -> TStyle {
    // CSS ignores the ratio of a box with both sizes. Yoga keeps the size along
    // the parent's direction and works the other one out from the ratio, so a
    // 720-tall picture with `width: "100%", aspectRatio: 1` in a column is 720 wide.
    let both = style.width != AxisSize::Auto && style.height != AxisSize::Auto;
    let ratio_decides =
        style.aspect_ratio.is_some() && both && style.position == Position::Relative;
    let (width, height) = match (ratio_decides, in_row) {
        (false, _) => (style.width, style.height),
        (true, true) => (style.width, AxisSize::Auto),
        (true, false) => (AxisSize::Auto, style.height),
    };
    let dim = |a: AxisSize| -> Dimension {
        match a {
            AxisSize::Auto => auto(),
            AxisSize::Px(v) => length(v),
            AxisSize::Percent(p) => percent(p / 100.0),
        }
    };
    let lpa = |a: AxisSize| -> LengthPercentageAuto {
        match a {
            AxisSize::Auto => auto(),
            AxisSize::Px(v) => length(v),
            AxisSize::Percent(p) => percent(p / 100.0),
        }
    };
    let align = |a: Align| match a {
        Align::Stretch => AlignItems::STRETCH,
        Align::Start => AlignItems::FLEX_START,
        Align::Center => AlignItems::CENTER,
        Align::End => AlignItems::FLEX_END,
    };
    let gap: LengthPercentage = length(style.gap);
    TStyle {
        display: Display::Flex,
        flex_direction: match style.direction {
            Direction::Row => FlexDirection::Row,
            Direction::Column => FlexDirection::Column,
        },
        flex_wrap: if style.wrap {
            FlexWrap::Wrap
        } else {
            FlexWrap::NoWrap
        },
        size: TSize {
            width: dim(width),
            height: dim(height),
        },
        min_size: TSize {
            width: length(style.min_width),
            height: length(style.min_height),
        },
        max_size: TSize {
            width: if in_row
                && matches!(width, AxisSize::Auto)
                && style.position == Position::Relative
            {
                percent(1.0)
            } else {
                auto()
            },
            height: auto(),
        },
        align_content: AlignContent::FLEX_START,
        padding: TRect {
            left: length(style.padding.left),
            right: length(style.padding.right),
            top: length(style.padding.top),
            bottom: length(style.padding.bottom),
        },
        gap: TSize {
            width: gap,
            height: gap,
        },
        flex_grow: style.flex_grow,
        flex_shrink: style.flex_shrink,
        // A grow-to-fill scroll view with no explicit height must base-size to 0,
        // not to its content, so flex_grow fills the slot and the content
        // overflows (and scrolls) instead of stretching the node to content height.
        flex_basis: if scroll
            && style.flex_grow > 0.0
            && matches!(style.height, AxisSize::Auto)
            && matches!(style.flex_basis, AxisSize::Auto)
        {
            length(0.0)
        } else {
            dim(style.flex_basis)
        },
        align_items: align(style.align),
        // Stretching would replace the size the ratio gives.
        align_self: if ratio_decides {
            Some(style.align_self.map_or(AlignItems::FLEX_START, align))
        } else {
            style.align_self.map(align)
        },
        justify_content: match style.justify {
            Justify::Start => JustifyContent::FLEX_START,
            Justify::Center => JustifyContent::CENTER,
            Justify::End => JustifyContent::FLEX_END,
            Justify::SpaceBetween => JustifyContent::SPACE_BETWEEN,
            Justify::SpaceAround => JustifyContent::SPACE_AROUND,
            Justify::SpaceEvenly => JustifyContent::SPACE_EVENLY,
        },
        position: match style.position {
            Position::Relative => TPosition::Relative,
            Position::Absolute => TPosition::Absolute,
        },
        inset: TRect {
            left: lpa(style.inset.left),
            right: lpa(style.inset.right),
            top: lpa(style.inset.top),
            bottom: lpa(style.inset.bottom),
        },
        margin: TRect {
            left: lpa(style.margin.left),
            right: lpa(style.margin.right),
            top: lpa(style.margin.top),
            bottom: lpa(style.margin.bottom),
        },
        aspect_ratio: style.aspect_ratio,
        overflow: if scroll {
            TPoint {
                x: Overflow::Visible,
                y: Overflow::Scroll,
            }
        } else {
            TPoint {
                x: Overflow::Visible,
                y: Overflow::Visible,
            }
        },
        ..TStyle::default()
    }
}

fn build_taffy(tree: &mut TaffyTree<usize>, surface: &Surface, id: usize, in_row: bool) -> NodeId {
    let children = surface.nodes[id].children.clone();
    let scroll = matches!(surface.nodes[id].widget, Widget::Scroll);
    let tstyle = to_taffy(&surface.nodes[id].style, scroll, in_row);
    let is_row = surface.nodes[id].style.direction == Direction::Row;
    if children.is_empty() {
        tree.new_leaf_with_context(tstyle, id).expect("taffy leaf")
    } else {
        let kids: Vec<NodeId> = children
            .into_iter()
            .map(|cid| build_taffy(tree, surface, cid, is_row))
            .collect();
        let node = tree.new_with_children(tstyle, &kids).expect("taffy node");
        tree.set_node_context(node, Some(id)).expect("context");
        node
    }
}

/// Copy Taffy's per-node rectangles onto our nodes. Taffy locations are
/// relative to the parent's border box, so we accumulate absolute origins.
/// A scroll node offsets its children by the clamped scroll amount and records
/// the natural content height used for clamping and the scrollbar.
fn read_back(
    tree: &TaffyTree<usize>,
    surface: &mut Surface,
    tnode: NodeId,
    id: usize,
    origin_x: f32,
    origin_y: f32,
    clip: Rect,
) {
    let (loc, size) = {
        let l = tree.layout(tnode).expect("layout");
        (l.location, l.size)
    };
    let frame = Rect::new(
        origin_x + loc.x,
        origin_y + loc.y,
        size.width.max(0.0),
        size.height.max(0.0),
    );
    let self_clip = clip.intersect(frame);
    surface.nodes[id].frame = frame;
    surface.nodes[id].clip = self_clip;

    let children = surface.nodes[id].children.clone();
    let tchildren = tree.children(tnode).expect("children");

    let mut child_dy = 0.0;
    if matches!(surface.nodes[id].widget, Widget::Scroll) {
        let pad = surface.nodes[id].style.padding.bottom;
        let mut content = 0.0_f32;
        for &tc in &tchildren {
            let cl = tree.layout(tc).expect("child layout");
            content = content.max(cl.location.y + cl.size.height);
        }
        if !tchildren.is_empty() {
            content += pad;
        }
        surface.nodes[id].content_h = content;
        let max_offset = (content - frame.h).max(0.0);
        let clamped = surface.nodes[id].scroll_y.clamp(0.0, max_offset);
        surface.nodes[id].scroll_y = clamped;
        child_dy = -clamped;
    }

    for (index, &cid) in children.iter().enumerate() {
        read_back(
            tree,
            surface,
            tchildren[index],
            cid,
            frame.x,
            frame.y + child_dy,
            self_clip,
        );
    }
}

/// On each side, padding replaces a widget's built-in text inset (`x` left and
/// right, `y` top and bottom) once it is the larger one.
fn inset(node: &Node, x: f32, y: f32) -> Padding {
    let pad = node.style.padding;
    Padding {
        top: pad.top.max(y),
        right: pad.right.max(x),
        bottom: pad.bottom.max(y),
        left: pad.left.max(x),
    }
}

/// The room around a node's words: its own for a `Text`, the usual for a caption.
fn text_inset(node: &Node) -> f32 {
    match node.widget {
        Widget::Text(_) => node.style.text_inset,
        _ => TEXT_INSET,
    }
}

fn text_style(node: &Node) -> TextStyle {
    TextStyle {
        size: node.style.font_size,
        weight: node.style.weight,
        apple: node.style.apple_text,
    }
}

/// Content size of a leaf widget. `avail` is the space inside the node's padding.
/// Taffy adds that padding and applies the node's own width/height, flex and
/// min-size on top.
fn measure_leaf(surface: &Surface, id: usize, avail: TSize<AvailableSpace>) -> (f32, f32) {
    let node = &surface.nodes[id];
    let fs = text_style(node);
    // Space the widget needs around its text beyond the padding Taffy adds.
    let pad = node.style.padding;
    let around_x = |built_in: f32| inset(node, built_in, 0.0).horizontal() - pad.horizontal();
    let around_y = |built_in: f32| inset(node, 0.0, built_in).vertical() - pad.vertical();
    let control = |border_box: f32, padding: f32| (border_box - padding).max(0.0);
    let natural = match &node.widget {
        Widget::Text(t) => box_side(one_line_width(t, fs), fs) + around_x(text_inset(node)),
        Widget::Button(l) => {
            (one_line_width(l, fs) + around_x(12.0)).max(control(64.0, pad.horizontal()))
        }
        Widget::TextField { .. } | Widget::Stub { .. } => 120.0,
        Widget::Image { w, .. } => *w,
        Widget::View | Widget::Scroll => 0.0,
    };
    // Text wraps at the width the node ends up with. A stretched child is wider
    // than its content, so that is the space on offer, not the natural width.
    let fill = match avail.width {
        AvailableSpace::Definite(v) => v,
        _ => natural,
    };
    // `paint_lines` insets text and captions by this much, so wrap them the same.
    let text_h = |text: &str| block_height(text, fs, (fill - around_x(text_inset(node))).max(1.0));
    let height = match &node.widget {
        Widget::Text(t) if t.is_empty() => 0.0,
        Widget::Text(t) => box_side(text_h(t), fs) + around_y(text_inset(node)),
        Widget::Button(l) => control(44.0, pad.vertical()).max(text_h(l) + around_y(8.0)),
        Widget::TextField { .. } => {
            control(44.0, pad.vertical()).max(line_height(fs) + around_y(12.0))
        }
        Widget::Image { h, .. } => *h,
        Widget::Stub { .. } => 36.0,
        Widget::View | Widget::Scroll => 0.0,
    };
    (natural.min(fill), height)
}

pub fn scroll_ancestor(surface: &Surface, mut id: usize) -> Option<usize> {
    while let Some(parent) = surface.nodes[id].parent {
        if matches!(surface.nodes[parent].widget, Widget::Scroll) {
            return Some(parent);
        }
        id = parent;
    }
    None
}

pub fn accessibility(surface: &Surface) -> A11yNode {
    a11y_node(surface, surface.root)
}

fn a11y_node(surface: &Surface, id: usize) -> A11yNode {
    let node = &surface.nodes[id];
    let overlap = node.frame.intersect(node.clip);
    A11yNode {
        id,
        role: role_name(&node.widget).to_string(),
        label: node.a11y_label(),
        test_id: node.test_id.clone(),
        frame: node.frame,
        visible: overlap.w > 0.5 && overlap.h > 0.5,
        focused: node.focused(),
        command: node.command.clone(),
        children: node
            .children
            .iter()
            .map(|child| a11y_node(surface, *child))
            .collect(),
    }
}

pub fn hit_test(surface: &Surface, x: f32, y: f32) -> Option<usize> {
    hit_walk(surface, surface.root, x, y)
}

fn hit_walk(surface: &Surface, id: usize, x: f32, y: f32) -> Option<usize> {
    let node = &surface.nodes[id];
    if !node.clip.contains(x, y) || !node.frame.contains(x, y) {
        return None;
    }
    for child in node.children.iter().rev() {
        if let Some(hit) = hit_walk(surface, *child, x, y) {
            return Some(hit);
        }
    }
    Some(id)
}

pub fn paint(surface: &Surface, opacity: f32) -> Frame {
    let mut frame = Frame::new(surface.width as u32, surface.height as u32, DESK);
    paint_node(&mut frame, surface, surface.root, opacity.clamp(0.0, 1.0));
    frame
}

/// The same draw calls `paint` makes, packed so a second painter can replay them.
/// The session that produced the tree stays in this process.
pub fn collect_stamps(surface: &Surface, opacity: f32) -> Vec<Stamp> {
    let mut recorder = Recorder::default();
    paint_node(
        &mut recorder,
        surface,
        surface.root,
        opacity.clamp(0.0, 1.0),
    );
    recorder.stamps
}

pub fn rasterize_stamps(width: u32, height: u32, stamps: &[Stamp]) -> Frame {
    let mut frame = Frame::new(width, height, DESK);
    for stamp in stamps {
        match stamp.kind {
            StampKind::Fill => {
                frame.fill_rect(stamp.x, stamp.y, stamp.w, stamp.h, stamp.color, stamp.clip)
            }
            StampKind::Stroke => frame.stroke_line(
                stamp.x,
                stamp.y,
                stamp.w,
                stamp.h,
                stamp.color,
                stamp.thick,
                stamp.clip,
            ),
        }
    }
    frame
}

const STAMP_BYTES: usize = 42;
pub const MAX_STAMP_BUFFER: usize = 16 * 1024 * 1024;

pub fn encode_stamps(width: u32, height: u32, stamps: &[Stamp]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + stamps.len() * STAMP_BYTES);
    out.extend_from_slice(b"STMP");
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&(stamps.len() as u32).to_le_bytes());
    for stamp in stamps {
        out.push(match stamp.kind {
            StampKind::Fill => 1,
            StampKind::Stroke => 2,
        });
        for value in [stamp.x, stamp.y, stamp.w, stamp.h, stamp.thick] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&[stamp.color.r, stamp.color.g, stamp.color.b, stamp.color.a]);
        if let Some(clip) = stamp.clip {
            out.push(1);
            for value in [clip.x, clip.y, clip.w, clip.h] {
                out.extend_from_slice(&value.to_le_bytes());
            }
        } else {
            out.push(0);
            out.extend_from_slice(&[0u8; 16]);
        }
    }
    out
}

pub fn decode_stamps(bytes: &[u8]) -> Result<(u32, u32, Vec<Stamp>), String> {
    if bytes.len() < 16 || &bytes[..4] != b"STMP" {
        return Err("stamp buffer is not STMP".into());
    }
    let width = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let height = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let count = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    crate::frame::check_size(width, height)?;
    if bytes.len() > MAX_STAMP_BUFFER || count.checked_mul(STAMP_BYTES) != Some(bytes.len() - 16) {
        return Err("invalid stamp buffer length".into());
    }
    let mut stamps = Vec::with_capacity(count);
    let valid = |v: &f32| v.abs() <= 1_000_000.;
    let mut i = 16;
    for _ in 0..count {
        let kind = match bytes[i] {
            1 => StampKind::Fill,
            2 => StampKind::Stroke,
            other => return Err(format!("unknown stamp {other}")),
        };
        i += 1;
        let mut nums = [0f32; 5];
        for num in &mut nums {
            *num = f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
            i += 4;
        }
        if !nums.iter().all(valid) || nums[4].abs() > 4096. {
            return Err("invalid stamp geometry".into());
        }
        let color = Color::rgba(bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]);
        i += 4;
        let clip = if bytes[i] == 1 {
            i += 1;
            let mut clip = [0f32; 4];
            for value in &mut clip {
                *value = f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
                i += 4;
            }
            if !clip.iter().all(valid) || clip[2] < 0. || clip[3] < 0. {
                return Err("invalid stamp clip".into());
            }
            Some(Rect::new(clip[0], clip[1], clip[2], clip[3]))
        } else {
            if bytes[i] != 0 {
                return Err("invalid stamp clip flag".into());
            }
            i += 1 + 16;
            None
        };
        stamps.push(Stamp {
            kind,
            x: nums[0],
            y: nums[1],
            w: nums[2],
            h: nums[3],
            thick: nums[4],
            color,
            clip,
        });
    }
    Ok((width, height, stamps))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StampKind {
    Fill,
    Stroke,
}

#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub kind: StampKind,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub thick: f32,
    pub color: Color,
    pub clip: Option<Rect>,
}

trait Draw {
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, clip: Option<Rect>);
}

impl Draw for Frame {
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, clip: Option<Rect>) {
        Frame::fill_rect(self, x, y, w, h, color, clip);
    }
}

#[derive(Default)]
struct Recorder {
    stamps: Vec<Stamp>,
}

impl Draw for Recorder {
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, clip: Option<Rect>) {
        self.stamps.push(Stamp {
            kind: StampKind::Fill,
            x,
            y,
            w,
            h,
            thick: 0.0,
            color,
            clip,
        });
    }
}

fn paint_node(draw: &mut dyn Draw, surface: &Surface, id: usize, opacity: f32) {
    let node = &surface.nodes[id];
    // Rounding to whole pixels would leave a 1px edge of a fully clipped node.
    if node.clip.w > 0.0 && node.clip.h > 0.0 {
        paint_own(draw, node, opacity);
    }
    for &child in &node.children {
        paint_node(draw, surface, child, opacity);
    }
}

// Text, corners and pictures all end as plain pixel-row fills, so a second
// painter that only knows `fill_rect` replays them exactly.

fn paint_own(draw: &mut dyn Draw, node: &Node, opacity: f32) {
    let clip = node.clip;
    let radius = node.style.radius;
    let bg = match node.widget {
        // A button that holds other views has no colour unless it is given one.
        Widget::Button(_) if node.children.is_empty() => {
            Some(node.style.background.unwrap_or(crate::geom::ACCENT))
        }
        Widget::TextField { .. } => Some(node.style.background.unwrap_or(crate::geom::FIELD)),
        _ => node.style.background,
    };
    if let Some(bg) = bg {
        fill_round(draw, node.frame, radius, bg.scale_alpha(opacity), clip);
    }
    match &node.widget {
        Widget::Button(label) => paint_lines(draw, label, node, true, opacity),
        Widget::Text(text) => paint_lines(draw, text, node, node.center_text, opacity),
        Widget::TextField {
            value,
            placeholder,
            focused,
        } => {
            let border = if *focused {
                crate::geom::ACCENT
            } else {
                node.style.border.unwrap_or(crate::geom::LINE)
            };
            ring(
                draw,
                node.frame,
                radius,
                1.0,
                border.scale_alpha(opacity),
                clip,
            );
            let shown = if value.is_empty() { placeholder } else { value };
            let color = if value.is_empty() {
                crate::geom::LINE
            } else {
                node.style.color
            };
            let inset = inset(node, 8.0, 12.0);
            paint_string(
                draw,
                shown,
                node,
                inset,
                text_style(node),
                color.scale_alpha(opacity),
                false,
            );
        }
        Widget::Image { src, .. } => match &node.image {
            Some(picture) => paint_picture(draw, picture, node.frame, radius, opacity, clip),
            None => {
                fill_round(
                    draw,
                    node.frame,
                    radius,
                    crate::geom::LINE.scale_alpha(opacity),
                    clip,
                );
                paint_string(
                    draw,
                    src,
                    node,
                    Padding::all(4.0),
                    12.0.into(),
                    crate::geom::INK.scale_alpha(opacity),
                    false,
                );
            }
        },
        Widget::Stub { api } => {
            fill_round(
                draw,
                node.frame,
                radius,
                crate::geom::STUB.scale_alpha(opacity * 0.85),
                clip,
            );
            let caption = format!("missing {api}");
            let color = Color::rgb(255, 248, 240).scale_alpha(opacity);
            let inset = Padding {
                top: 8.0,
                right: 6.0,
                bottom: 8.0,
                left: 6.0,
            };
            paint_string(draw, &caption, node, inset, 14.0.into(), color, false);
        }
        Widget::View | Widget::Scroll => {}
    }
    if node.style.border_width > 0.0 {
        if let Some(color) = node.style.border {
            ring(
                draw,
                node.frame,
                radius,
                node.style.border_width,
                color.scale_alpha(opacity),
                clip,
            );
        }
    }
}

fn paint_lines(draw: &mut dyn Draw, text: &str, node: &Node, center: bool, opacity: f32) {
    let mut inset = inset(node, text_inset(node), text_inset(node));
    if matches!(node.widget, Widget::Button(_)) {
        // A button's caption sits in its middle, however tall it is.
        let style = text_style(node);
        let width = (node.frame.w - inset.horizontal()).max(1.0);
        let tall = layout_text(text, style, width).len() as f32 * line_height(style);
        inset.top += ((node.frame.h - inset.top - inset.bottom - tall) * 0.5).max(0.0);
    }
    paint_string(
        draw,
        text,
        node,
        inset,
        text_style(node),
        node.style.color.scale_alpha(opacity),
        center,
    );
}

fn paint_string(
    draw: &mut dyn Draw,
    text: &str,
    node: &Node,
    inset: Padding,
    style: TextStyle,
    color: Color,
    center: bool,
) {
    let x = node.frame.x + inset.left;
    let y = node.frame.y + inset.top;
    let max_width = (node.frame.w - inset.horizontal()).max(1.0);
    let clip = node.clip;
    let step = line_height(style);
    for (index, line) in layout_text(text, style, max_width).iter().enumerate() {
        let slack = if center {
            (max_width - one_line_width(line, style)).max(0.0) * 0.5
        } else {
            0.0
        };
        for glyph in glyphs(line, style, (x, y), (slack, index as f32 * step)) {
            for (row, coverage) in glyph.rows().enumerate() {
                let py = glyph.y + row as i32;
                let hidden = (py + 1) as f32 <= clip.y || py as f32 >= clip.y + clip.h;
                if !hidden {
                    // An emoji's pixels come in colours of their own.
                    let own = glyph.own_colors(row);
                    let seen = f32::from(color.a) / 255.0;
                    let ink = coverage.iter().enumerate().map(|(at, &share)| {
                        match own.map(|own| &own[at * 4..at * 4 + 4]) {
                            Some(&[r, g, b, cover]) if cover > 0 => {
                                Color::rgba(r, g, b, cover).scale_alpha(seen)
                            }
                            _ => color.scale_alpha(f32::from(share) / 255.0),
                        }
                    });
                    fill_row(draw, glyph.x, py, ink, clip);
                }
            }
        }
    }
}

/// Paints a run of pixels on one row, merging neighbours of the same colour.
fn fill_row(draw: &mut dyn Draw, x: i32, y: i32, colors: impl Iterator<Item = Color>, clip: Rect) {
    let mut emit = |start: i32, end: i32, color: Color| {
        if color.a > 0 && end > start {
            draw.fill_rect(
                start as f32,
                y as f32,
                (end - start) as f32,
                1.0,
                color,
                Some(clip),
            );
        }
    };
    let mut start = x;
    let mut end = x;
    let mut current = Color::rgba(0, 0, 0, 0);
    for color in colors {
        if color != current {
            emit(start, end, current);
            start = end;
            current = color;
        }
        end += 1;
    }
    emit(start, end, current);
}

/// Paints every pixel of `rect` that `clip` leaves visible with the colour `at` gives it.
fn shade(draw: &mut dyn Draw, rect: Rect, clip: Rect, at: impl Fn(i32, i32) -> Color) {
    let seen = rect.intersect(clip);
    let (x0, x1) = (seen.x.floor() as i32, (seen.x + seen.w).ceil() as i32);
    for py in seen.y.floor() as i32..(seen.y + seen.h).ceil() as i32 {
        fill_row(draw, x0, py, (x0..x1).map(|px| at(px, py)), clip);
    }
}

/// `rect` moved onto whole pixels, so smoothed edges fall on pixel boundaries.
fn snap(rect: Rect) -> Rect {
    let (x, y) = (rect.x.round(), rect.y.round());
    Rect::new(
        x,
        y,
        (rect.x + rect.w).round() - x,
        (rect.y + rect.h).round() - y,
    )
}

/// Share of the pixel at (px, py) that lies inside `rect` with rounded corners.
fn coverage(rect: Rect, radius: f32, px: i32, py: i32) -> f32 {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return 0.0;
    }
    let (half_w, half_h) = (rect.w * 0.5, rect.h * 0.5);
    let r = radius.clamp(0.0, half_w.min(half_h));
    let qx = (px as f32 + 0.5 - rect.x - half_w).abs() - (half_w - r);
    let qy = (py as f32 + 0.5 - rect.y - half_h).abs() - (half_h - r);
    let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
    (0.5 - outside).clamp(0.0, 1.0)
}

fn fill_round(draw: &mut dyn Draw, rect: Rect, radius: f32, color: Color, clip: Rect) {
    if radius <= 0.0 {
        draw.fill_rect(rect.x, rect.y, rect.w, rect.h, color, Some(clip));
        return;
    }
    let rect = snap(rect);
    shade(draw, rect, clip, |px, py| {
        color.scale_alpha(coverage(rect, radius, px, py))
    });
}

/// A border `width` thick, drawn just inside `rect`.
fn ring(draw: &mut dyn Draw, rect: Rect, radius: f32, width: f32, color: Color, clip: Rect) {
    let outer = snap(rect);
    let inner = Rect::new(
        outer.x + width,
        outer.y + width,
        outer.w - 2.0 * width,
        outer.h - 2.0 * width,
    );
    shade(draw, outer, clip, |px, py| {
        color.scale_alpha(coverage(outer, radius, px, py) - coverage(inner, radius - width, px, py))
    });
}

/// Scales the picture until it covers `rect`, then shows its middle.
fn paint_picture(
    draw: &mut dyn Draw,
    picture: &Frame,
    rect: Rect,
    radius: f32,
    opacity: f32,
    clip: Rect,
) {
    let rect = snap(rect);
    let (pw, ph) = (picture.width as f32, picture.height as f32);
    if pw < 1.0 || ph < 1.0 || rect.w < 1.0 || rect.h < 1.0 {
        return;
    }
    // Picture pixels per screen pixel.
    let step = (pw / rect.w).min(ph / rect.h);
    let left = (pw - rect.w * step) * 0.5;
    let top = (ph - rect.h * step) * 0.5;
    shade(draw, rect, clip, |px, py| {
        let sx = left + (px as f32 - rect.x) * step;
        let sy = top + (py as f32 - rect.y) * step;
        average(picture, sx, sy, step).scale_alpha(opacity * coverage(rect, radius, px, py))
    });
}

/// Mean colour of the picture pixels under the square at (x, y) with side `side`.
fn average(picture: &Frame, x: f32, y: f32, side: f32) -> Color {
    let span = |from: f32, limit: u32| {
        let first = (from.floor().max(0.0) as u32).min(limit - 1);
        let last = ((from + side).ceil() as u32).clamp(first + 1, limit);
        first..last
    };
    // Weight colour by opacity, so see-through pixels do not darken an edge.
    let (mut r, mut g, mut b, mut a, mut count) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for py in span(y, picture.height) {
        for px in span(x, picture.width) {
            let i = (py as usize * picture.width as usize + px as usize) * 4;
            let alpha = u64::from(picture.pixels[i + 3]);
            r += u64::from(picture.pixels[i]) * alpha;
            g += u64::from(picture.pixels[i + 1]) * alpha;
            b += u64::from(picture.pixels[i + 2]) * alpha;
            a += alpha;
            count += 1;
        }
    }
    if a == 0 {
        return Color::rgba(0, 0, 0, 0);
    }
    Color::rgba(
        (r / a) as u8,
        (g / a) as u8,
        (b / a) as u8,
        (a / count) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{Align, AxisSize, Edges, Position, ACCENT, PAPER};

    fn text(content: &str) -> Node {
        let mut node = Node::new(Widget::Text(content.into()));
        node.label = content.into();
        node.style.font_size = 14.0;
        node
    }

    #[test]
    fn column_stacks_and_flex_child_fills_the_rest() {
        let mut surface = Surface::new(100.0, 100.0);
        surface.nodes[0].style.direction = Direction::Column;
        let top = surface.add(0, text("Hi"));
        let mut grow = Node::new(Widget::View);
        grow.style.flex_grow = 1.0;
        grow.style.background = Some(ACCENT);
        let grown = surface.add(0, grow);
        layout(&mut surface);
        assert!(surface.nodes[top].frame.y < surface.nodes[grown].frame.y);
        assert!((surface.nodes[grown].frame.y + surface.nodes[grown].frame.h - 100.0).abs() < 1.0);
        assert!(surface.nodes[grown].frame.h > 40.0);
    }

    #[test]
    fn row_places_buttons_side_by_side() {
        let mut surface = Surface::new(300.0, 80.0);
        surface.nodes[0].style.direction = Direction::Row;
        surface.nodes[0].style.align = Align::Center;
        let mut left = Node::new(Widget::Button("Open".into()));
        left.label = "Open".into();
        left.style.color = PAPER;
        let mut right = Node::new(Widget::Button("Send".into()));
        right.label = "Send".into();
        let a = surface.add(0, left);
        let b = surface.add(0, right);
        layout(&mut surface);
        assert!(
            surface.nodes[b].frame.x >= surface.nodes[a].frame.x + surface.nodes[a].frame.w - 1.0
        );
    }

    #[test]
    fn scroll_moves_children_and_clips_hits() {
        let mut surface = Surface::new(100.0, 50.0);
        let mut scroller = Node::new(Widget::Scroll);
        scroller.style.flex_grow = 1.0;
        let scroll = surface.add(0, scroller);
        for index in 0..3 {
            let mut row = Node::new(Widget::View);
            row.style.height = AxisSize::Px(30.0);
            row.style.background = Some(ACCENT);
            row.test_id = format!("row-{index}");
            surface.add(scroll, row);
        }
        layout(&mut surface);
        let first = surface.nodes[scroll].children[0];
        assert!(surface.nodes[first].frame.y < 1.0);
        surface.nodes[scroll].scroll_y = 30.0;
        layout(&mut surface);
        assert!(surface.nodes[first].frame.y < -20.0);
        let hit = hit_test(&surface, 10.0, 10.0).unwrap();
        assert_eq!(surface.nodes[hit].test_id, "row-1");
        let tree = accessibility(&surface);
        let rows = &tree.children[0].children;
        assert!(!rows[0].visible);
        assert!(rows[1].visible);
    }

    #[test]
    fn button_hit_and_paint_cover_its_frame() {
        let mut surface = Surface::new(120.0, 80.0);
        let mut button = Node::new(Widget::Button("Go".into()));
        button.label = "Go".into();
        button.style.color = PAPER;
        button.style.background = Some(ACCENT);
        button.test_id = "go".into();
        let id = surface.add(0, button);
        surface.nodes[0].style.align = Align::Start;
        layout(&mut surface);
        let frame = surface.nodes[id].frame;
        let (x, y) = frame.center();
        assert_eq!(hit_test(&surface, x, y), Some(id));
        let pixels = paint(&surface, 1.0);
        let px = pixels
            .pixel((frame.x + 2.0) as i32, (frame.y + 2.0) as i32)
            .unwrap();
        assert_eq!(px.r, ACCENT.r);
        assert_eq!(px.g, ACCENT.g);
        let encoded = encode_stamps(
            surface.width as u32,
            surface.height as u32,
            &collect_stamps(&surface, 1.0),
        );
        let (width, height, stamps) = decode_stamps(&encoded).unwrap();
        let replay = rasterize_stamps(width, height, &stamps);
        assert_eq!(replay.pixels, pixels.pixels);
    }

    #[test]
    fn zero_opacity_shows_the_desk() {
        let surface = Surface::new(20.0, 20.0);
        let pixels = paint(&surface, 0.0);
        assert_eq!(pixels.pixel(1, 1).unwrap(), DESK);
    }

    // --- Phase 3: real flexbox via Taffy --------------------------------------

    fn fixed_box(w: f32, h: f32) -> Node {
        let mut node = Node::new(Widget::View);
        node.style.width = AxisSize::Px(w);
        node.style.height = AxisSize::Px(h);
        node
    }

    #[test]
    fn flex_wrap_moves_the_overflowing_child_to_the_next_line() {
        let mut s = Surface::new(100.0, 100.0);
        s.nodes[0].style.direction = Direction::Row;
        s.nodes[0].style.wrap = true;
        for _ in 0..3 {
            s.add(0, fixed_box(40.0, 20.0));
        }
        layout(&mut s);
        let kids = s.nodes[0].children.clone();
        // Two 40px boxes fit in 100px; the third wraps onto a second row.
        assert!((s.nodes[kids[0]].frame.y - s.nodes[kids[1]].frame.y).abs() < 0.5);
        assert!(s.nodes[kids[2]].frame.y > s.nodes[kids[0]].frame.y + 10.0);
        assert!(s.nodes[kids[2]].frame.x < s.nodes[kids[1]].frame.x);
    }

    #[test]
    fn flex_basis_sets_the_main_size() {
        let mut s = Surface::new(100.0, 200.0);
        s.nodes[0].style.direction = Direction::Column;
        let mut a = Node::new(Widget::View);
        a.style.flex_basis = AxisSize::Px(40.0);
        let id = s.add(0, a);
        layout(&mut s);
        assert!((s.nodes[id].frame.h - 40.0).abs() < 0.5);
    }

    #[test]
    fn flex_shrink_gives_space_back_when_overflowing() {
        let mut s = Surface::new(100.0, 100.0);
        s.nodes[0].style.direction = Direction::Row;
        let make = || {
            let mut n = fixed_box(80.0, 20.0);
            n.style.flex_shrink = 1.0;
            n
        };
        let a = s.add(0, make());
        let b = s.add(0, make());
        layout(&mut s);
        // 80 + 80 shrink equally to fill the 100px row.
        assert!(s.nodes[a].frame.w < 80.0);
        assert!((s.nodes[a].frame.w + s.nodes[b].frame.w - 100.0).abs() < 1.0);
    }

    #[test]
    fn absolute_child_uses_its_inset_and_leaves_the_flow() {
        let mut s = Surface::new(200.0, 200.0);
        s.nodes[0].style.direction = Direction::Column;
        let flow = s.add(0, fixed_box(30.0, 30.0));
        let mut abs = fixed_box(40.0, 40.0);
        abs.style.position = Position::Absolute;
        abs.style.inset.left = AxisSize::Px(20.0);
        abs.style.inset.top = AxisSize::Px(50.0);
        let abs_id = s.add(0, abs);
        layout(&mut s);
        assert!((s.nodes[abs_id].frame.x - 20.0).abs() < 0.5);
        assert!((s.nodes[abs_id].frame.y - 50.0).abs() < 0.5);
        // The in-flow sibling ignores the absolute child and stays at the top.
        assert!((s.nodes[flow].frame.y - 0.0).abs() < 0.5);
    }

    #[test]
    fn margin_offsets_a_child_from_its_edges() {
        let mut s = Surface::new(200.0, 200.0);
        s.nodes[0].style.direction = Direction::Column;
        s.nodes[0].style.align = Align::Start;
        let mut a = fixed_box(30.0, 30.0);
        a.style.margin = Edges::all(AxisSize::Px(10.0));
        let id = s.add(0, a);
        layout(&mut s);
        assert!((s.nodes[id].frame.x - 10.0).abs() < 0.5);
        assert!((s.nodes[id].frame.y - 10.0).abs() < 0.5);
    }

    #[test]
    fn aspect_ratio_derives_height_from_width() {
        let mut s = Surface::new(200.0, 200.0);
        s.nodes[0].style.align = Align::Start;
        let mut a = Node::new(Widget::View);
        a.style.width = AxisSize::Px(80.0);
        a.style.aspect_ratio = Some(2.0);
        let id = s.add(0, a);
        layout(&mut s);
        assert!((s.nodes[id].frame.w - 80.0).abs() < 0.5);
        assert!((s.nodes[id].frame.h - 40.0).abs() < 0.5);
    }

    #[test]
    fn a_text_is_as_big_as_its_words_plus_its_inset() {
        let size = |inset: Option<f32>| {
            let mut s = Surface::new(200.0, 200.0);
            s.nodes[0].style.align = Align::Start;
            let mut text = Node::new(Widget::Text("Hello".into()));
            if let Some(inset) = inset {
                text.style.text_inset = inset;
            }
            let id = s.add(0, text);
            layout(&mut s);
            (s.nodes[id].frame.w, s.nodes[id].frame.h)
        };
        let (words, line) = (one_line_width("Hello", 16.0), line_height(16.0));
        let (w, h) = size(Some(0.0));
        assert!((w - words).abs() < 0.5 && (h - line).abs() < 0.5);
        let (w, h) = size(None);
        assert!((w - words - 8.0).abs() < 0.5 && (h - line - 8.0).abs() < 0.5);
    }

    #[test]
    fn a_caption_keeps_its_room_whatever_the_text_inset() {
        let height = |inset: f32| {
            let mut s = Surface::new(200.0, 200.0);
            let mut button = Node::new(Widget::Button("Go".into()));
            button.style.text_inset = inset;
            let id = s.add(0, button);
            layout(&mut s);
            s.nodes[id].frame
        };
        assert_eq!(height(0.0), height(4.0));
    }
}
