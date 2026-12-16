//! Paints an app spec to a PNG file, with no server.
//!
//!   cargo run -p surface-runtime --example screenshot -- app.json out.png [actions.json]
//!
//! `actions.json` is an optional `{"actions": [...]}` script to run first, for
//! example a scroll. Set `SURFACE_ASSETS` to the folder holding the pictures.

use std::{env, fs, process::exit};

use surface_runtime::{load_app_json, Session};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let (Some(spec), Some(out)) = (args.first(), args.get(1)) else {
        eprintln!("usage: screenshot <app.json> <out.png> [actions.json]");
        exit(2);
    };
    let run = || -> Result<(), String> {
        let read = |path: &String| fs::read_to_string(path).map_err(|err| format!("{path}: {err}"));
        let mut session = Session::open(load_app_json(&read(spec)?)?, "phone")?;
        if let Some(path) = args.get(2) {
            let script =
                serde_json::from_str(&read(path)?).map_err(|err| format!("{path}: {err}"))?;
            let report = session.run_script(&script);
            if !report.ok {
                return Err(format!("{path}: {}", report.detail));
            }
        }
        let png = surface_core::encode_png(&session.screenshot());
        fs::write(out, png).map_err(|err| format!("{out}: {err}"))
    };
    if let Err(err) = run() {
        eprintln!("{err}");
        exit(1);
    }
}
