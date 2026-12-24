//! Software framebuffer, PNG encode/decode, and pixel diff.
//!
//! Encoding uses zlib stored blocks. Decoding uses flate2 so a compressed
//! oracle PNG (filter types 0 through 4) can be compared.

use std::io::{ErrorKind, Read, Write};

use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::geom::{Color, Rect};

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32, clear: Color) -> Self {
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let frame = Self {
            width,
            height,
            pixels: std::mem::take(&mut pixels),
        };
        let mut frame = frame;
        frame.fill_rect(0.0, 0.0, width as f32, height as f32, clear, None);
        frame
    }

    pub fn pixel(&self, x: i32, y: i32) -> Option<Color> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        Some(Color::rgba(
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ))
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, clip: Option<Rect>) {
        if w <= 0.0 || h <= 0.0 || color.a == 0 {
            return;
        }
        let mut x0 = x.floor() as i32;
        let mut y0 = y.floor() as i32;
        let mut x1 = (x + w).ceil() as i32;
        let mut y1 = (y + h).ceil() as i32;
        if let Some(c) = clip {
            x0 = x0.max(c.x.floor() as i32);
            y0 = y0.max(c.y.floor() as i32);
            x1 = x1.min((c.x + c.w).ceil() as i32);
            y1 = y1.min((c.y + c.h).ceil() as i32);
        }
        x0 = x0.max(0);
        y0 = y0.max(0);
        x1 = x1.min(self.width as i32);
        y1 = y1.min(self.height as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                let i = (py as usize * self.width as usize + px as usize) * 4;
                let dst = Color::rgba(
                    self.pixels[i],
                    self.pixels[i + 1],
                    self.pixels[i + 2],
                    self.pixels[i + 3],
                );
                let out = color.over(dst);
                self.pixels[i] = out.r;
                self.pixels[i + 1] = out.g;
                self.pixels[i + 2] = out.b;
                self.pixels[i + 3] = out.a;
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Preserve the public line drawing API with separate endpoint coordinates"
    )]
    pub fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        color: Color,
        width: f32,
        clip: Option<Rect>,
    ) {
        let steps = ((x1 - x0).abs().max((y1 - y0).abs())).ceil().max(1.0) as i32;
        let t = width.max(1.0);
        for i in 0..=steps {
            let u = i as f32 / steps as f32;
            let x = x0 + (x1 - x0) * u;
            let y = y0 + (y1 - y0) * u;
            self.fill_rect(x - t * 0.5, y - t * 0.5, t, t, color, clip);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffStats {
    pub different: u32,
    pub total: u32,
    pub width_mismatch: bool,
}

pub fn diff_frames(left: &Frame, right: &Frame, tolerance: u8) -> (DiffStats, Frame) {
    if left.width != right.width || left.height != right.height {
        let stats = DiffStats {
            different: left.pixels.len() as u32 / 4,
            total: left.pixels.len() as u32 / 4,
            width_mismatch: true,
        };
        return (stats, left.clone());
    }
    let mut out = Frame::new(left.width, left.height, Color::rgb(255, 255, 255));
    let mut different = 0u32;
    let total = left.width * left.height;
    for i in 0..total as usize {
        let o = i * 4;
        let dist = left.pixels[o]
            .abs_diff(right.pixels[o])
            .max(left.pixels[o + 1].abs_diff(right.pixels[o + 1]))
            .max(left.pixels[o + 2].abs_diff(right.pixels[o + 2]))
            .max(left.pixels[o + 3].abs_diff(right.pixels[o + 3]));
        if dist > tolerance {
            different += 1;
            out.pixels[o] = 196;
            out.pixels[o + 1] = 40;
            out.pixels[o + 2] = 40;
            out.pixels[o + 3] = 255;
        }
    }
    (
        DiffStats {
            different,
            total,
            width_mismatch: false,
        },
        out,
    )
}

pub fn encode_png(frame: &Frame) -> Vec<u8> {
    let width = frame.width;
    let height = frame.height;
    let stride = width as usize * 4;
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&frame.pixels[y * stride..(y + 1) * stride]);
    }
    let mut png = Vec::new();
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png.extend(chunk(b"IHDR", &ihdr));
    png.extend(chunk(b"IDAT", &compress(&raw)));
    png.extend(chunk(b"IEND", &[]));
    png
}

