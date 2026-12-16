//! Text measuring and glyph coverage with the bundled Inter typeface.
//!
//! `layout_text` is the wrap both measurement and paint use, so a label's box
//! matches its pixels. There is no kerning and no complex script shaping. A
//! character Inter lacks draws as its missing-glyph box.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use ab_glyph::{Font, FontRef, PxScale, PxScaleFont, ScaleFont};

/// Size and weight of a run of text. A bare font size means regular weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub bold: bool,
}

impl From<f32> for TextStyle {
    fn from(size: f32) -> Self {
        Self { size, bold: false }
    }
}

/// Float sums differ by order, so a line may overshoot its own measured width by this much.
pub static REGULAR: &[u8] = include_bytes!("../fonts/Inter-Regular.otf");
pub static SEMIBOLD: &[u8] = include_bytes!("../fonts/Inter-SemiBold.otf");

const SLACK: f32 = 0.01;

/// The face for `style`, scaled to its size. The font files are read in
/// place and a glyph's outline is parsed only when it is first drawn.
fn face(style: TextStyle) -> PxScaleFont<&'static FontRef<'static>> {
    static FACES: OnceLock<[FontRef<'static>; 2]> = OnceLock::new();
    let load = |bytes: &'static [u8]| FontRef::try_from_slice(bytes).expect("bundled font parses");
    let faces = FACES.get_or_init(|| [load(REGULAR), load(SEMIBOLD)]);
    let font = &faces[usize::from(style.bold)];
    // ab_glyph scales by the ascent-to-descent height; a font size is the em.
    let em = font.units_per_em().expect("bundled font has an em size");
    font.as_scaled(PxScale::from(style.size * font.height_unscaled() / em))
}

fn char_width(ch: char, style: TextStyle) -> f32 {
    let face = face(style);
    face.h_advance(face.glyph_id(ch))
}

pub fn line_height(style: impl Into<TextStyle>) -> f32 {
    let face = face(style.into());
    face.height() + face.line_gap()
}

pub fn one_line_width(text: &str, style: impl Into<TextStyle>) -> f32 {
    let style = style.into();
    text.chars().map(|ch| char_width(ch, style)).sum()
}

pub fn layout_text(text: &str, style: impl Into<TextStyle>, max_width: f32) -> Vec<String> {
    let style = style.into();
    let limit = max_width + SLACK;
    let space = char_width(' ', style);
    let mut lines = Vec::new();
    if text.is_empty() {
        return lines;
    }
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut width = 0.0;
        for word in paragraph.split_whitespace() {
            let word_width = one_line_width(word, style);
            if !line.is_empty() && width + space + word_width <= limit {
                line.push(' ');
                line.push_str(word);
                width += space + word_width;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            // A word wider than the line breaks wherever the line ends.
            width = 0.0;
            for ch in word.chars() {
                let ch_width = char_width(ch, style);
                if !line.is_empty() && width + ch_width > limit {
                    lines.push(std::mem::take(&mut line));
                    width = 0.0;
                }
                line.push(ch);
                width += ch_width;
            }
        }
        lines.push(line);
    }
    lines
}

pub fn block_height(text: &str, style: impl Into<TextStyle>, max_width: f32) -> f32 {
    let style = style.into();
    line_height(style) * layout_text(text, style, max_width).len() as f32
}

/// One character's ink. Coverage runs from 0 (paper) to 255 (solid).
pub struct Glyph {
    /// Left and top of the coverage, in pixels from the line's top-left corner.
    pub x: i32,
    pub y: i32,
    raster: Arc<Raster>,
}

impl Glyph {
    pub fn rows(&self) -> impl Iterator<Item = &[u8]> {
        self.raster.coverage.chunks(self.raster.width)
    }
}

/// A character drawn at one size: its coverage and where that sits against
/// the pen position on the baseline.
struct Raster {
    left: i32,
    top: i32,
    width: usize,
    coverage: Vec<u8>,
}

/// Rasters by character, size bits and weight.
type Cache = Mutex<HashMap<(char, u32, bool), Arc<Raster>>>;

fn raster(ch: char, style: TextStyle) -> Arc<Raster> {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entry = cache
        .entry((ch, style.size.to_bits(), style.bold))
        .or_insert_with(|| Arc::new(draw(ch, style)));
    entry.clone()
}

fn draw(ch: char, style: TextStyle) -> Raster {
    let face = face(style);
    let Some(outline) = face.outline_glyph(face.scaled_glyph(ch)) else {
        return Raster {
            left: 0,
            top: 0,
            width: 0,
            coverage: Vec::new(),
        };
    };
    let bounds = outline.px_bounds();
    let (width, height) = (bounds.width() as usize, bounds.height() as usize);
    let mut coverage = vec![0u8; width * height];
    outline.draw(|x, y, share| {
        coverage[y as usize * width + x as usize] = (share.clamp(0.0, 1.0) * 255.0).round() as u8;
    });
    Raster {
        left: bounds.min.x as i32,
        top: bounds.min.y as i32,
        width,
        coverage,
    }
}

/// The glyphs of one line that leave ink, placed on whole pixels.
pub fn glyphs(line: &str, style: impl Into<TextStyle>) -> Vec<Glyph> {
    let style = style.into();
    let baseline = face(style).ascent().round() as i32;
    let mut pen = 0.0f32;
    let mut out = Vec::new();
    for ch in line.chars() {
        let raster = raster(ch, style);
        if raster.width > 0 {
            let (x, y) = (pen.round() as i32 + raster.left, baseline + raster.top);
            out.push(Glyph { x, y, raster });
        }
        pen += char_width(ch, style);
    }
    out
}
