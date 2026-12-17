//! Text measured and drawn by the Mac's own text engine, Core Text, in the
//! typeface an iPhone uses for its apps. Only a Mac has both, and Apple does
//! not let the typeface be shipped, so everywhere else `font` keeps Inter.
//!
//! An iPhone shows three pixels to a unit. A line is therefore drawn three
//! times as large, where it falls among those pixels, and averaged down to
//! Surface's one pixel a unit, which is what the grader does to an iPhone's
//! picture. Kerning, tracking, other scripts and emoji are Core Text's own.
//! An emoji keeps its shape and takes the colour of the text.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock};

use super::{Glyph, Raster, TextStyle, SLACK};

/// Pixels to a unit on the phone this text is drawn for.
const PHONE_PIXELS: usize = 3;
/// Units kept free around a line's own box, for ink that reaches out of it.
const MARGIN: usize = 2;
/// The drawn lines kept for the next frame take no more memory than this.
const KEPT_BYTES: usize = 4 << 20;
/// And no more widths than this are kept.
const KEPT_WIDTHS: usize = 4096;

type Ref = *const c_void;

#[repr(C)]
struct Opaque {
    _private: [u8; 0],
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeDictionaryKeyCallBacks: Opaque;
    static kCFTypeDictionaryValueCallBacks: Opaque;
    fn CFRelease(object: Ref);
    fn CFStringCreateWithCharacters(allocator: Ref, units: *const u16, count: isize) -> Ref;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_calls: *const Opaque,
        value_calls: *const Opaque,
    ) -> Ref;
    fn CFAttributedStringCreate(allocator: Ref, string: Ref, attributes: Ref) -> Ref;
    fn CFNumberCreate(allocator: Ref, kind: isize, value: *const c_void) -> Ref;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, at: isize) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    static kCTFontAttributeName: Ref;
    static kCTFontTraitsAttribute: Ref;
    static kCTFontWeightTrait: Ref;
    fn CTFontCreateUIFontForLanguage(kind: u32, size: f64, language: Ref) -> Ref;
    fn CTFontCopyFontDescriptor(font: Ref) -> Ref;
    fn CTFontDescriptorCreateCopyWithAttributes(descriptor: Ref, attributes: Ref) -> Ref;
    fn CTFontCreateWithFontDescriptor(descriptor: Ref, size: f64, matrix: *const c_void) -> Ref;
    fn CTLineCreateWithAttributedString(string: Ref) -> Ref;
    fn CTLineGetTypographicBounds(
        line: Ref,
        ascent: *mut f64,
        descent: *mut f64,
        leading: *mut f64,
    ) -> f64;
    fn CTLineGetTrailingWhitespaceWidth(line: Ref) -> f64;
    fn CTLineGetGlyphRuns(line: Ref) -> Ref;
    fn CTRunGetAttributes(run: Ref) -> Ref;
    fn CTRunDraw(run: Ref, context: Ref, range: Range);
    fn CTRunGetImageBounds(run: Ref, context: Ref, range: Range) -> Bounds;
    fn CTFontGetSymbolicTraits(font: Ref) -> u32;
    fn CTTypesetterCreateWithAttributedString(string: Ref) -> Ref;
    fn CTTypesetterSuggestLineBreak(typesetter: Ref, start: isize, width: f64) -> isize;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits: usize,
        bytes_per_row: usize,
        space: Ref,
        info: u32,
    ) -> Ref;
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGContextScaleCTM(context: Ref, x: f64, y: f64);
    fn CGContextSetTextPosition(context: Ref, x: f64, y: f64);
    fn CGContextSetShouldSmoothFonts(context: Ref, on: bool);
}

/// `kCTFontUIFontSystem`: the typeface of the system's own labels.
const SYSTEM_FONT: u32 = 2;
/// `kCFNumberFloat64Type`.
const FLOAT64: isize = 6;
/// `kCGImageAlphaOnly`: one byte a pixel, how much ink it holds.
const ALPHA_ONLY: u32 = 7;
/// `kCGImageAlphaPremultipliedLast`: red, green, blue and cover.
const RGBA: u32 = 1;
/// `kCTFontTraitColorGlyphs`: the typeface's glyphs are pictures in colour.
const COLOR_GLYPHS: u32 = 1 << 13;

/// `CGRect`.
#[repr(C)]
struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// `CFRange`. A length of 0 means all of a run.
#[derive(Clone, Copy)]
#[repr(C)]
struct Range {
    start: isize,
    length: isize,
}

/// A Core Foundation object this code made, given back when it goes.
struct Held(Ref);

impl Held {
    /// What a `Create` or `Copy` call returned, unless it returned nothing.
    fn new(made: Ref) -> Option<Self> {
        (!made.is_null()).then_some(Self(made))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: `new` only keeps an object that a Create or Copy call
        // returned, which this code owns and has not released before.
        unsafe { CFRelease(self.0) }
    }
}

