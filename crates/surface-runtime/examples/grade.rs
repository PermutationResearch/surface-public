//! Grades Surface's drawing of an app against the same screen on a real phone.
//!
//!   cargo run -p surface-runtime --example grade -- app.json phone.png out-dir \
//!       [--at X,Y] [--scale N] [--tolerance N] [--texts phone-texts.json] [--parts]
//!
//! `phone.png` is a picture of the phone showing the same screen. `--at` is
//! where the screen starts in it, in the picture's pixels, and `--scale` how
//! many of its pixels make one of Surface's; without `--scale` the two widths
//! decide. The phone's picture is averaged down to Surface's size, then every
//! pixel is compared. A pixel is off when a colour channel differs by more than
//! the tolerance, 12 unless given.
//!
//! While a keyboard is up only what is above it counts: Surface draws a plain
//! box there, not the keys.
//!
//! `--texts` is what the phone says is on screen, as
//! `[{"text": "...", "x": 0, "y": 0, "w": 0, "h": 0}]` in Surface's units, from
//! the screen's top left corner. Each text Surface shows is looked up there and
//! reported when its place or size is more than one unit away.
//!
//! `--parts` grades each box that has a `testID` by itself, with the room down
//! to the next one, so a difference can be put down to one thing.
//!
//! `out-dir` gets `surface.png`, `phone.png`, `off.png` and `report.json`.
//! Set `SURFACE_ASSETS` to the folder holding the app's pictures.

use std::{env, fs, path::Path, process::exit};

use serde_json::{json, Value};
use surface_core::{decode_png, diff_frames, encode_png, Frame};
use surface_runtime::{load_app_json, Session};

const USAGE: &str = "usage: grade <app.json> <phone.png> <out-dir> [--at X,Y] [--scale N] [--tolerance N] [--texts phone-texts.json] [--parts]";
/// A text counts as out of place when a side is further away than this.
const NEAR: f64 = 1.0;

