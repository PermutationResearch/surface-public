//! Turning on a saved Samsung phone, with a stand-in for all of its programs.
#![cfg(target_os = "macos")]

use std::fs::{self, File};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::sleep;
use std::time::Duration;
use surface_android::samsung::{command, install, Storage};

/// Does nothing, unless it was started as the phone, with its disk open.
#[test]
fn stand_in() {
    if let Some(disk) = std::env::var_os("SURFACE_STAND_IN") {
        let _disk = File::open(disk).unwrap();
        sleep(Duration::from_secs(20));
    }
}

struct Saved(PathBuf);

impl Saved {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!("sf-samsung-{}-{number}", std::process::id()));
        let saved = Self(home);
        for file in ["boot-inputs/S23/disk.img", DISK, OVERLAY, VAULT] {
            let file = saved.root().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "data").unwrap();
        }
        let adb = saved.0.join("adb");
        fs::write(&adb, "#!/bin/sh\necho \"$@\" >> \"$0.log\"\n").unwrap();
        fs::set_permissions(adb, PermissionsExt::from_mode(0o755)).unwrap();
        let tool = saved.root().join("tools/macos/run-stock.sh");
        fs::create_dir_all(tool.parent().unwrap()).unwrap();
        fs::write(tool, "echo \"$DM2Q_SLOW_DISK $*\"\n").unwrap();
        saved
    }
    fn root(&self) -> PathBuf {
        self.0.join("Samsung-Phone-Emulator")
    }
    fn on(&self, storage: Storage) -> Result<Option<Command>, String> {
        command(&self.0, &storage, self.0.join("adb").to_str().unwrap())
    }
    fn turn_on(&self) -> Result<Option<Command>, String> {
        let (image, volume) = (self.0.join("image"), "/".into());
        self.on(Storage { image, volume })
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const DISK: &str = "run-macos/S23-disk.img";
const OVERLAY: &str = "run-macos/S23-disk.img.efs-overlay";
const VAULT: &str = "run-macos/S23-disk.img.hwvault";

#[test]
fn the_saved_phone_is_turned_on() {
    let saved = Saved::new();
    let out = saved
        .turn_on()
        .unwrap()
        .expect("a command")
        .output()
        .unwrap();
    let words = "1 --firmware boot-inputs/S23 --ram 4G --run-seconds 0\n";
    assert_eq!(String::from_utf8_lossy(&out.stdout), words);
    let adb = fs::read_to_string(saved.0.join("adb.log")).unwrap();
    assert_eq!(adb, "start-server\n");
}

#[test]
fn one_that_is_on_is_left_alone_and_others_block_it() {
    let saved = Saved::new();
    let disk = saved.root().join(DISK);
    let program = saved.0.join("dm2q-emu");
    fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let mut phone = Command::new(program)
        .args(["--exact", "stand_in"])
        .env("SURFACE_STAND_IN", &disk)
        .spawn()
        .unwrap();
    let on = (0..100).any(|_| {
        sleep(Duration::from_millis(50));
        matches!(saved.turn_on(), Ok(None))
    });
    let also = File::open(&disk).unwrap();
    let both = saved.turn_on();
    phone.kill().unwrap();
    phone.wait().unwrap();
    assert!(on, "it was not found");
    assert!(both.is_err(), "another program has its disk open too");
    assert!(saved.turn_on().is_err());
    drop(also);
    assert!(saved.turn_on().unwrap().is_some());
}

#[test]
fn a_missing_part_never_makes_a_new_phone() {
    let saved = Saved::new();
    for part in [DISK, OVERLAY, VAULT] {
        let file = saved.root().join(part);
        fs::write(&file, "").unwrap();
        assert!(saved.turn_on().is_err(), "{part} is empty");
        fs::remove_file(&file).unwrap();
        assert!(saved.turn_on().is_err(), "{part} is missing");
        fs::write(&file, "data").unwrap();
    }
    fs::write(saved.root().join(DISK), "half").unwrap();
    assert!(saved.turn_on().is_ok());
    fs::write(saved.root().join(DISK), "ha").unwrap();
    assert!(saved.turn_on().is_err(), "a disk that was not copied whole");
    fs::remove_file(saved.root().join(DISK)).unwrap();
    symlink("../boot-inputs/S23/disk.img", saved.root().join(DISK)).unwrap();
    assert!(
        saved.turn_on().is_err(),
        "the firmware is not the phone's disk"
    );
}

#[test]
fn a_disk_that_does_not_open_stops_it() {
    let saved = Saved::new();
    let image = saved.0.join("image");
    fs::write(&image, "no disk").unwrap();
    let volume = saved.0.join("volume");
    let why = saved.on(Storage { image, volume }).unwrap_err();
    assert!(why.starts_with("hdiutil"), "{why}");
}

#[test]
fn it_is_set_to_turn_on_at_login() {
    let saved = Saved::new();
    let file = saved
        .0
        .join("Library/LaunchAgents/com.surface.samsung.plist");
    let program = saved.0.join("surface");
    assert_eq!(install(&saved.0, &program), Ok(true));
    assert_eq!(install(&saved.0, &program), Ok(false));
    let shown = Command::new("/usr/bin/plutil")
        .arg("-p")
        .arg(&file)
        .output()
        .unwrap();
    let shown = String::from_utf8_lossy(&shown.stdout).into_owned();
    for part in [
        "\"com.surface.samsung\"",
        "/surface\"",
        "=> \"samsung\"",
        "/usr/sbin",
    ] {
        assert!(shown.contains(part), "{part} in {shown}");
    }
}