/// Limit decoded surfaces before allocating or inflating attacker-controlled data.
pub(crate) fn check_size(width: u32, height: u32) -> Result<(), String> {
    if !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || u64::from(width) * u64::from(height) > 8_388_608
    {
        return Err("image dimensions out of bounds".into());
    }
    Ok(())
}

/// How a PNG writes its pixels down.
#[derive(Default)]
struct Kind {
    bits: u8,
    color: u8,
    palette: Vec<[u8; 3]>,
    /// The opacity of each colour of the palette, or the one colour that is clear.
    clear: Vec<u8>,
}

impl Kind {
    fn new(bits: u8, color: u8) -> Result<Self, String> {
        let known = match color {
            0 => matches!(bits, 1 | 2 | 4 | 8 | 16),
            3 => matches!(bits, 1 | 2 | 4 | 8),
            2 | 4 | 6 => matches!(bits, 8 | 16),
            _ => false,
        };
        match known {
            true => Ok(Self {
                bits,
                color,
                ..Self::default()
            }),
            false => Err(format!("no PNG has colour type {color} with {bits} bits")),
        }
    }

    fn channels(&self) -> usize {
        match self.color {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        }
    }

    /// A row as 8-bit RGBA. Of 16 bits the upper 8 are kept.
    fn widen(&self, row: &[u8], width: usize, out: &mut Vec<u8>) -> Result<(), String> {
        out.clear();
        let bits = usize::from(self.bits);
        let value = |at: usize| match bits {
            16 => u16::from_be_bytes([row[at * 2], row[at * 2 + 1]]),
            8 => u16::from(row[at]),
            _ => {
                let place = at * bits;
                u16::from(row[place / 8] >> (8 - bits - place % 8)) & ((1 << bits) - 1)
            }
        };
        let shown = |value: u16| match bits {
            16 => (value >> 8) as u8,
            _ => (u32::from(value) * 255 / ((1 << bits) - 1)) as u8,
        };
        let channels = self.channels();
        for pixel in 0..width {
            let part = |channel: usize| value(pixel * channels + channel);
            let is_clear = |count: usize| {
                let clear = self.clear.as_chunks::<2>().0;
                clear.len() == count
                    && (0..count).all(|at| u16::from_be_bytes(clear[at]) == part(at))
            };
            let alpha = |clear: bool| if clear { 0 } else { 255 };
            out.extend(match self.color {
                0 => {
                    let gray = shown(part(0));
                    [gray, gray, gray, alpha(is_clear(1))]
                }
                2 => {
                    let [r, g, b] = [0, 1, 2].map(|at| shown(part(at)));
                    [r, g, b, alpha(is_clear(3))]
                }
                3 => {
                    let at = usize::from(part(0));
                    let [r, g, b] = *self
                        .palette
                        .get(at)
                        .ok_or("PNG colour not in its palette")?;
                    [r, g, b, self.clear.get(at).copied().unwrap_or(255)]
                }
                4 => {
                    let gray = shown(part(0));
                    [gray, gray, gray, shown(part(1))]
                }
                _ => [0, 1, 2, 3].map(|at| shown(part(at))),
            });
        }
        Ok(())
    }
}