struct Ask {
    spec: String,
    phone: String,
    out: String,
    at: (u32, u32),
    scale: Option<u32>,
    tolerance: u8,
    texts: Option<String>,
    parts: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Text {
    text: String,
    at: [f64; 4],
}

fn main() {
    let ask = match ask(env::args().skip(1).collect()) {
        Ok(ask) => ask,
        Err(err) => {
            eprintln!("{err}\n{USAGE}");
            exit(2);
        }
    };
    if let Err(err) = grade(&ask) {
        eprintln!("{err}");
        exit(1);
    }
}

fn ask(args: Vec<String>) -> Result<Ask, String> {
    let mut plain = Vec::new();
    let (mut at, mut scale, mut tolerance, mut texts) = ((0, 0), None, 12, None);
    let mut parts = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            plain.push(arg);
            continue;
        }
        if arg == "--parts" {
            parts = true;
            continue;
        }
        let value = args.next().ok_or(format!("{arg} needs a value"))?;
        let number = |text: &str| {
            text.parse::<u32>()
                .map_err(|_| format!("{arg} {value}: not a number"))
        };
        match arg.as_str() {
            "--at" => {
                let (x, y) = value
                    .split_once(',')
                    .ok_or(format!("--at {value}: write X,Y"))?;
                at = (number(x)?, number(y)?);
            }
            "--scale" => scale = Some(number(&value)?.max(1)),
            "--tolerance" => tolerance = number(&value)?.min(255) as u8,
            "--texts" => texts = Some(value),
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    let [spec, phone, out] =
        <[String; 3]>::try_from(plain).map_err(|_| "three paths are needed".to_string())?;
    Ok(Ask {
        spec,
        phone,
        out,
        at,
        scale,
        tolerance,
        texts,
        parts,
    })
}

fn grade(ask: &Ask) -> Result<(), String> {
    let read = |path: &str| fs::read(path).map_err(|err| format!("{path}: {err}"));
    let spec = String::from_utf8(read(&ask.spec)?).map_err(|err| format!("{}: {err}", ask.spec))?;
    let session = Session::open(load_app_json(&spec)?, "phone")?;
    let ours = session.screenshot();
    let picture = decode_png(&read(&ask.phone)?).map_err(|err| format!("{}: {err}", ask.phone))?;
    let scale = ask
        .scale
        .unwrap_or((picture.width.saturating_sub(ask.at.0) / ours.width).max(1));
    let theirs = shrink(&picture, ask.at, scale, ours.width, ours.height)?;
    let keyboard = session.screen()["keyboard"]["y"].as_f64();
    let rows = keyboard.map_or(ours.height, |y| (y as u32).min(ours.height));
    let (ours, theirs) = (top(ours, rows), top(theirs, rows));
    if rows < session.device.height as u32 {
        println!("a keyboard is up: only the {rows} rows above it count");
    }

    let (stats, off) = diff_frames(&ours, &theirs, ask.tolerance);
    let (exact, _) = diff_frames(&ours, &theirs, 0);
    let share = |n: u32| 100.0 * f64::from(n) / f64::from(stats.total.max(1));
    let mut report = json!({
        "size": [ours.width, ours.height], "scale": scale, "tolerance": ask.tolerance,
        "pixels": stats.total, "off": stats.different, "off_percent": share(stats.different),
        "not_identical_percent": share(exact.different), "mean_error": mean_error(&ours, &theirs),
    });
    println!(
        "{} x {}, the phone's picture averaged down {scale} to 1",
        ours.width, ours.height
    );
    println!(
        "pixels off: {:.2}% ({} of {}), a channel more than {} away",
        share(stats.different),
        stats.different,
        stats.total,
        ask.tolerance
    );
    println!(
        "mean error: {:.2} of 255 a channel; not identical: {:.2}%",
        mean_error(&ours, &theirs),
        share(exact.different)
    );

    if ask.parts {
        let rows = parts(&session.tree_json(), &ours, &theirs, ask.tolerance);
        for row in &rows {
            println!(
                "  {:<28} {:>6} off, {:>5.1}%",
                row["part"].as_str().unwrap_or(""),
                row["off"],
                row["off_percent"].as_f64().unwrap_or(0.0)
            );
        }
        report["parts"] = json!(rows);
    }
    if let Some(path) = &ask.texts {
        let listed: Value =
            serde_json::from_slice(&read(path)?).map_err(|err| format!("{path}: {err}"))?;
        let theirs_texts: Vec<Text> = listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(phone_text)
            .collect();
        let mut ours_texts = Vec::new();
        surface_texts(&session.tree_json(), &mut ours_texts);
        let rows = compare(&ours_texts, &theirs_texts);
        let moved = rows.iter().filter(|row| row["moved"] == true).count();
        let missing = rows.iter().filter(|row| row["phone"].is_null()).count();
        println!(
            "texts: {} in Surface, {} on the phone, {} in the same place, {moved} moved or resized, {missing} not on the phone",
            ours_texts.len(), theirs_texts.len(), rows.len() - moved - missing
        );
        for row in rows.iter().filter(|row| row["moved"] == true) {
            println!(
                "  {:<28} Surface {}  phone {}",
                row["text"].as_str().unwrap_or(""),
                row["surface"],
                row["phone"]
            );
        }
        for row in rows.iter().filter(|row| row["phone"].is_null()) {
            println!(
                "  {:<28} not on the phone",
                row["text"].as_str().unwrap_or("")
            );
        }
        report["texts"] = json!(rows);
    }

    fs::create_dir_all(&ask.out).map_err(|err| format!("{}: {err}", ask.out))?;
    let write = |name: &str, bytes: Vec<u8>| {
        let path = Path::new(&ask.out).join(name);
        fs::write(&path, bytes).map_err(|err| format!("{}: {err}", path.display()))
    };
    write("surface.png", encode_png(&ours))?;
    write("phone.png", encode_png(&theirs))?;
    write("off.png", encode_png(&off))?;
    write(
        "report.json",
        serde_json::to_vec_pretty(&report).map_err(|err| err.to_string())?,
    )
}

/// The first rows of a picture.
fn top(mut picture: Frame, rows: u32) -> Frame {
    picture.height = rows;
    picture
        .pixels
        .truncate(picture.width as usize * rows as usize * 4);
    picture
}

/// Averages each `scale` by `scale` block of the phone's picture into one pixel.
fn shrink(
    picture: &Frame,
    at: (u32, u32),
    scale: u32,
    width: u32,
    height: u32,
) -> Result<Frame, String> {
    if at.0 + width * scale > picture.width || at.1 + height * scale > picture.height {
        return Err(format!(
            "the phone's picture is {} x {}, too small for {width} x {height} at {scale} to 1 from {},{}",
            picture.width, picture.height, at.0, at.1
        ));
    }
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    let blocks = scale * scale;
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 4];
            for row in 0..scale {
                let start =
                    ((at.1 + y * scale + row) * picture.width + at.0 + x * scale) as usize * 4;
                for pixel in picture.pixels[start..start + scale as usize * 4]
                    .as_chunks::<4>()
                    .0
                {
                    for (total, channel) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(*channel);
                    }
                }
            }
            pixels.extend(sum.map(|total| ((total + blocks / 2) / blocks) as u8));
        }
    }
    Ok(Frame {
        width,
        height,
        pixels,
    })
}