fn dictionary(key: Ref, value: Ref) -> Option<Held> {
    // SAFETY: one key and one value, both alive, with the callbacks Core
    // Foundation provides for its own objects, which make it keep them.
    Held::new(unsafe {
        CFDictionaryCreate(
            null(),
            &key,
            &value,
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        )
    })
}

/// How heavy Apple's typeface is drawn for a weight counted the way CSS does.
/// These are the steps of `UIFontWeight`, which are single-precision numbers:
/// the light ones come out a little different when given with more digits.
fn apple_weight(weight: u16) -> f64 {
    let step: f32 = match weight {
        0..=149 => -0.8,
        150..=249 => -0.6,
        250..=349 => -0.4,
        350..=449 => 0.0,
        450..=549 => 0.23,
        550..=649 => 0.3,
        650..=749 => 0.4,
        750..=849 => 0.56,
        _ => 0.62,
    };
    f64::from(step)
}

fn make_font(style: TextStyle) -> Option<Held> {
    let size = f64::from(style.size);
    // SAFETY: the calls below are given objects that are alive, or the null
    // that each of them allows for "none".
    let regular = Held::new(unsafe { CTFontCreateUIFontForLanguage(SYSTEM_FONT, size, null()) })?;
    let heavy = apple_weight(style.weight);
    if heavy == 0.0 {
        return Some(regular);
    }
    let number = Held::new(unsafe { CFNumberCreate(null(), FLOAT64, (&raw const heavy).cast()) })?;
    let traits = dictionary(unsafe { kCTFontWeightTrait }, number.0)?;
    let asked = dictionary(unsafe { kCTFontTraitsAttribute }, traits.0)?;
    let plain = Held::new(unsafe { CTFontCopyFontDescriptor(regular.0) })?;
    let weighted =
        Held::new(unsafe { CTFontDescriptorCreateCopyWithAttributes(plain.0, asked.0) })?;
    Held::new(unsafe { CTFontCreateWithFontDescriptor(weighted.0, size, null()) })
}

/// Run `with` on the typeface for `style`. Each thread keeps the ones it made.
fn with_font<T>(style: TextStyle, with: impl FnOnce(Ref) -> T) -> Option<T> {
    thread_local! {
        static FONTS: RefCell<HashMap<(u32, u16), Option<Held>>> = RefCell::default();
    }
    FONTS.with(|fonts| {
        let mut fonts = fonts.borrow_mut();
        let font = fonts
            .entry((style.size.to_bits(), style.weight))
            .or_insert_with(|| make_font(style));
        font.as_ref().map(|font| with(font.0))
    })
}

/// `text` in the typeface for `style`, as Core Text takes it, with its length
/// in UTF-16 units, which is how Core Text counts.
fn attributed(text: &[u16], style: TextStyle) -> Option<Held> {
    with_font(style, |font| {
        // SAFETY: `text` is alive for the call and its length is the count
        // given. The dictionary keeps the font, the string keeps both.
        let string = Held::new(unsafe {
            CFStringCreateWithCharacters(null(), text.as_ptr(), text.len() as isize)
        })?;
        let attributes = dictionary(unsafe { kCTFontAttributeName }, font)?;
        Held::new(unsafe { CFAttributedStringCreate(null(), string.0, attributes.0) })
    })?
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// How far the iPhone's copy of the typeface reaches above and below its
/// baseline, in parts of the font size. A line is as tall as both together.
/// The Mac's copy says a little more, which its own apps round to whole
/// units, so its numbers are not used.
const ASCENT: f64 = 1950.0 / 2048.0;
const DESCENT: f64 = 494.0 / 2048.0;
/// How much lower an iPhone sets an emoji than a Mac does, as a share of the
/// emoji's height. The two have their own emoji fonts, and the iPhone's sits
/// lower in the line. Measured against iOS 26.5 at sizes 9 to 40, where this
/// share left the least difference; it is within a phone pixel, not exact.
const EMOJI_LOWER: f64 = 0.025;

/// The height of one line, as an iPhone's text has it.
pub fn line_height(style: TextStyle) -> f32 {
    (f64::from(style.size) * (ASCENT + DESCENT)) as f32
}

struct Kept {
    widths: HashMap<(String, u32, u16), f32>,
    lines: HashMap<(String, u32, u16, u64, u64), Arc<Raster>>,
    bytes: usize,
}

fn kept() -> std::sync::MutexGuard<'static, Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(|| {
        Mutex::new(Kept {
            widths: HashMap::new(),
            lines: HashMap::new(),
            bytes: 0,
        })
    })
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The width of `text` on one line, without the spaces at its end.
pub fn one_line_width(text: &str, style: TextStyle) -> f32 {
    text.split('\n')
        .map(|line| width(line, style))
        .fold(0.0, f32::max)
}

