//! Geometry and style. Colors accept `#RGB` and `#RRGGBB`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let raw = text.trim();
        let hex = raw.strip_prefix('#').unwrap_or(raw);
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |s: &str| u8::from_str_radix(s, 16).ok();
        match hex.len() {
            3 => Some(Self::rgb(
                byte(&hex[0..1])? * 17,
                byte(&hex[1..2])? * 17,
                byte(&hex[2..3])? * 17,
            )),
            6 => Some(Self::rgb(
                byte(&hex[0..2])?,
                byte(&hex[2..4])?,
                byte(&hex[4..6])?,
            )),
            8 => Some(Self::rgba(
                byte(&hex[0..2])?,
                byte(&hex[2..4])?,
                byte(&hex[4..6])?,
                byte(&hex[6..8])?,
            )),
            _ => None,
        }
    }

    pub fn scale_alpha(self, opacity: f32) -> Self {
        let a = (self.a as f32 * opacity.clamp(0.0, 1.0)).round() as u8;
        Self { a, ..self }
    }

    pub fn over(self, dst: Self) -> Self {
        let sa = self.a as f32 / 255.0;
        let da = dst.a as f32 / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 0.0 {
            return Self::rgba(0, 0, 0, 0);
        }
        let mix = |s: u8, d: u8| -> u8 {
            (((s as f32 * sa) + (d as f32 * da * (1.0 - sa))) / out_a).round() as u8
        };
        Self::rgba(
            mix(self.r, dst.r),
            mix(self.g, dst.g),
            mix(self.b, dst.b),
            (out_a * 255.0).round() as u8,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn center(self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    pub fn intersect(self, other: Self) -> Self {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.w).min(other.x + other.w);
        let y1 = (self.y + self.h).min(other.y + other.h);
        Self::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Column,
    Row,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AxisSize {
    Auto,
    Px(f32),
    Percent(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Stretch,
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Justify {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Relative,
    Absolute,
}

/// Per-side lengths, used for `margin` (defaults to 0) and the `inset`
/// (`top`/`right`/`bottom`/`left`, defaults to `auto`) of absolute children.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges {
    pub top: AxisSize,
    pub right: AxisSize,
    pub bottom: AxisSize,
    pub left: AxisSize,
}

impl Edges {
    pub const fn all(value: AxisSize) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

/// Per-side padding in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Padding {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Padding {
    pub const fn all(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }

    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }
}

/// The room around words that a `Text` has unless its app says otherwise, and
/// that a button's caption always has.
pub const TEXT_INSET: f32 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub direction: Direction,
    pub width: AxisSize,
    pub height: AxisSize,
    pub min_width: f32,
    pub min_height: f32,
    pub padding: Padding,
    pub gap: f32,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: AxisSize,
    pub wrap: bool,
    pub position: Position,
    pub inset: Edges,
    pub margin: Edges,
    pub aspect_ratio: Option<f32>,
    pub align: Align,
    /// Overrides the parent's `align` for this node. `None` is `alignSelf: auto`.
    pub align_self: Option<Align>,
    pub justify: Justify,
    pub background: Option<Color>,
    pub color: Color,
    pub font_size: f32,
    pub border: Option<Color>,
    pub border_width: f32,
    /// Corner radius of the background, border and picture.
    pub radius: f32,
    /// How heavy the text is, counted the way CSS does: 400 is regular.
    pub weight: u16,
    /// Text in Apple's typeface, as an iPhone draws it, where the computer
    /// can. See `font::APPLE_TEXT`.
    pub apple_text: bool,
    /// How many pixels the phone being matched has to a unit. Boxes, corners
    /// and pictures are then placed and drawn on those pixels and averaged
    /// down to Surface's one. 1 draws on Surface's own pixels.
    pub phone_pixels: u8,
    /// Cuts off what sticks out of the box, as React Native's
    /// `overflow: "hidden"` does. Without it, what sticks out still shows.
    pub cuts: bool,
    /// Room a `Text` keeps clear on every side of its words when its padding
    /// is smaller. React Native's `Text` keeps none, so its screens set 0.
    pub text_inset: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            direction: Direction::Column,
            width: AxisSize::Auto,
            height: AxisSize::Auto,
            min_width: 0.0,
            min_height: 0.0,
            padding: Padding::all(0.0),
            gap: 0.0,
            flex_grow: 0.0,
            flex_shrink: 0.0,
            flex_basis: AxisSize::Auto,
            wrap: false,
            position: Position::Relative,
            inset: Edges::all(AxisSize::Auto),
            margin: Edges::all(AxisSize::Px(0.0)),
            aspect_ratio: None,
            align: Align::Stretch,
            align_self: None,
            justify: Justify::Start,
            background: None,
            color: INK,
            font_size: 16.0,
            border: None,
            border_width: 0.0,
            radius: 0.0,
            weight: 400,
            apple_text: false,
            phone_pixels: 1,
            cuts: false,
            text_inset: TEXT_INSET,
        }
    }
}

pub const INK: Color = Color::rgb(24, 27, 34);
pub const PAPER: Color = Color::rgb(255, 255, 255);
pub const ACCENT: Color = Color::rgb(37, 99, 235);
pub const FIELD: Color = Color::rgb(247, 248, 250);
pub const LINE: Color = Color::rgb(150, 156, 168);
pub const DESK: Color = Color::rgb(26, 25, 22);
pub const STUB: Color = Color::rgb(138, 58, 43);