/// Counts what is off in the full-width band of each named box: from its top
/// to the top of the next one down, or to the bottom of the screen.
fn parts(tree: &Value, ours: &Frame, theirs: &Frame, tolerance: u8) -> Vec<Value> {
    let mut tops = Vec::new();
    named(tree, &mut tops);
    tops.sort_by(|a, b| a.1.total_cmp(&b.1));
    let row = |y: f64| (y.max(0.0).round() as u32).min(ours.height);
    let ends: Vec<u32> = tops.iter().skip(1).map(|next| row(next.1)).collect();
    tops.iter()
        .enumerate()
        .map(|(i, (name, top))| {
            let (from, to) = (row(*top), ends.get(i).copied().unwrap_or(ours.height));
            let span = (from * ours.width) as usize * 4..(to * ours.width) as usize * 4;
            let pairs = ours.pixels[span.clone()].as_chunks::<4>().0.iter();
            let off = pairs
                .zip(theirs.pixels[span].as_chunks::<4>().0)
                .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > tolerance))
                .count();
            let all = ((to - from) * ours.width).max(1);
            json!({"part": name, "from": from, "to": to, "off": off,
                "off_percent": 100.0 * off as f64 / f64::from(all)})
        })
        .collect()
}

fn named(node: &Value, out: &mut Vec<(String, f64)>) {
    if let Some(name) = node["testID"]
        .as_str()
        .filter(|name| !name.is_empty() && !name.starts_with("stub-"))
    {
        out.push((name.into(), node["frame"]["y"].as_f64().unwrap_or(0.0)));
    }
    for child in node["children"].as_array().into_iter().flatten() {
        named(child, out);
    }
}

/// The average distance of a colour channel, leaving out the alpha.
fn mean_error(left: &Frame, right: &Frame) -> f64 {
    let pairs = left.pixels.as_chunks::<4>().0.iter();
    let pairs = pairs.zip(right.pixels.as_chunks::<4>().0);
    let sum: u64 = pairs
        .flat_map(|(a, b)| a[..3].iter().zip(&b[..3]))
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    sum as f64 / (left.pixels.len() / 4 * 3).max(1) as f64
}

fn phone_text(item: &Value) -> Option<Text> {
    let side = |name: &str| item[name].as_f64();
    Some(Text {
        text: item["text"].as_str()?.to_string(),
        at: [side("x")?, side("y")?, side("w")?, side("h")?],
    })
}

fn surface_texts(node: &Value, out: &mut Vec<Text>) {
    if node["role"] == "text" && node["visible"] == true {
        let side = |name: &str| node["frame"][name].as_f64().unwrap_or(0.0);
        if let Some(text) = node["label"].as_str().filter(|text| !text.is_empty()) {
            out.push(Text {
                text: text.to_string(),
                at: [side("x"), side("y"), side("w"), side("h")],
            });
        }
    }
    for child in node["children"].as_array().into_iter().flatten() {
        surface_texts(child, out);
    }
}