fn width(line: &str, style: TextStyle) -> f32 {
    let key = (line.to_string(), style.size.to_bits(), style.weight);
    if let Some(&width) = kept().widths.get(&key) {
        return width;
    }
    let width = measure(line, style).unwrap_or(0.0);
    let mut kept = kept();
    if kept.widths.len() >= KEPT_WIDTHS {
        kept.widths.clear();
    }
    kept.widths.insert(key, width);
    width
}

fn measure(line: &str, style: TextStyle) -> Option<f32> {
    let string = attributed(&units(line), style)?;
    // SAFETY: the string is alive, and the line made from it is released by
    // `Held`. Null is allowed for the three sizes that are not asked for.
    let line = Held::new(unsafe { CTLineCreateWithAttributedString(string.0) })?;
    let all = unsafe { CTLineGetTypographicBounds(line.0, null_mut(), null_mut(), null_mut()) };
    let spaces = unsafe { CTLineGetTrailingWhitespaceWidth(line.0) };
    Some((all - spaces).max(0.0) as f32)
}

/// A phone gives a text a box of whole pixels, rounded up.
pub fn on_pixels(length: f32) -> f32 {
    let pixels = PHONE_PIXELS as f32;
    (length * pixels - SLACK).ceil() / pixels
}

/// `text` broken into lines no wider than `max_width`, where Core Text would
/// break it.
pub fn layout_text(text: &str, style: TextStyle, max_width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    if text.is_empty() {
        return lines;
    }
    for paragraph in text.split('\n') {
        let units = units(paragraph);
        let breaks = attributed(&units, style).and_then(|string| {
            // SAFETY: the string is alive for the call.
            Held::new(unsafe { CTTypesetterCreateWithAttributedString(string.0) })
        });
        let Some(breaks) = breaks.filter(|_| !units.is_empty()) else {
            lines.push(paragraph.to_string());
            continue;
        };
        let mut start = 0;
        while start < units.len() {
            // SAFETY: `start` is inside the string the typesetter was made of.
            let fits = unsafe {
                CTTypesetterSuggestLineBreak(breaks.0, start as isize, f64::from(max_width + SLACK))
            };
            let end = (start + fits.max(1) as usize).min(units.len());
            let line = String::from_utf16_lossy(&units[start..end]);
            lines.push(line.trim_end().to_string());
            start = end;
        }
    }
    lines
}

/// One line's ink. Its text's box has its top left corner at `corner`, and the
/// line starts `within` that box.
pub fn glyphs(line: &str, style: TextStyle, corner: (f32, f32), within: (f32, f32)) -> Vec<Glyph> {
    // A phone puts the box on whole pixels of its own and the line wherever
    // it falls in the box, between pixels too. The whole units go to the
    // glyph's place, and the rest, exactly as it is, to the drawing.
    let pixels = PHONE_PIXELS as i64;
    let place = |corner: f32, within: f32| {
        let within = f64::from(within) * pixels as f64;
        let on_phone = (f64::from(corner) * pixels as f64).round() as i64 + within.floor() as i64;
        let into_unit = on_phone.rem_euclid(pixels) as f64 + (within - within.floor());
        (on_phone.div_euclid(pixels) as i32, into_unit)
    };
    let ((x, part_x), (y, part_y)) = (place(corner.0, within.0), place(corner.1, within.1));
    let key = (
        line.to_string(),
        style.size.to_bits(),
        style.weight,
        part_x.to_bits(),
        part_y.to_bits(),
    );
    let ready = kept().lines.get(&key).cloned();
    let raster = match ready {
        Some(raster) => raster,
        None => {
            let Some(raster) = draw(line, style, (part_x, part_y)) else {
                return Vec::new();
            };
            let raster = Arc::new(raster);
            let bytes = raster.coverage.len() + raster.own.len();
            let mut kept = kept();
            if kept.bytes + bytes > KEPT_BYTES {
                kept.lines.clear();
                kept.bytes = 0;
            }
            kept.bytes += bytes;
            kept.lines.insert(key, raster.clone());
            raster
        }
    };
    vec![Glyph {
        x: x - MARGIN as i32,
        y: y - MARGIN as i32,
        raster,
    }]
}

