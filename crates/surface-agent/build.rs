//! Makes the small program that turns speech into text, so that it is inside
//! this one. Only macOS has the speech model it uses.
use std::{env, fs, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=voice.swift");
    let made = Path::new(&env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("voice");
    let is = |name: &str, value: &str| env::var(name).is_ok_and(|is| is == value);
    if is("CARGO_CFG_TARGET_OS", "macos") {
        let chip = if is("CARGO_CFG_TARGET_ARCH", "aarch64") {
            "arm64"
        } else {
            "x86_64"
        };
        let done = Command::new("swiftc")
            .args([
                "-parse-as-library",
                "-O",
                "voice.swift",
                "-target",
                &format!("{chip}-apple-macosx13.0"),
                "-o",
            ])
            .arg(&made)
            .output();
        match done {
            Ok(done) if done.status.success() => return,
            Ok(done) => println!(
                "cargo:warning=built without speech: {}",
                String::from_utf8_lossy(&done.stderr)
                    .lines()
                    .next()
                    .unwrap_or("swiftc failed")
            ),
            Err(why) => println!("cargo:warning=built without speech: swiftc: {why}"),
        }
    }
    fs::write(made, "").expect("OUT_DIR can be written to");
}