/// Pairs each of Surface's texts with the first phone text that reads the same
/// and is not taken yet.
fn compare(ours: &[Text], theirs: &[Text]) -> Vec<Value> {
    let mut taken = vec![false; theirs.len()];
    ours.iter()
        .map(|text| {
            let found = (0..theirs.len()).find(|&i| !taken[i] && theirs[i].text == text.text);
            let Some(i) = found else {
                return json!({"text": text.text, "surface": text.at, "phone": null, "moved": false});
            };
            taken[i] = true;
            let moved = text.at.iter().zip(theirs[i].at).any(|(a, b)| (a - b).abs() > NEAR);
            json!({"text": text.text, "surface": text.at, "phone": theirs[i].at, "moved": moved})
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str, at: [f64; 4]) -> Text {
        Text {
            text: text.into(),
            at,
        }
    }

    #[test]
    fn shrink_averages_each_block_from_the_given_corner() {
        // Two pixels of border, then a 2 x 2 block of 10, 20, 30, 40 in red.
        let mut picture = Frame {
            width: 4,
            height: 3,
            pixels: vec![0; 4 * 3 * 4],
        };
        for (i, red) in [(6, 10u8), (7, 20), (10, 30), (11, 40)] {
            picture.pixels[i * 4] = red;
            picture.pixels[i * 4 + 3] = 255;
        }
        let small = shrink(&picture, (2, 1), 2, 1, 1).unwrap();
        assert_eq!(small.pixels, vec![25, 0, 0, 255]);
        assert!(shrink(&picture, (3, 1), 2, 1, 1).is_err());
    }

    #[test]
    fn mean_error_leaves_out_the_alpha() {
        let left = Frame {
            width: 1,
            height: 1,
            pixels: vec![10, 20, 30, 255],
        };
        let right = Frame {
            width: 1,
            height: 1,
            pixels: vec![13, 20, 24, 0],
        };
        assert_eq!(mean_error(&left, &right), 3.0);
    }

    #[test]
    fn texts_pair_in_order_and_report_what_moved_or_is_missing() {
        let ours = [
            text("name", [0.0, 0.0, 50.0, 16.0]),
            text("name", [0.0, 40.0, 50.0, 16.0]),
            text("only here", [0.0, 80.0, 50.0, 16.0]),
        ];
        let theirs = [
            text("name", [0.5, 0.0, 50.0, 16.0]),
            text("name", [0.0, 40.0, 58.0, 16.0]),
        ];
        let rows = compare(&ours, &theirs);
        assert_eq!(rows[0]["moved"], false);
        assert_eq!(rows[1]["moved"], true);
        assert!(rows[2]["phone"].is_null());
    }

    #[test]
    fn parts_count_only_their_own_band() {
        let white = Frame {
            width: 2,
            height: 6,
            pixels: vec![255; 2 * 6 * 4],
        };
        let mut dark = white.clone();
        // Two pixels in row 1, one in row 5, and one above both parts.
        for pixel in [0, 2, 3, 11] {
            dark.pixels[pixel * 4] = 0;
        }
        let tree = json!({"children": [
            {"testID": "low", "frame": {"y": 4.0}}, {"testID": "high", "frame": {"y": 1.0}}]});
        let rows = parts(&tree, &white, &dark, 12);
        assert_eq!(
            (&rows[0]["part"], &rows[0]["off"]),
            (&json!("high"), &json!(2))
        );
        assert_eq!(
            (&rows[1]["part"], &rows[1]["off"]),
            (&json!("low"), &json!(1))
        );
    }

    #[test]
    fn options_are_read_and_three_paths_are_needed() {
        let words = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
        let ask = ask(words(
            "a.json p.png out --parts --at 0,180 --scale 3 --texts t.json",
        ))
        .unwrap();
        assert_eq!((ask.at, ask.scale, ask.tolerance), ((0, 180), Some(3), 12));
        assert_eq!(ask.texts.as_deref(), Some("t.json"));
        assert!(ask.parts);
        assert!(super::ask(words("a.json p.png")).is_err());
        assert!(super::ask(words("a.json p.png out --at 5")).is_err());
    }
}