/// Draw a line that starts `part` phone pixels into its unit.
fn draw(line: &str, style: TextStyle, part: (f64, f64)) -> Option<Raster> {
    let string = attributed(&units(line), style)?;
    // SAFETY: the string is alive, and the line is released by `Held`.
    let line = Held::new(unsafe { CTLineCreateWithAttributedString(string.0) })?;
    let wide = unsafe { CTLineGetTypographicBounds(line.0, null_mut(), null_mut(), null_mut()) };
    let size = f64::from(style.size);
    let (ascent, descent) = (size * ASCENT, size * DESCENT);
    if wide <= 0.0 {
        return None;
    }
    // One more unit than the box, for the part of a unit it starts into.
    let width = wide.ceil() as usize + 2 * MARGIN + 1;
    let height = (ascent + descent).ceil() as usize + 2 * MARGIN + 1;
    let pixels = PHONE_PIXELS as f64;
    let left = MARGIN as f64 + part.0 / pixels;
    let baseline = MARGIN as f64 + part.1 / pixels + ascent;

    // The runs of the line, and which of them are in colours of their own,
    // as emoji are. Those are drawn apart, so the rest can take any colour.
    // SAFETY: the line owns its runs, their attributes and the fonts in them,
    // so all of these are alive while the line is.
    let runs = unsafe { CTLineGetGlyphRuns(line.0) };
    let runs: Vec<(Ref, bool)> = (0..unsafe { CFArrayGetCount(runs) })
        .map(|at| unsafe {
            let run = CFArrayGetValueAtIndex(runs, at);
            let font = CFDictionaryGetValue(CTRunGetAttributes(run), kCTFontAttributeName);
            let colored = !font.is_null() && CTFontGetSymbolicTraits(font) & COLOR_GLYPHS != 0;
            (run, colored)
        })
        .collect();
    let paint = |colored: bool| {
        bitmap(width, height, colored, |context| {
            // SAFETY: the context and the runs are alive. Core Graphics
            // counts rows from the bottom, so the baseline is given from there.
            unsafe {
                CGContextScaleCTM(context, pixels, pixels);
                // A Mac thickens its text for its own screens and an iPhone
                // never does. Where a glyph goes among the pixels is left as
                // UIKit has it.
                CGContextSetShouldSmoothFonts(context, false);
                let up = height as f64 - baseline;
                let all = Range {
                    start: 0,
                    length: 0,
                };
                for &(run, _) in runs.iter().filter(|run| run.1 == colored) {
                    CGContextSetTextPosition(context, left, up);
                    if colored {
                        let tall = CTRunGetImageBounds(run, context, all).height;
                        CGContextSetTextPosition(context, left, up - tall * EMOJI_LOWER);
                    }
                    CTRunDraw(run, context, all);
                }
            }
        })
    };
    let coverage = paint(false)?;
    let own = if runs.iter().any(|run| run.1) {
        // Core Graphics multiplies a colour by how much of the pixel it
        // covers. Surface keeps the two apart.
        let mut own = paint(true)?;
        for pixel in own.chunks_mut(4) {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = (u32::from(*channel) * 255 / alpha.max(1)).min(255) as u8;
            }
        }
        own
    } else {
        Vec::new()
    };
    Some(Raster {
        left: 0,
        top: 0,
        width,
        coverage,
        own,
    })
}

/// What `draw` leaves on a bitmap of `width` by `height` units, drawn three
/// times as large and averaged down: one byte of ink a pixel, or four of
/// red, green, blue and cover when `colored`.
fn bitmap(width: usize, height: usize, colored: bool, draw: impl FnOnce(Ref)) -> Option<Vec<u8>> {
    let bytes = if colored { 4 } else { 1 };
    let (big_width, big_height) = (width * PHONE_PIXELS, height * PHONE_PIXELS);
    let row = big_width * bytes;
    let mut big = vec![0u8; row * big_height];
    // SAFETY: `big` holds `big_height` rows of `row` bytes and outlives the
    // context, which is released before `big` is read.
    let space = colored.then(|| Held::new(unsafe { CGColorSpaceCreateDeviceRGB() }));
    let context = Held::new(unsafe {
        CGBitmapContextCreate(
            big.as_mut_ptr().cast(),
            big_width,
            big_height,
            8,
            row,
            space.flatten().as_ref().map_or(null(), |space| space.0),
            if colored { RGBA } else { ALPHA_ONLY },
        )
    })?;
    draw(context.0);
    drop(context);
    let area = (PHONE_PIXELS * PHONE_PIXELS) as u32;
    let mut small = vec![0u8; width * height * bytes];
    for (at, share) in small.iter_mut().enumerate() {
        let (pixel, channel) = (at / bytes, at % bytes);
        let (x, y) = (pixel % width, pixel / width);
        let mut sum = 0u32;
        for by in 0..PHONE_PIXELS {
            for bx in 0..PHONE_PIXELS {
                let from = (y * PHONE_PIXELS + by) * row + (x * PHONE_PIXELS + bx) * bytes;
                sum += u32::from(big[from + channel]);
            }
        }
        *share = ((sum + area / 2) / area) as u8;
    }
    Some(small)
}