/// Hand over a PNG's rows one by one, so that a large one is never held whole.
/// `start` gets its size first.
fn read_png<T>(
    bytes: &[u8],
    start: impl FnOnce(u32, u32) -> T,
    mut take: impl FnMut(&mut T, &[u8]),
) -> Result<T, String> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err("PNG too large".into());
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("not a png".into());
    }
    let mut width = 0u32;
    let mut height = 0u32;
    let mut kind_of = Kind::default();
    let mut idat = Vec::new();
    let mut rest = &bytes[8..];
    loop {
        if rest.len() < 12 {
            return Err("missing or truncated PNG chunk".into());
        }
        let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        if len > rest.len() - 12 {
            return Err("truncated PNG data".into());
        }
        let kind = &rest[4..8];
        let data = &rest[8..8 + len];
        if crc32(&rest[4..8 + len]).to_be_bytes() != rest[8 + len..12 + len] {
            return Err("PNG chunk CRC mismatch".into());
        }
        rest = &rest[12 + len..];
        match kind {
            b"IHDR" if width == 0 => {
                if data.len() != 13 || data[10..] != [0, 0, 0] {
                    return Err("PNG must not be interlaced".into());
                }
                kind_of = Kind::new(data[8], data[9])?;
                width = u32::from_be_bytes(data[..4].try_into().unwrap());
                height = u32::from_be_bytes(data[4..8].try_into().unwrap());
                check_size(width, height)?;
            }
            _ if width == 0 => return Err("missing IHDR".into()),
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" if data.is_empty() && rest.is_empty() && !idat.is_empty() => break,
            b"PLTE" if data.len().is_multiple_of(3) && data.len() <= 768 => {
                kind_of.palette = data.as_chunks::<3>().0.to_vec();
            }
            b"tRNS" => kind_of.clear = data.to_vec(),
            _ if kind[0].is_ascii_lowercase() => {}
            _ => return Err("unexpected critical PNG chunk".into()),
        }
    }
    let mut out = start(width, height);
    let mut pixels = ZlibDecoder::new(&idat[..]);
    let wrong = |err: std::io::Error| match err.kind() {
        ErrorKind::UnexpectedEof => "PNG pixel length mismatch".into(),
        _ => err.to_string(),
    };
    if kind_of.color == 3 && kind_of.palette.is_empty() {
        return Err("PNG has no palette".into());
    }
    let bits = kind_of.channels() * usize::from(kind_of.bits);
    let mut row = vec![0; (width as usize * bits).div_ceil(8)];
    let mut above = row.clone();
    let mut full = Vec::with_capacity(width as usize * 4);
    for _ in 0..height {
        let mut filter = [0];
        pixels.read_exact(&mut filter).map_err(wrong)?;
        pixels.read_exact(&mut row).map_err(wrong)?;
        unfilter(filter[0], &mut row, &above, bits.div_ceil(8))?;
        if kind_of.color == 6 && kind_of.bits == 8 {
            take(&mut out, &row);
        } else {
            kind_of.widen(&row, width as usize, &mut full)?;
            take(&mut out, &full);
        }
        std::mem::swap(&mut row, &mut above);
    }
    if pixels.read(&mut [0]).map_err(wrong)? != 0 {
        return Err("PNG pixel length mismatch".into());
    }
    Ok(out)
}

/// The longest side of a JPEG that is read.
const JPEG_SIDE: usize = 4096;

pub fn decode_jpeg(bytes: &[u8]) -> Option<Frame> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(JPEG_SIDE)
        .set_max_height(JPEG_SIDE);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    Some(Frame {
        width: u32::from(info.width),
        height: u32::from(info.height),
        pixels,
    })
}

pub fn decode_png(bytes: &[u8]) -> Result<Frame, String> {
    let start = |width, height| Frame {
        width,
        height,
        pixels: Vec::with_capacity((width * height * 4) as usize),
    };
    read_png(bytes, start, |frame, row| {
        frame.pixels.extend_from_slice(row)
    })
}

/// A PNG made smaller by a whole number, with its short side still at least
/// `side`. Each pixel is the average of the square it stands for.
pub fn shrink_png(bytes: &[u8], side: u32) -> Result<Frame, String> {
    struct Small {
        by: usize,
        rows: usize,
        sums: Vec<u32>,
        frame: Frame,
    }
    let start = |width: u32, height: u32| {
        let by = (width.min(height) / side.max(1)).max(1);
        let (width, height) = (width / by, height / by);
        Small {
            by: by as usize,
            rows: 0,
            sums: vec![0; width as usize * 4],
            frame: Frame {
                width,
                height,
                pixels: Vec::with_capacity((width * height * 4) as usize),
            },
        }
    };
    let small = read_png(bytes, start, |small, row| {
        for (sums, square) in small
            .sums
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(row.chunks_exact(small.by * 4))
        {
            for pixel in square.as_chunks::<4>().0 {
                for (sum, value) in sums.iter_mut().zip(pixel) {
                    *sum += u32::from(*value);
                }
            }
        }
        small.rows += 1;
        if small.rows == small.by {
            let count = (small.by * small.by) as u32;
            let done = small
                .sums
                .iter_mut()
                .map(|sum| (std::mem::take(sum) / count) as u8);
            small.frame.pixels.extend(done);
            small.rows = 0;
        }
    })?;
    Ok(small.frame)
}

