//! View tree, flex subset, hit testing, accessibility, and paint.
//!
//! Layout is a single column/row pass. A child with `flex_grow` and an auto
//! main size takes free space in the parent. Scroll views keep an offset and
//! clip their children to the viewport. Off-screen rows stay in the
//! accessibility tree with `visible: false`.

use std::sync::Arc;

use crate::font::{
    box_side, glyphs, layout_text, line_height, one_line_width, TextStyle, APPLE_TEXT,
};
use crate::frame::Frame;
use crate::geom::{
    Align, AxisSize, Color, Direction, Fit, Justify, Padding, Position, Rect, Style, DESK,
    TEXT_INSET,
};
use taffy::geometry::{Point as TPoint, Rect as TRect, Size as TSize};
use taffy::style::{
    AlignContent, AlignItems, Dimension, Display, FlexDirection, FlexWrap, JustifyContent,
    LengthPercentage, LengthPercentageAuto, Overflow, Position as TPosition,
};
use taffy::style_helpers::{auto, length, percent};
use taffy::{AvailableSpace, NodeId, Style as TStyle, TaffyTree};

#[derive(Clone, Debug, PartialEq)]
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

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub widget: Widget,
    pub style: Style,
    pub children: Vec<usize>,
    pub parent: Option<usize>,
    pub test_id: String,
    pub label: String,
    pub command: String,
    pub field_name: String,
    /// Where each line of the text stands in the room it has: 0 is left, 0.5 the
    /// middle and 1 right.
    pub text_align: f32,
    pub frame: Rect,
    /// The part of the node that can be touched and counts as visible: what
    /// every view around it leaves of its frame.
    pub clip: Rect,
    /// The part of the node that is drawn. What sticks out of a view still
    /// shows, as on a phone, unless the view is a scroll view or cuts it.
    pub drawn: Rect,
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
            text_align: 0.0,
            frame: Rect::new(0.0, 0.0, 0.0, 0.0),
            clip: Rect::new(0.0, 0.0, 0.0, 0.0),
            drawn: Rect::new(0.0, 0.0, 0.0, 0.0),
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
        root.drawn = root.frame;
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

    let screen = Rect::new(0.0, 0.0, width, height);
    read_back(
        &tree,
        surface,
        (root_t, root),
        Origin::default(),
        (screen, screen),
    );
}

/// Where a parent's own corner is: as the layout worked it out, and as the
/// screen shows it, which is moved by scrolling and by the phone's pixels.
#[derive(Clone, Copy, Default)]
struct Origin {
    exact: (f32, f32),
    shown: (f32, f32),
}

/// A length moved onto the phone's pixels, `grid` of them to a unit, as Yoga
/// moves it: to the nearest pixel, a half going up.
fn on_grid(value: f32, grid: u8) -> f32 {
    let scaled = f64::from(value) * f64::from(grid);
    let up = scaled - scaled.floor() > 0.5 - 0.0001;
    ((scaled.floor() + f64::from(u8::from(up))) / f64::from(grid)) as f32
}

