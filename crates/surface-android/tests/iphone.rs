//! Starting and stopping a saved iPhone. No real one is used: a copy of this
//! test runs under the name of the program that would run it, and macOS's own
//! tools tell Surface who has its disk open.
#![cfg(target_os = "macos")]

use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::thread::{self, sleep};
use std::time::{Duration, Instant};
use surface_android::{adb::Adb, iphone::IPhone, Phones, Start};

/// Does nothing, unless it was started as the iPhone's program.
#[test]
fn stand_in() {
    if std::env::var_os("SURFACE_STAND_IN").is_none() {
        return;
    }
    let _disk = File::open("Disk.img").unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend([1179_u32.to_be_bytes(), 2556_u32.to_be_bytes()].concat());
    for stream in UnixListener::bind("vphone.sock").unwrap().incoming() {
        let mut stream = stream.unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        // Surface also connects only to see whether somebody is there.
        let Ok(asked) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let result = match asked["method"].as_str().or(asked["t"].as_str()).unwrap() {
            "device.info" => {
                json!({"ios_version": "26.6.2", "screen": {"width": 393, "height": 852}})
            }
            "screenshot" => {
                if let Some(path) = asked["path"].as_str() {
                    fs::write(path, &png).unwrap();
                }
                json!({"lossless": true, "screen": {"width": 1179, "height": 2556}})
            }
            "apps.foreground" => json!({"bundle_id": "com.apple.Preferences"}),
            "ui.tree" => json!({"elements": [{"label": "General", "role": "button",
                "frame": {"x": 10, "y": 20, "width": 200, "height": 40}}]}),
            other => panic!("{other}"),
        };
        writeln!(stream, "{}", json!({"ok": true, "result": result})).unwrap();
    }
}

/// Notes how it was started, then becomes `stand_in` of the copy of this test.
/// A script would not do, as macOS calls that `sh` until it becomes the other.
const STARTER: &str = r#"
#include <libgen.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
int main(int count, char **words) {
    char *root = dirname(dirname(dirname(strdup(words[0])))), path[1024];
    mode_t mask = umask(0);
    umask(mask);
    snprintf(path, sizeof path, "%s/starts", root);
    FILE *starts = fopen(path, "a");
    for (int i = 1; i < count; i++) fprintf(starts, "%s ", words[i]);
    fprintf(starts, "%04o\n", mask);
    fclose(starts);
    snprintf(path, sizeof path, "%s/real/vphone-hv", root);
    setenv("SURFACE_STAND_IN", "1", 1);
    return execl(path, path, "--exact", "stand_in", NULL);
}
"#;

fn starter() -> &'static Path {
    static MADE: OnceLock<PathBuf> = OnceLock::new();
    MADE.get_or_init(|| {
        let made = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vphone-hv");
        let source = made.with_extension("c");
        fs::write(&source, STARTER).unwrap();
        let done = Command::new("cc").arg("-o").arg(&made).arg(source).status();
        assert!(done.unwrap().success());
        made
    })
}

struct Saved {
    root: PathBuf,
    vm: PathBuf,
}