/// Undo what was done to a row to make it compress better.
fn unfilter(filter: u8, row: &mut [u8], above: &[u8], step: usize) -> Result<(), String> {
    for i in 0..row.len() {
        let (left, corner) = match i.checked_sub(step) {
            None => (0, 0),
            Some(before) => (row[before], above[before]),
        };
        let guess = match filter {
            0 => break,
            1 => left,
            2 => above[i],
            3 => ((u16::from(left) + u16::from(above[i])) / 2) as u8,
            4 => paeth(left, above[i], corner),
            other => return Err(format!("unsupported png filter {other}")),
        };
        row[i] = row[i].wrapping_add(guess);
    }
    Ok(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a = a as i16;
    let b = b as i16;
    let c = c as i16;
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

/// A screen is mostly plain areas, so the fastest level already leaves a few
/// hundredths of it, and there is less to add up and send.
fn compress(data: &[u8]) -> Vec<u8> {
    let mut out = ZlibEncoder::new(Vec::new(), Compression::fast());
    let done = out.write_all(data).and_then(|()| out.finish());
    done.expect("memory takes what is written to it")
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    let crc = crc32(&body);
    let mut out = Vec::new();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(body);
    out.extend(crc.to_be_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG with these rows, each with its filter in front.
    fn png(bits: u8, color: u8, more: &[(&[u8; 4], &[u8])], width: u32, rows: &[&[u8]]) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let height = rows.len() as u32;
        let head = [
            &width.to_be_bytes()[..],
            &height.to_be_bytes(),
            &[bits, color, 0, 0, 0],
        ];
        out.extend(chunk(b"IHDR", &head.concat()));
        for (kind, data) in more {
            out.extend(chunk(kind, data));
        }
        out.extend(chunk(b"IDAT", &compress(&rows.concat())));
        out.extend(chunk(b"IEND", &[]));
        out
    }

    #[test]
    fn every_kind_of_png_pixel_becomes_rgba() {
        let is = |bytes: Vec<u8>, pixels: &[[u8; 4]]| {
            assert_eq!(decode_png(&bytes).unwrap().pixels, pixels.concat());
        };
        let colors: &[u8] = &[1, 2, 3, 40, 50, 60, 7, 8, 9];
        let palette = [(b"PLTE", colors), (b"tRNS", &[0, 128])];
        // Two bits each: 0, 1, 2, then 2 in a byte of its own.
        is(
            png(2, 3, &palette, 5, &[&[0, 0b0001_1001, 0b1000_0000]]),
            &[
                [1, 2, 3, 0],
                [40, 50, 60, 128],
                [7, 8, 9, 255],
                [40, 50, 60, 128],
                [7, 8, 9, 255],
            ],
        );
        // Each byte is what is added to the pixel before it, three back.
        is(
            png(8, 2, &[], 2, &[&[1, 10, 20, 30, 1, 1, 1]]),
            &[[10, 20, 30, 255], [11, 21, 31, 255]],
        );
        is(
            png(1, 0, &[], 3, &[&[0, 0b1010_0000]]),
            &[[255; 4], [0, 0, 0, 255], [255; 4]],
        );
        is(
            png(8, 0, &[(b"tRNS", &[0, 9])], 2, &[&[0, 9, 8]]),
            &[[9, 9, 9, 0], [8, 8, 8, 255]],
        );
        is(png(8, 4, &[], 1, &[&[0, 70, 30]]), &[[70, 70, 70, 30]]);
        is(
            png(16, 6, &[], 1, &[&[0, 1, 9, 2, 9, 3, 9, 4, 9]]),
            &[[1, 2, 3, 4]],
        );
    }

    #[test]
    fn a_png_that_lies_about_its_pixels_is_refused() {
        assert!(
            decode_png(&png(8, 3, &[], 1, &[&[0, 0]])).is_err(),
            "no palette"
        );
        let one: &[u8] = &[1, 2, 3];
        let outside = png(8, 3, &[(b"PLTE", one)], 1, &[&[0, 1]]);
        assert!(decode_png(&outside).is_err());
        assert!(decode_png(&png(4, 2, &[], 1, &[&[0, 0, 0]])).is_err());
        assert!(
            decode_png(&png(8, 2, &[], 2, &[&[0, 1, 2, 3]])).is_err(),
            "too short"
        );
    }

    #[test]
    fn png_round_trip_preserves_a_pixel() {
        let mut frame = Frame::new(2, 2, Color::rgb(0, 0, 0));
        frame.fill_rect(0.0, 0.0, 1.0, 1.0, Color::rgb(10, 20, 30), None);
        let bytes = encode_png(&frame);
        let decoded = decode_png(&bytes).unwrap();
        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.pixel(0, 0).unwrap(), Color::rgb(10, 20, 30));
        let (stats, _) = diff_frames(&frame, &decoded, 0);
        assert_eq!(stats.different, 0);
        assert!(!stats.width_mismatch);
    }
}
