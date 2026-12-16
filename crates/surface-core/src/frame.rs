//! Software framebuffer, PNG encode/decode, and pixel diff.
//!
//! Encoding uses zlib stored blocks. Decoding uses flate2 so a compressed
//! oracle PNG (filter types 0 through 4) can be compared.

use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::geom::{Color, Rect};

#[derive(Clone, Debug)]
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
    png.extend(chunk(b"IDAT", &zlib_store(&raw)));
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

pub fn decode_png(bytes: &[u8]) -> Result<Frame, String> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err("PNG too large".into());
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("not a png".into());
    }
    let mut width = 0u32;
    let mut height = 0u32;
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
                if data.len() != 13 || data[8..] != [8, 6, 0, 0, 0] {
                    return Err("PNG must be non-interlaced 8-bit RGBA".into());
                }
                width = u32::from_be_bytes(data[..4].try_into().unwrap());
                height = u32::from_be_bytes(data[4..8].try_into().unwrap());
                check_size(width, height)?;
            }
            _ if width == 0 => return Err("missing IHDR".into()),
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" if data.is_empty() && rest.is_empty() && !idat.is_empty() => break,
            b"PLTE" => {}
            _ if kind[0].is_ascii_lowercase() => {}
            _ => return Err("unexpected critical PNG chunk".into()),
        }
    }
    // check_size bounds both dimensions before multiplication on 32-bit targets.
    let expected = (width as usize * 4 + 1) * height as usize;
    let mut inflated = Vec::new();
    ZlibDecoder::new(&idat[..])
        .take(expected as u64 + 1)
        .read_to_end(&mut inflated)
        .map_err(|err| err.to_string())?;
    if inflated.len() != expected {
        return Err("PNG pixel length mismatch".into());
    }
    let pixels = unfilter(width as usize, height as usize, &inflated)?;
    Ok(Frame {
        width,
        height,
        pixels,
    })
}

fn unfilter(width: usize, height: usize, raw: &[u8]) -> Result<Vec<u8>, String> {
    let stride = width * 4;
    let mut prev = vec![0u8; stride];
    let mut pixels = Vec::with_capacity(stride * height);
    for y in 0..height {
        let row_start = y * (stride + 1);
        let filter = raw[row_start];
        let row = &raw[row_start + 1..row_start + 1 + stride];
        let mut cur = vec![0u8; stride];
        match filter {
            0 => cur.copy_from_slice(row),
            1 => {
                for i in 0..stride {
                    let left = if i >= 4 { cur[i - 4] } else { 0 };
                    cur[i] = row[i].wrapping_add(left);
                }
            }
            2 => {
                for i in 0..stride {
                    cur[i] = row[i].wrapping_add(prev[i]);
                }
            }
            3 => {
                for i in 0..stride {
                    let left = if i >= 4 { cur[i - 4] } else { 0 };
                    cur[i] = row[i].wrapping_add(((left as u16 + prev[i] as u16) / 2) as u8);
                }
            }
            4 => {
                for i in 0..stride {
                    let left = if i >= 4 { cur[i - 4] } else { 0 };
                    let up = prev[i];
                    let ul = if i >= 4 { prev[i - 4] } else { 0 };
                    cur[i] = row[i].wrapping_add(paeth(left, up, ul));
                }
            }
            other => return Err(format!("unsupported png filter {other}")),
        }
        pixels.extend_from_slice(&cur);
        prev = cur;
    }
    Ok(pixels)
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

fn zlib_store(data: &[u8]) -> Vec<u8> {
    encode_zlib(data)
}

fn encode_zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut offset = 0;
    while offset < data.len() || data.is_empty() {
        let end = (offset + 65535).min(data.len());
        let block = &data[offset..end];
        let last = end == data.len();
        out.push(if last { 0x01 } else { 0x00 });
        let len = block.len() as u16;
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend_from_slice(block);
        offset = end;
        if data.is_empty() {
            break;
        }
    }
    out.extend(adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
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
