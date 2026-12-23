//! Registered only on Macs with an existing, provisioned dm2q working disk.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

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

/// The disk image that holds the phone, and where it shows when it is open.
pub struct Storage {
    pub image: PathBuf,
    pub volume: PathBuf,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            image: "/Volumes/LaCie/surface-android.sparseimage".into(),
            volume: "/Volumes/SurfaceAndroid".into(),
        }
    }
}

impl Storage {
    fn is_open(&self) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let volume = fs::metadata(&self.volume).map(|v| (v.dev(), v.ino()));
            let above = fs::metadata(self.volume.join("..")).map(|v| (v.dev(), v.ino()));
            // At the top of a disk, .. leads to another disk or, at /, nowhere.
            matches!((volume, above), (Ok(v), Ok(a)) if v.0 != a.0 || v == a)
        }
        #[cfg(not(unix))]
        false
    }

    /// Waits for the external disk, as at login it may not be there yet.
    fn open(&self) -> Result<(), String> {
        if self.is_open() {
            return Ok(());
        }
        println!("Waiting for {}", self.image.display());
        while !self.image.is_file() && !self.is_open() {
            sleep(Duration::from_secs(5));
        }
        if !self.is_open() {
            let mut attach = Command::new("hdiutil");
            run(attach.args(["attach", "-nobrowse"]).arg(&self.image))?;
        }
        match self.is_open() {
            true => Ok(()),
            false => Err(format!("{} did not open", self.volume.display())),
        }
    }
}

fn run(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{name}: {status}")),
        Err(err) => Err(format!("{name}: {err}")),
    }
}

/// The command that turns the saved phone on, or None when it is on already.
/// It never makes a new phone in place of a missing one.
pub fn command(home: &Path, storage: &Storage, adb: &str) -> Result<Option<Command>, String> {
    storage.open()?;
    let root = home.join("Samsung-Phone-Emulator");
    let original = root.join("boot-inputs/S23/disk.img");
    let disk = root.join("run-macos/S23-disk.img");
    let beside = |ending: &str| {
        let mut name = disk.clone().into_os_string();
        name.push(ending);
        PathBuf::from(name)
    };
    for file in [&disk, &beside(".efs-overlay"), &beside(".hwvault")] {
        if !fs::metadata(file).is_ok_and(|file| file.is_file() && file.len() > 0) {
            return Err(format!("Missing saved phone state: {}", file.display()));
        }
    }
    let same = || -> io::Result<bool> {
        let size = |file: &Path| fs::metadata(file).map(|file| file.len());
        Ok(disk.canonicalize()? == original.canonicalize()? || size(&disk)? != size(&original)?)
    };
    if same().map_err(|err| format!("{}: {err}", original.display()))? {
        return Err("Expected the phone's own disk, apart from the firmware's".into());
    }
    // It tells adb where it is. An `adb connect` as well would compete with that.
    run(Command::new(adb).arg("start-server"))?;
    if in_use(&disk)? {
        return Ok(None);
    }
    let mut command = Command::new("/bin/sh");
    command
        .args(["tools/macos/run-stock.sh", "--firmware", "boot-inputs/S23"])
        .args(["--ram", "4G", "--run-seconds", "0"])
        .env("DM2Q_SLOW_DISK", "1")
        .current_dir(root);
    Ok(Some(command))
}

/// Whether the phone itself has its disk open. Anything else there is an error.
fn in_use(disk: &Path) -> Result<bool, String> {
    let out = Command::new("lsof")
        .args(["-nP", "-Fpc"])
        .arg(disk)
        .output();
    let out = out.map_err(|err| format!("lsof: {err}"))?;
    if out.status.code() == Some(1) && out.stdout.is_empty() && out.stderr.is_empty() {
        return Ok(false);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let users: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix('c'))
        .collect();
    if out.status.success() && users == ["dm2q-emu"] {
        return Ok(true);
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(format!(
        "Cannot confirm that only the phone uses {}: {users:?} {}",
        disk.display(),
        why.trim()
    ))
}

/// Has macOS turn the phone on at every login. macOS and not Surface then owns
/// it, so it stays on when Surface restarts. One that runs now is left alone.
/// Returns whether that changed anything.
pub fn install(home: &Path, program: &Path) -> Result<bool, String> {
    let file = home.join(format!("Library/LaunchAgents/{LABEL}.plist"));
    let log = home.join("Library/Logs/surface-samsung.log");
    let text = |value: &Path| plist::Value::from(value.to_string_lossy().into_owned());
    let mut path = plist::Dictionary::new();
    path.insert(
        "PATH".into(),
        "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".into(),
    );
    let mut service = plist::Dictionary::new();
    service.insert("Label".into(), LABEL.into());
    let words = vec![text(program), "samsung".into()];
    service.insert("ProgramArguments".into(), words.into());
    service.insert("EnvironmentVariables".into(), path.into());
    service.insert("StandardOutPath".into(), text(&log));
    service.insert("StandardErrorPath".into(), text(&log));
    service.insert("ProcessType".into(), "Interactive".into());
    let service = plist::Value::from(service);
    if plist::Value::from_file(&file).is_ok_and(|now| now == service) {
        return Ok(false);
    }
    let written = || -> Result<(), Box<dyn std::error::Error>> {
        fs::create_dir_all(file.parent().unwrap_or(home))?;
        // Never half a file, which macOS would skip at login.
        let new = file.with_extension("new");
        service.to_file_xml(&new)?;
        Ok(fs::rename(new, &file)?)
    };
    written().map_err(|err| format!("{}: {err}", file.display()))?;
    Ok(true)
}
