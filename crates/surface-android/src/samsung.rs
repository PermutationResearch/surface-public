//! Registered only on Macs with an existing, provisioned dm2q working disk.
use std::path::PathBuf;
use std::process::Command;

pub const MODEL: &str = "SM-S916B";
const LABEL: &str = "com.surface.samsung";

pub fn enabled(adb: &str) -> bool {
    cfg!(target_os = "macos")
        && adb != "off"
        && std::env::var_os("HOME").is_some_and(|home| {
            PathBuf::from(home)
                .join(format!("Library/LaunchAgents/{LABEL}.plist"))
                .is_file()
        })
}

pub fn start() -> Result<(), String> {
    // launchd serializes simultaneous dashboard, CLI and login starts.
    // Unlike kickstart -k, start leaves a running guest alone.
    let output = Command::new("/bin/launchctl")
        .args(["start", LABEL])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "Cannot start {MODEL}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

pub fn running() -> bool {
    Command::new("/bin/launchctl")
        .args(["list", LABEL])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("\"PID\""))
}