/// The same for a text, whose place Yoga takes down to the pixel it starts in
/// and whose far edge it takes up, so that no word loses its last pixel.
fn text_on_grid(value: f32, grid: u8, up: bool) -> f32 {
    let scaled = f64::from(value) * f64::from(grid);
    let near = scaled.round();
    // Yoga works in fewer digits, so this close counts as on the pixel.
    let whole = if (scaled - near).abs() < 0.001 {
        near
    } else if up {
        scaled.ceil()
    } else {
        scaled.floor()
    };
    (whole / f64::from(grid)) as f32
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
        flex_direction: match (style.direction, style.reversed) {
            (Direction::Row, false) => FlexDirection::Row,
            (Direction::Row, true) => FlexDirection::RowReverse,
            (Direction::Column, false) => FlexDirection::Column,
            (Direction::Column, true) => FlexDirection::ColumnReverse,
        },
        flex_wrap: match (style.wrap, style.wrap_reversed) {
            (false, _) => FlexWrap::NoWrap,
            (true, false) => FlexWrap::Wrap,
            (true, true) => FlexWrap::WrapReverse,
        },
        size: TSize {
            width: dim(width),
            height: dim(height),
        },
        min_size: TSize {
            width: lpa(style.min_width),
            height: lpa(style.min_height),
        },
        max_size: TSize {
            width: if style.max_width != AxisSize::Auto {
                lpa(style.max_width)
            } else if in_row
                && matches!(width, AxisSize::Auto)
                && style.position == Position::Relative
            {
                percent(1.0)
            } else {
                auto()
            },
            height: lpa(style.max_height),
        },
        align_content: AlignContent::FLEX_START,
        padding: TRect {
            left: length(style.padding.left),
            right: length(style.padding.right),
            top: length(style.padding.top),
            bottom: length(style.padding.bottom),
        },
        // A border takes room inside its box, as padding does.
        border: TRect {
            left: length(style.border_width + style.side_borders.left),
            right: length(style.border_width + style.side_borders.right),
            top: length(style.border_width + style.side_borders.top),
            bottom: length(style.border_width + style.side_borders.bottom),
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
    (tnode, id): (NodeId, usize),
    origin: Origin,
    (clip, drawn): (Rect, Rect),
) {
    let (loc, size) = {
        let l = tree.layout(tnode).expect("layout");
        (l.location, l.size)
    };
    let (w, h) = (size.width.max(0.0), size.height.max(0.0));
    let exact = (origin.exact.0 + loc.x, origin.exact.1 + loc.y);
    let grid = surface.nodes[id].style.phone_pixels.max(1);
    let frame = if grid == 1 {
        Rect::new(origin.shown.0 + loc.x, origin.shown.1 + loc.y, w, h)
    } else {
        // A phone puts every box on its pixels the way Yoga does: the place
        // within its parent goes to the nearest pixel, and each size is what
        // lies between the box's two edges once both are on a pixel.
        let text = matches!(surface.nodes[id].widget, Widget::Text(_));
        let start = |value: f32| match text {
            true => text_on_grid(value, grid, false),
            false => on_grid(value, grid),
        };
        // A text as long as whole pixels keeps that length.
        let end = |from: f32, size: f32| match text {
            true => {
                let whole = text_on_grid(size, grid, false) == text_on_grid(size, grid, true);
                text_on_grid(from + size, grid, !whole)
            }
            false => on_grid(from + size, grid),
        };
        Rect::new(
            origin.shown.0 + start(loc.x),
            origin.shown.1 + start(loc.y),
            end(exact.0, w) - start(exact.0),
            end(exact.1, h) - start(exact.1),
        )
    };
    let self_clip = clip.intersect(frame);
    surface.nodes[id].frame = frame;
    surface.nodes[id].clip = self_clip;
    surface.nodes[id].drawn = drawn.intersect(frame);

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
        child_dy = if grid == 1 {
            -clamped
        } else {
            -on_grid(clamped, grid)
        };
    }

    let inside = Origin {
        exact,
        shown: (frame.x, frame.y + child_dy),
    };
    // What sticks out of a view still shows, as on a phone. Only the screen,
    // a scroll view and a view told to cut off what lies outside them.
    let node = &surface.nodes[id];
    let cuts = id == surface.root || matches!(node.widget, Widget::Scroll) || node.style.cuts;
    let within = if cuts { drawn.intersect(frame) } else { drawn };
    for (index, &cid) in children.iter().enumerate() {
        let child = (tchildren[index], cid);
        read_back(tree, surface, child, inside, (self_clip, within));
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

/// How far down each line of a node's text starts after the one before it.
fn line_step(node: &Node) -> f32 {
    let own = || line_height(text_style(node));
    node.style.line_height.unwrap_or_else(own)
}

/// A node's text broken into the lines it shows, at most as many as it may
/// take. What does not fit on the last one is cut, and an ellipsis says so.
fn lines_of(text: &str, node: &Node, width: f32) -> Vec<String> {
    let style = text_style(node);
    let mut lines = layout_text(text, style, width);
    let Some(most) = node.style.max_lines.filter(|most| lines.len() > *most) else {
        return lines;
    };
    let rest = lines.split_off(most - 1).join(" ");
    let ends: Vec<usize> = rest.char_indices().map(|(at, _)| at).collect();
    // An iPhone sets the ellipsis apart, with no kerning between it and the last
    // letter, and so does this. Inter has no kerning here and no glyph for the
    // character that keeps the two apart.
    let apart = if style.apple && APPLE_TEXT {
        "\u{200c}"
    } else {
        ""
    };
    let dots = one_line_width("…", style);
    let wide = |end: usize| one_line_width(rest[..end].trim_end(), style) + dots;
    let fits = ends.partition_point(|&end| wide(end) <= width);
    let end = ends[fits.saturating_sub(1)];
    lines.push(format!("{}{apart}…", rest[..end].trim_end()));
    lines
}

/// A node's children from the one drawn first to the one drawn last.
fn in_order(surface: &Surface, id: usize) -> Vec<usize> {
    let mut children = surface.nodes[id].children.clone();
    children.sort_by_key(|&child| surface.nodes[child].style.z_index);
    children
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
    let edges = 2.0 * node.style.border_width;
    let control = |border_box: f32, padding: f32| (border_box - padding - edges).max(0.0);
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
    let text_h = |text: &str| {
        let width = (fill - around_x(text_inset(node))).max(1.0);
        lines_of(text, node, width).len() as f32 * line_step(node)
    };
    let height = match &node.widget {
        Widget::Text(t) if t.is_empty() => 0.0,
        Widget::Text(t) => {
            // With a line height of its own an iPhone's text is always a little
            // over its lines, so it gets the next phone pixel even when they end
            // on one. Read from iOS 26.5 for 60 sizes, line heights and lengths.
            let over = if node.style.line_height.is_some() && fs.apple {
                0.01
            } else {
                0.0
            };
            box_side(text_h(t) + over, fs) + around_y(text_inset(node))
        }
        Widget::Button(l) => control(44.0, pad.vertical()).max(text_h(l) + around_y(8.0)),
        Widget::TextField { .. } if node.style.plain_field => box_side(line_step(node), fs),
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
    for child in in_order(surface, id).into_iter().rev() {
        if let Some(hit) = hit_walk(surface, child, x, y) {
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
    let opacity = opacity * node.style.opacity;
    if opacity <= 0.0 {
        return;
    }
    // Rounding to whole pixels would leave a 1px edge of a fully clipped node.
    if node.drawn.w > 0.0 && node.drawn.h > 0.0 {
        paint_own(draw, node, opacity);
    }
    for child in in_order(surface, id) {
        paint_node(draw, surface, child, opacity);
    }
}

// Text, corners and pictures all end as plain pixel-row fills, so a second
// painter that only knows `fill_rect` replays them exactly.

fn paint_own(draw: &mut dyn Draw, node: &Node, opacity: f32) {
    let clip = node.drawn;
    let radius = node.style.radius;
    let grid = node.style.phone_pixels.max(1);
    let bg = match node.widget {
        // A button that holds other views has no colour unless it is given one.
        Widget::Button(_) if node.children.is_empty() => {
            Some(node.style.background.unwrap_or(crate::geom::ACCENT))
        }
        Widget::TextField { .. } if !node.style.plain_field => {
            Some(node.style.background.unwrap_or(crate::geom::FIELD))
        }
        _ => node.style.background,
    };
    let bg = bg.map(|bg| bg.scale_alpha(opacity));
    let border = node
        .style
        .border
        .filter(|_| node.style.border_width > 0.0)
        .map(|color| (node.style.border_width, color.scale_alpha(opacity)));
    // A picture's border lies over the picture. Any other border is drawn
    // with the background, so the two meet as they do on a phone.
    let over_picture = matches!(node.widget, Widget::Image { .. });
    let with_fill = border.filter(|_| !over_picture);
    paint_box(draw, node.frame, radius, (bg, with_fill), clip, grid);
    if let Some(color) = node.style.border {
        let (at, sides) = (snap(node.frame, grid), node.style.side_borders);
        // As with any border, at least one of the phone's pixels, and whole ones.
        let thick = |side: f32| match grid {
            1 => side,
            _ if side > 0.0 => on_grid(side, grid).max(1.0 / f32::from(grid)),
            _ => 0.0,
        };
        let (right, bottom) = (thick(sides.right), thick(sides.bottom));
        for line in [
            Rect::new(at.x, at.y, at.w, thick(sides.top)),
            Rect::new(at.x, at.y + at.h - bottom, at.w, bottom),
            Rect::new(at.x, at.y, thick(sides.left), at.h),
            Rect::new(at.x + at.w - right, at.y, right, at.h),
        ] {
            if line.w > 0.0 && line.h > 0.0 {
                let color = Some(color.scale_alpha(opacity));
                paint_box(draw, line, 0.0, (color, None), clip, grid);
            }
        }
    }
    match &node.widget {
        Widget::Button(label) => paint_lines(draw, label, node, 0.5, opacity),
        Widget::Text(text) => paint_lines(draw, text, node, node.text_align, opacity),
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
            let plain = node.style.plain_field;
            if !plain {
                let line = Some((1.0, border.scale_alpha(opacity)));
                paint_box(draw, node.frame, radius, (None, line), clip, grid);
            }
            let shown = if value.is_empty() { placeholder } else { value };
            let color = match (value.is_empty(), plain) {
                (true, true) => crate::geom::PHONE_PLACEHOLDER,
                (true, false) => crate::geom::LINE,
                (false, _) => node.style.color,
            };
            let mut inset = if plain {
                node.style.padding
            } else {
                inset(node, 8.0, 12.0)
            };
            if plain {
                let edges = 2.0 * node.style.border_width;
                let room = node.frame.h - edges - inset.vertical();
                inset.top += (room - line_step(node)) * 0.5;
            }
            paint_string(
                draw,
                shown,
                node,
                inset,
                text_style(node),
                color.scale_alpha(opacity),
                node.text_align,
            );
        }
        Widget::Image { src, .. } => match &node.image {
            Some(picture) => {
                let (whole, inside) = (node.frame, clip.intersect(node.frame));
                let mut paint = |picture: &Frame, at, radius, clip| {
                    let stretch = node.style.fit == Fit::Stretch;
                    paint_picture(draw, picture, at, (radius, opacity), stretch, clip, grid);
                };
                match node.style.fit {
                    Fit::Cover | Fit::Stretch => paint(picture, whole, radius, clip),
                    Fit::Contain => paint(picture, contained(picture, whole, false), 0.0, clip),
                    Fit::Center => paint(picture, contained(picture, whole, true), 0.0, clip),
                    Fit::Repeat => match repeated(picture, whole) {
                        Some((all, at)) => paint(&all, at, 0.0, inside),
                        None => paint(picture, contained(picture, whole, true), 0.0, clip),
                    },
                }
            }
            None => {
                let missing = Some(crate::geom::LINE.scale_alpha(opacity));
                paint_box(draw, node.frame, radius, (missing, None), clip, grid);
                paint_string(
                    draw,
                    src,
                    node,
                    Padding::all(4.0),
                    12.0.into(),
                    crate::geom::INK.scale_alpha(opacity),
                    0.0,
                );
            }
        },
        Widget::Stub { api } => {
            let stub = Some(crate::geom::STUB.scale_alpha(opacity * 0.85));
            paint_box(draw, node.frame, radius, (stub, None), clip, grid);
            let caption = format!("missing {api}");
            let color = Color::rgb(255, 248, 240).scale_alpha(opacity);
            let inset = Padding {
                top: 8.0,
                right: 6.0,
                bottom: 8.0,
                left: 6.0,
            };
            paint_string(draw, &caption, node, inset, 14.0.into(), color, 0.0);
        }
        Widget::View | Widget::Scroll => {}
    }
    if over_picture {
        paint_box(draw, node.frame, radius, (None, border), clip, grid);
    }
}

fn paint_lines(draw: &mut dyn Draw, text: &str, node: &Node, align: f32, opacity: f32) {
    let mut inset = inset(node, text_inset(node), text_inset(node));
    if matches!(node.widget, Widget::Button(_)) {
        // A button's caption sits in its middle, however tall it is.
        let edges = 2.0 * node.style.border_width;
        let width = (node.frame.w - edges - inset.horizontal()).max(1.0);
        let tall = lines_of(text, node, width).len() as f32 * line_step(node);
        inset.top += ((node.frame.h - edges - inset.top - inset.bottom - tall) * 0.5).max(0.0);
    }
    paint_string(
        draw,
        text,
        node,
        inset,
        text_style(node),
        node.style.color.scale_alpha(opacity),
        align,
    );
}

fn paint_string(
    draw: &mut dyn Draw,
    text: &str,
    node: &Node,
    inset: Padding,
    style: TextStyle,
    color: Color,
    align: f32,
) {
    // The words start inside the border and the padding.
    let edge = node.style.border_width;
    let x = node.frame.x + edge + inset.left;
    let y = node.frame.y + edge + inset.top;
    let max_width = (node.frame.w - 2.0 * edge - inset.horizontal()).max(1.0);
    let clip = node.drawn;
    // Captions of Surface's own come in a size that is not the node's.
    let (lines, step) = if style == text_style(node) {
        (lines_of(text, node, max_width), line_step(node))
    } else {
        (layout_text(text, style, max_width), line_height(style))
    };
    let lead = (step - line_height(style)) * 0.5;
    for (index, line) in lines.iter().enumerate() {
        let slack = if align > 0.0 {
            (max_width - one_line_width(line, style)).max(0.0) * align
        } else {
            0.0
        };
        for glyph in glyphs(line, style, (x, y), (slack, index as f32 * step + lead)) {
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

/// `rect` with its edges on the phone's pixels, `grid` of them to a unit, so
/// that smoothed edges fall on pixel boundaries. On a phone's own pixels the
/// layout has put it there already, and this only takes out float noise.
fn snap(rect: Rect, grid: u8) -> Rect {
    let grid = f32::from(grid);
    let on = |v: f32| (v * grid).round() / grid;
    let (x, y) = (on(rect.x), on(rect.y));
    Rect::new(x, y, on(rect.x + rect.w) - x, on(rect.y + rect.h) - y)
}

/// The middles of the phone's pixels inside Surface's pixel `at`.
fn phone_pixels(at: i32, grid: u8) -> impl Iterator<Item = f32> {
    (0..grid).map(move |part| at as f32 + (f32::from(part) + 0.5) / f32::from(grid))
}

/// How far inside its rounded corner a phone cuts a picture, in the phone's
/// pixels. Measured against iOS 26.5 on round pictures, where this left the
/// fewest pixels off; a coloured box or a border is cut on the line.
const PICTURE_CORNER: f32 = 0.15;

/// How far the point (x, y) is outside `rect` with rounded corners, negative
/// when it is inside, and whether the nearest edge there is a round one.
fn outside(rect: Rect, radius: f32, x: f32, y: f32) -> (f32, bool) {
    let (half_w, half_h) = (rect.w * 0.5, rect.h * 0.5);
    let r = radius.clamp(0.0, half_w.min(half_h));
    let qx = (x - rect.x - half_w).abs() - (half_w - r);
    let qy = (y - rect.y - half_h).abs() - (half_h - r);
    let far = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
    (far, qx > 0.0 && qy > 0.0)
}

/// Share of the phone pixel with its middle at (x, y) that lies inside `rect`
/// with rounded corners. `corner` moves a round edge that many phone pixels in.
fn sample(rect: Rect, radius: f32, (x, y): (f32, f32), grid: u8, corner: f32) -> f32 {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return 0.0;
    }
    let (far, round) = outside(rect, radius, x, y);
    let moved = if round { corner } else { 0.0 };
    (0.5 - far * f32::from(grid) - moved).clamp(0.0, 1.0)
}

/// Share of the pixel at (px, py) that lies inside `rect` with rounded
/// corners: the mean over the phone's pixels in it, each smoothed at its edge.
fn coverage(rect: Rect, radius: f32, (px, py): (i32, i32), grid: u8, corner: f32) -> f32 {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return 0.0;
    }
    // A pixel whose middle is a whole pixel from the edge is all in or all out.
    let (far, _) = outside(rect, radius, px as f32 + 0.5, py as f32 + 0.5);
    if far.abs() >= 1.0 {
        return if far < 0.0 { 1.0 } else { 0.0 };
    }
    let mut sum = 0.0;
    for y in phone_pixels(py, grid) {
        for x in phone_pixels(px, grid) {
            sum += sample(rect, radius, (x, y), grid, corner);
        }
    }
    sum / f32::from(grid).powi(2)
}

/// A box's background and its border, `(width, colour)`, drawn just inside
/// `rect`. Either may be missing.
fn paint_box(
    draw: &mut dyn Draw,
    rect: Rect,
    radius: f32,
    (fill, border): (Option<Color>, Option<(f32, Color)>),
    clip: Rect,
    grid: u8,
) {
    if fill.is_none() && border.is_none() {
        return;
    }
    let placed = snap(rect, grid);
    let whole = |rect: Rect| {
        [rect.x, rect.y, rect.w, rect.h]
            .iter()
            .all(|v| v.fract() == 0.0)
    };
    if let (Some(fill), None, true) = (fill, border, radius <= 0.0) {
        // A plain box on whole pixels needs no smoothing. Off the phone's
        // pixels, Surface's own grid colours every pixel the box touches.
        if grid == 1 || whole(placed) {
            let rect = if grid == 1 { rect } else { placed };
            draw.fill_rect(rect.x, rect.y, rect.w, rect.h, fill, Some(clip));
            return;
        }
    }
    let rect = placed;
    // A phone draws a border a whole number of its pixels thick.
    let inner = border.map(|(width, _)| {
        let width = if grid == 1 {
            width
        } else {
            on_grid(width, grid)
        };
        let inner = Rect::new(
            rect.x + width,
            rect.y + width,
            rect.w - 2.0 * width,
            rect.h - 2.0 * width,
        );
        (inner, radius - width)
    });
    shade(draw, rect, clip, |px, py| {
        let at = (px, py);
        let outer = coverage(rect, radius, at, grid, 0.0);
        match (fill, border.zip(inner)) {
            (Some(fill), None) => fill.scale_alpha(outer),
            (None, Some(((_, line), (inner, inner_radius)))) => {
                line.scale_alpha(outer - coverage(inner, inner_radius, at, grid, 0.0))
            }
            (Some(fill), Some(((_, line), (inner, inner_radius)))) => {
                if coverage(inner, inner_radius, at, grid, 0.0) >= 1.0 {
                    return fill;
                }
                // The phone lays the border over the background on each of its
                // own pixels. Mixing them after averaging would darken the edge.
                let (mut kept, mut sum) = (0.0, [0.0f32; 3]);
                for y in phone_pixels(py, grid) {
                    for x in phone_pixels(px, grid) {
                        let out = sample(rect, radius, (x, y), grid, 0.0);
                        let within = sample(inner, inner_radius, (x, y), grid, 0.0);
                        let over = f32::from(line.a) / 255.0 * (out - within);
                        let under = f32::from(fill.a) / 255.0 * out * (1.0 - over);
                        kept += (1.0 - over) * (1.0 - f32::from(fill.a) / 255.0 * out);
                        let parts = [(line.r, fill.r), (line.g, fill.g), (line.b, fill.b)];
                        for (sum, (line, fill)) in sum.iter_mut().zip(parts) {
                            *sum += f32::from(line) * over + f32::from(fill) * under;
                        }
                    }
                }
                let count = f32::from(grid).powi(2);
                let seen = 1.0 - kept / count;
                if seen <= 0.0 {
                    return Color::rgba(0, 0, 0, 0);
                }
                let part = |sum: f32| (sum / (count * seen)).round().clamp(0.0, 255.0) as u8;
                let alpha = (seen * 255.0).round() as u8;
                Color::rgba(part(sum[0]), part(sum[1]), part(sum[2]), alpha)
            }
            (None, None) => Color::rgba(0, 0, 0, 0),
        }
    });
}

/// The picture pixels one screen pixel takes its colour from along one
/// direction, and the share each has. A phone takes each of its pixels from
/// between the two picture pixels around it, and a screen pixel is the mean
/// of the phone's, so it has at most two for each phone pixel.
#[derive(Clone, Copy, Default)]
struct Taps {
    at: [u32; 8],
    share: [f32; 8],
    count: usize,
}

/// The taps of each screen pixel from `first` on. Screen pixel `x` shows the
/// picture at `from + (x - start) * step`, and the picture is `limit` long.
fn taps(
    first: i32,
    count: usize,
    (start, from, step): (f32, f32, f32),
    limit: u32,
    grid: u8,
) -> Vec<Taps> {
    let mut all = vec![Taps::default(); count];
    for (pixel, taps) in (first..).zip(all.iter_mut()) {
        for x in phone_pixels(pixel, grid) {
            let place = from + (x - start) * step - 0.5;
            let near = place.floor();
            for (at, share) in [(near, 1.0 - (place - near)), (near + 1.0, place - near)] {
                let at = (at.max(0.0) as u32).min(limit - 1);
                let share = share / f32::from(grid);
                match taps.at[..taps.count].iter().position(|&had| had == at) {
                    Some(had) => taps.share[had] += share,
                    None => {
                        taps.at[taps.count] = at;
                        taps.share[taps.count] = share;
                        taps.count += 1;
                    }
                }
            }
        }
    }
    all
}

/// The largest box with the picture's own shape that fits the middle of `rect`.
/// The picture next to and below itself until it covers the box, and where that
/// goes. None when it would take too much memory.
fn repeated(picture: &Frame, rect: Rect) -> Option<(Frame, Rect)> {
    let one = contained(picture, rect, true);
    if one.w <= 0.0 || one.h <= 0.0 {
        return None;
    }
    let (across, down) = ((rect.w / one.w).ceil(), (rect.h / one.h).ceil());
    let pixels = picture.pixels.len() as f32 / 4.0;
    if across * down * pixels > 8_388_608.0 {
        return None;
    }
    let row = picture.width as usize * 4;
    let mut all = Vec::with_capacity((across * down * pixels) as usize * 4);
    for _ in 0..down as usize {
        for line in picture.pixels.chunks_exact(row) {
            for _ in 0..across as usize {
                all.extend_from_slice(line);
            }
        }
    }
    let frame = Frame {
        width: picture.width * across as u32,
        height: picture.height * down as u32,
        pixels: all,
    };
    let at = Rect::new(rect.x, rect.y, one.w * across, one.h * down);
    Some((frame, at))
}

/// Where a whole picture goes in the middle of its box, made larger to fill it
/// unless it keeps its size.
fn contained(picture: &Frame, rect: Rect, keeps_size: bool) -> Rect {
    let (pw, ph) = (picture.width.max(1) as f32, picture.height.max(1) as f32);
    let most = if keeps_size { 1.0 } else { f32::INFINITY };
    let scale = (rect.w / pw).min(rect.h / ph).min(most);
    let (w, h) = (pw * scale, ph * scale);
    Rect::new(
        rect.x + (rect.w - w) * 0.5,
        rect.y + (rect.h - h) * 0.5,
        w,
        h,
    )
}

/// Scales the picture until it covers `rect`, then shows its middle.
fn paint_picture(
    draw: &mut dyn Draw,
    picture: &Frame,
    rect: Rect,
    (radius, opacity): (f32, f32),
    stretch: bool,
    clip: Rect,
    grid: u8,
) {
    let rect = snap(rect, grid);
    let (pw, ph) = (picture.width as f32, picture.height as f32);
    if pw < 1.0 || ph < 1.0 || rect.w < 1.0 || rect.h < 1.0 {
        return;
    }
    // Picture pixels per screen pixel.
    let (mut wide_step, mut tall_step) = (pw / rect.w, ph / rect.h);
    if !stretch {
        wide_step = wide_step.min(tall_step);
        tall_step = wide_step;
    }
    let left = (pw - rect.w * wide_step) * 0.5;
    let top = (ph - rect.h * tall_step) * 0.5;
    if grid == 1 {
        shade(draw, rect, clip, |px, py| {
            let sx = left + (px as f32 - rect.x) * wide_step;
            let sy = top + (py as f32 - rect.y) * tall_step;
            average(picture, (sx, sy), (wide_step, tall_step))
                .scale_alpha(opacity * coverage(rect, radius, (px, py), grid, 0.0))
        });
        return;
    }
    let seen = rect.intersect(clip);
    let (x0, y0) = (seen.x.floor() as i32, seen.y.floor() as i32);
    let wide = ((seen.x + seen.w).ceil() as i32 - x0).max(0) as usize;
    let tall = ((seen.y + seen.h).ceil() as i32 - y0).max(0) as usize;
    let across = taps(x0, wide, (rect.x, left, wide_step), picture.width, grid);
    let down = taps(y0, tall, (rect.y, top, tall_step), picture.height, grid);
    shade(draw, rect, clip, |px, py| {
        let (across, down) = (&across[(px - x0) as usize], &down[(py - y0) as usize]);
        // Weight colour by opacity, so see-through pixels do not darken an edge.
        let mut sum = [0.0f32; 4];
        for (&row, &row_share) in down.at[..down.count].iter().zip(&down.share) {
            let row = row as usize * picture.width as usize;
            for (&column, &share) in across.at[..across.count].iter().zip(&across.share) {
                let i = (row + column as usize) * 4;
                let alpha = f32::from(picture.pixels[i + 3]) * row_share * share;
                sum[0] += f32::from(picture.pixels[i]) * alpha;
                sum[1] += f32::from(picture.pixels[i + 1]) * alpha;
                sum[2] += f32::from(picture.pixels[i + 2]) * alpha;
                sum[3] += alpha;
            }
        }
        if sum[3] <= 0.0 {
            return Color::rgba(0, 0, 0, 0);
        }
        let part = |of: f32| (of / sum[3]).round().clamp(0.0, 255.0) as u8;
        let cover = opacity * coverage(rect, radius, (px, py), grid, PICTURE_CORNER);
        Color::rgba(
            part(sum[0]),
            part(sum[1]),
            part(sum[2]),
            sum[3].round() as u8,
        )
        .scale_alpha(cover)
    });
}

/// Mean colour of the picture pixels under the square at (x, y) with side `side`.
fn average(picture: &Frame, (x, y): (f32, f32), (wide, tall): (f32, f32)) -> Color {
    let span = |from: f32, side: f32, limit: u32| {
        let first = (from.floor().max(0.0) as u32).min(limit - 1);
        let last = ((from + side).ceil() as u32).clamp(first + 1, limit);
        first..last
    };
    // Weight colour by opacity, so see-through pixels do not darken an edge.
    let (mut r, mut g, mut b, mut a, mut count) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for py in span(y, tall, picture.height) {
        for px in span(x, wide, picture.width) {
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