impl Saved {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        // A socket's path has to be short.
        let root = PathBuf::from(format!("/private/tmp/sf-{}-{number}", std::process::id()));
        let vm = root.join("library/Phone");
        fs::create_dir_all(vm.join("hv-fw")).unwrap();
        fs::write(vm.join("hv-fw/boot-manifest-hash.txt"), "x").unwrap();
        fs::write(vm.join("Disk.img"), "unchanged").unwrap();
        fs::write(
            vm.join("restore-info.json"),
            r#"{"ios":{"version":"26.6.2"}}"#,
        )
        .unwrap();
        let config = r#"<plist version="1.0"><dict><key>memorySize</key><integer>2147483648</integer></dict></plist>"#;
        fs::write(vm.join("config.plist"), config).unwrap();
        let programs = root.join("Contents/MacOS");
        fs::create_dir_all(&programs).unwrap();
        fs::create_dir(root.join("real")).unwrap();
        let real = root.join("real/vphone-hv");
        fs::copy(std::env::current_exe().unwrap(), &real).unwrap();
        fs::copy(starter(), programs.join("vphone-hv")).unwrap();
        Self { root, vm }
    }

    fn phone(&self) -> IPhone {
        IPhone::new(&self.root, "Phone", &self.root).unwrap()
    }

    fn state(&self) -> String {
        state(&self.phone())
    }

    fn starts(&self) -> usize {
        let starts = fs::read_to_string(self.root.join("starts"));
        starts.map_or(0, |starts| starts.lines().count())
    }

    fn kill(&self) {
        let pid = fs::read_to_string(self.vm.join(".surface-host.pid")).unwrap();
        let killed = Command::new("/bin/kill").args(["-9", &pid]).status();
        assert!(killed.unwrap().success());
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        let path = self.root.join("real/vphone-hv");
        let _ = Command::new("/usr/bin/pkill")
            .arg("-9")
            .arg("-f")
            .arg(path)
            .status();
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn state(phone: &IPhone) -> String {
    phone.status().unwrap()["state"].as_str().unwrap().into()
}

fn wait(what: &str, ready: impl Fn() -> bool) {
    let began = Instant::now();
    while !ready() {
        assert!(began.elapsed() < Duration::from_secs(20), "{what}");
        sleep(Duration::from_millis(50));
    }
}

#[test]
fn it_starts_once_answers_and_stops() {
    let saved = Saved::new();
    let phone = saved.phone();
    let off = json!({"name": "Phone", "state": "offline", "engine": "vphone-hv", "memory_mb": 2048, "version": "26.6.2"});
    assert_eq!(phone.status().unwrap(), off);

    let first = phone.start().unwrap();
    assert_eq!(
        (&first["state"], &first["reused"]),
        (&json!("starting"), &json!(false))
    );
    let found = phone.check(Duration::from_secs(20)).unwrap();
    let answer = json!({"name": "Phone", "ios": "26.6.2", "width": 1179, "height": 2556, "layers": 1, "state": "verified"});
    assert_eq!(found, answer);
    // Another Surface finds the same one.
    assert_eq!(saved.phone().start().unwrap()["reused"], true);
    let starts = fs::read_to_string(saved.root.join("starts")).unwrap();
    let words = format!(
        "--config {}/config.plist --headless 0077\n",
        saved.vm.display()
    );
    assert_eq!(starts, words);
    let log = saved.root.join("Phone.boot.log");
    assert_eq!(log.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert!(fs::read_to_string(log)
        .unwrap()
        .contains("=== Surface boot 20"));

    assert_eq!(saved.phone().stop().unwrap(), off);
    assert_eq!(
        fs::read_to_string(saved.vm.join("Disk.img")).unwrap(),
        "unchanged"
    );
    assert!(phone.check(Duration::ZERO).is_err());
}

#[test]
fn starts_at_the_same_moment_open_its_disk_once() {
    let saved = Saved::new();
    let phones: Vec<_> = (0..4).map(|_| saved.phone()).collect();
    let new = thread::scope(|scope| {
        let starts: Vec<_> = phones
            .iter()
            .map(|phone| scope.spawn(|| phone.start()))
            .collect();
        let outs = starts
            .into_iter()
            .map(|start| start.join().unwrap().unwrap());
        outs.filter(|out| out["reused"] == false).count()
    });
    phones[0].check(Duration::from_secs(20)).unwrap();
    assert_eq!((new, saved.starts()), (1, 1));
}

#[test]
fn a_crashed_one_can_be_started_again() {
    let saved = Saved::new();
    let phone = saved.phone();
    phone.start().unwrap();
    phone.check(Duration::from_secs(20)).unwrap();
    saved.kill();
    // Both for the Surface that started it and for another.
    wait("it is seen to be off", || {
        state(&phone) == "offline" && saved.state() == "offline"
    });
    assert!(saved.vm.join("vphone.sock").exists());
    let problem = phone.status().unwrap()["problem"].to_string();
    assert!(problem.contains("boot log"), "{problem}");
    assert_eq!(saved.phone().start().unwrap()["reused"], false);
    phone.check(Duration::from_secs(20)).unwrap();
}

#[test]
fn a_disk_in_use_is_never_opened_twice() {
    let saved = Saved::new();
    let disk = File::open(saved.vm.join("Disk.img")).unwrap();
    let why = saved.phone().start().unwrap_err();
    assert!(why.contains("uses the iPhone's disk"), "{why}");
    // One that refuses may only be busy, which its open disk tells.
    drop(UnixListener::bind(saved.vm.join("vphone.sock")).unwrap());
    assert_eq!(saved.state(), "connecting");
    assert_eq!(saved.phone().start().unwrap()["reused"], true);
    assert!(saved.vm.join("vphone.sock").exists());
    drop(disk);
    // A program that another test starts now has it open for a moment too.
    wait("its disk to be free", || saved.state() == "offline");
    assert_eq!(saved.starts(), 0);
}

#[test]
fn a_program_that_took_its_number_is_left_alone() {
    let saved = Saved::new();
    let own = std::process::id().to_string();
    fs::write(saved.vm.join(".surface-host.pid"), own).unwrap();
    let _disk = File::open(saved.vm.join("Disk.img")).unwrap();
    assert_eq!(saved.state(), "offline");
    let why = saved.phone().stop().unwrap_err();
    assert!(why.contains("No iPhone that Surface started"), "{why}");
}

#[test]
fn another_iphone_is_never_stopped() {
    let (saved, other) = (Saved::new(), Saved::new());
    other.phone().start().unwrap();
    let pid = fs::read(other.vm.join(".surface-host.pid")).unwrap();
    fs::write(saved.vm.join(".surface-host.pid"), pid).unwrap();
    let why = saved.phone().stop().unwrap_err();
    assert!(why.contains("No iPhone that Surface started"), "{why}");
    other.phone().check(Duration::from_secs(20)).unwrap();
}

/// A script that runs in the background has the signal ignored that stops it.
#[test]
fn one_that_a_background_script_started_can_be_stopped() {
    let saved = Saved::new();
    let words = "trap '' INT; exec \"$0\" --exact stand_in_script";
    let test = std::env::current_exe().unwrap();
    let started = Command::new("/bin/sh")
        .args(["-c", words])
        .arg(test)
        .env("SURFACE_SCRIPT", &saved.root)
        .status();
    assert!(started.unwrap().success());
    saved.phone().check(Duration::from_secs(20)).unwrap();
    assert_eq!(saved.phone().stop().unwrap()["state"], "offline");
}

/// Does nothing, unless it is the script above.
#[test]
fn stand_in_script() {
    if let Some(root) = std::env::var_os("SURFACE_SCRIPT") {
        let root = Path::new(&root);
        let phone = IPhone::new(root, "Phone", root).unwrap();
        assert_eq!(phone.start().unwrap()["reused"], false);
    }
}

#[test]
fn an_unfinished_one_says_what_is_left_to_do() {
    let saved = Saved::new();
    let phone = saved.phone();
    let log = |text: &str| fs::write(saved.root.join("Phone.log"), text).unwrap();
    let problem = || phone.status().unwrap()["problem"].to_string();

    log("=== fw patch ===\n=== CFW install (host-mount) ===\nworking\n");
    assert_eq!(saved.state(), "incomplete");
    assert!(problem().contains("ios-vm.sh resume"));
    let lock = File::create(saved.root.join("Phone.setup.lock")).unwrap();
    lock.lock().unwrap();
    assert_eq!(saved.state(), "install");
    drop(lock);
    // A program that another test starts just now shares the lock for a moment.
    wait("the lock is free", || saved.state() == "incomplete");
    assert!(phone.start().unwrap_err().contains("ios-vm.sh resume"));

    log("=== CFW install ===\nError: installation failed. See the log\n");
    let install = saved.root.join("Phone.install.log");
    fs::write(install, "[*] Patch preset: a\nVolume failed to mount\n").unwrap();
    assert_eq!(saved.state(), "incomplete");
    assert!(problem().contains("disk mount failed"));

    log("=== CFW install ===\nCFW VM created.\n");
    assert_eq!(saved.state(), "offline");
    fs::remove_file(saved.root.join("Contents/MacOS/vphone-hv")).unwrap();
    assert_eq!(saved.state(), "no-host");
    fs::remove_file(saved.vm.join("Disk.img")).unwrap();
    assert_eq!(phone.status().unwrap()["state"], "missing");
    assert!(phone.start().is_err());
    for name in ["", "../Phone", ".Phone", "a b"] {
        assert!(
            IPhone::new(&saved.root, name, Path::new("/")).is_err(),
            "{name}"
        );
    }
}

#[test]
fn it_is_listed_with_the_other_phones() {
    let saved = Saved::new();
    let phones = Phones::new(Adb::new("off"), None).with_iphone(saved.phone());
    let listed = || {
        phones.look();
        phones.computer().unwrap()["phones"][0].clone()
    };
    assert_eq!(
        (&listed()["name"], &listed()["state"]),
        (&json!("Phone"), &json!("off"))
    );
    let summary = phones.summary();
    assert_eq!(
        (&summary["can_start"], &summary["problem"]),
        (&json!(true), &json!(""))
    );

    assert_eq!(phones.start(&json!({"name": "Phone"})), Ok(Start::Now));
    wait("it is on", || listed()["state"] == "on");
    assert_eq!(phones.summary()["devices"][0]["id"], "ios-vm-Phone");
    saved.kill();
    wait("it is off", || listed()["state"] == "off");
    let summary = phones.summary();
    assert_eq!(
        (&summary["devices"], &summary["problem"]),
        (&json!([]), &json!(""))
    );
}
