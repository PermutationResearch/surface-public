//! `surface phone run` as a test run uses it, with an Android SDK made of shell
//! scripts. `throwaway.rs` in surface-android tests the removal on Windows too.
#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread::sleep;
use std::time::Duration;

/// `on` holds a folder for each emulator that runs, named by its id.
const SDK: &str = r#"mkdir -p "$0/avd" "$0/on" "$0/sdk/platform-tools" "$0/sdk/emulator" && cd "$0/sdk"
for abi in x86_64 arm64-v8a; do
  mkdir -p system-images/android-34/default/$abi && : > system-images/android-34/default/$abi/system.img
done
cat > platform-tools/adb <<'END'
#!/bin/sh
root=$(cd "$(dirname "$0")/../.." && pwd)
[ "$1" = devices ] && { echo List; for d in "$root"/on/*; do [ -e "$d/name" ] && printf '%s\tdevice\n' "${d##*/}"; done; exit 0; }
name=$(cat "$root/on/$2/name") || { echo "device not found" >&2; exit 1; }
case "$*" in
  *"emu avd path") echo "$root/avd/$name.avd";;
  *"emu avd name") echo "$name";;
  *"getprop sys.boot_completed; getprop ro.boot"*) printf '1\n%s\nSdk\n14\nPhysical size: 1080x2400\nPhysical density: 420\n' "$name";;
  */sdcard/*) [ -e "$root/on/$2/files" ] && exit; touch "$root/on/$2/files"; echo "No such file or directory" >&2; exit 1;;
  *"dumpsys window"*) echo "mCurrentFocus=Window{1 u0 org.chat/org.chat.Main}";;
esac
END
cat > emulator/emulator <<'END'
#!/bin/sh
root=$(cd "$(dirname "$0")/../.." && pwd)
[ "$1" = -list-avds ] && { for f in "$root"/avd/*.ini; do [ -e "$f" ] && basename "$f" .ini; done; exit 0; }
echo "$*" >> "$root/started"
port=5554
# Only one can make this file. Not every mkdir fails for the second of two.
until (set -C; : > "$root/port-$port") 2>/dev/null; do port=$((port + 2)); done
on="$root/on/emulator-$port"
trap 'rm -rf "$on" "$root/port-$port"; exit 0' TERM
mkdir -p "$on" "$root/avd/$2.avd/hardware-qemu.ini.lock"
# The name comes whole, as adb lists the phone from then on.
echo $$ > "$on/pid"; echo "$2" > "$on/name.new"; mv "$on/name.new" "$on/name"
while :; do sleep 0.1; done
END
chmod +x platform-tools/adb emulator/emulator"#;

struct Computer(PathBuf);

impl Computer {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("surface-run-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // A shell writes them: a file this program has open cannot be run.
        let made = Command::new("sh").args(["-c", SDK]).arg(&dir).status();
        assert!(made.unwrap().success());
        Self(dir)
    }

    /// `surface phone run`, with `script` as the test.
    fn run(&self, options: &[&str], script: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_surface"));
        command
            .args(["phone", "run"])
            .args(options)
            .arg("--adb")
            .arg(self.0.join("sdk/platform-tools/adb"))
            .args(["--", "sh", "-c", script])
            .current_dir(&self.0)
            .env("ANDROID_AVD_HOME", self.0.join("avd"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.0.join(folder))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name != "throwaway-turn.lock")
            .collect();
        names.sort();
        names
    }

    fn assert_nothing_left(&self) {
        assert_eq!(self.names("on"), [""; 0], "no emulator runs");
        assert_eq!(self.names("avd"), [""; 0], "no file of a phone is left");
        assert!(!self.0.join("var").exists(), "nor anything Surface kept");
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        for on in self.names("on") {
            if let Ok(pid) = fs::read_to_string(self.0.join("on").join(on).join("pid")) {
                end(pid.trim());
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn end(pid: &str) {
    let _ = Command::new("kill").args(["-9", pid]).status();
}

fn said(out: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..600 {
        if done() {
            return;
        }
        sleep(Duration::from_millis(50));
    }
    panic!("never {what}");
}

fn first_line(child: &mut Child) -> String {
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    line.trim().to_string()
}

#[test]
fn a_run_gets_a_phone_of_its_own_and_leaves_nothing() {
    let computer = Computer::new("own");
    let on = computer.0.join("on");
    // The phone can keep files by the time the test begins.
    let script = format!(
        "cd '{}'/$ANDROID_SERIAL && cat name && [ -e files ] && exit 7",
        on.display()
    );
    let out = computer.run(&["--force"], &script).output().unwrap();
    let (printed, errors) = said(&out);
    assert!(printed.starts_with("Throwaway_"), "{printed}{errors}");
    assert_eq!(out.status.code(), Some(7), "the test's own result");
    computer.assert_nothing_left();

    // A phone that will not be started again has no use for a saved state.
    let started = fs::read_to_string(computer.0.join("started")).unwrap();
    assert!(started.contains("-no-snapshot "), "{started}");
}

#[test]
fn a_run_that_cannot_begin_leaves_nothing() {
    let computer = Computer::new("none");
    let mut command = computer.run(&["--force"], "");
    let args: Vec<_> = command.get_args().map(ToOwned::to_owned).collect();
    let missing = Command::new(command.get_program())
        .args(&args[..args.len() - 3])
        .arg("no-such-program")
        .current_dir(&computer.0)
        .env("ANDROID_AVD_HOME", computer.0.join("avd"))
        .output()
        .unwrap();
    let (_, errors) = said(&missing);
    assert_eq!(missing.status.code(), Some(1));
    assert!(errors.contains("could not run no-such-program"), "{errors}");
    computer.assert_nothing_left();

    let broken =
        "#!/bin/sh\n[ \"$1\" = -list-avds ] && exit\necho 'ERROR | No disk space'; exit 1\n";
    let copy = computer.0.join("broken");
    fs::write(&copy, broken).unwrap();
    let emulator = computer.0.join("sdk/emulator/emulator");
    let copied = Command::new("sh")
        .args(["-c", "cat \"$0\" > \"$1\""])
        .args([&copy, &emulator])
        .status();
    assert!(copied.unwrap().success());
    let out = command.output().unwrap();
    let (_, errors) = said(&out);
    assert!(errors.contains("did not start: No disk space"), "{errors}");
    assert_eq!(out.status.code(), Some(1));
    computer.assert_nothing_left();
}

#[test]
fn two_runs_at_once_have_two_phones() {
    let computer = Computer::new("two");
    // Each stays until the other's phone is ready too, so they do run at once.
    // It says so in a file that stays, as the first to see both may be gone with
    // its phone before the other looks again.
    let ready = computer.0.join("ready");
    fs::create_dir(&ready).unwrap();
    let script = format!(
        r#"cd '{}' && cat $ANDROID_SERIAL/name && cd '{}' && : > $ANDROID_SERIAL && n=0
until [ "$(ls | wc -l)" -ge 2 ] || [ "$n" -ge 600 ]; do
  sleep 0.1
  n=$((n + 1))
done
ls | wc -l"#,
        computer.0.join("on").display(),
        ready.display()
    );
    // Into files, so that a failure can tell what the other run was doing.
    let file = |run: &str, kind: &str| computer.0.join(format!("{run}.{kind}"));
    let runs = ["one", "two"];
    let mut started = runs.map(|run| {
        let to = |kind| Stdio::from(fs::File::create(file(run, kind)).unwrap());
        let mut command = computer.run(&["--force"], &script);
        command.stdout(to("out")).stderr(to("err")).spawn().unwrap()
    });
    // One that waits in vain ends after a minute, and the other may never.
    for _ in 0..900 {
        if started
            .iter_mut()
            .all(|run| run.try_wait().unwrap().is_some())
        {
            break;
        }
        sleep(Duration::from_millis(100));
    }
    let state = format!(
        "phones on: {:?}, ready: {:?}, made: {:?}, started: {:?}",
        computer.names("on"),
        computer.names("ready"),
        computer.names("avd"),
        fs::read_to_string(computer.0.join("started")),
    );
    let ends = started.each_mut().map(|run| {
        let end = run.try_wait().unwrap();
        let _ = run.kill();
        let _ = run.wait();
        end
    });
    let said = runs.map(|run| {
        ["out", "err"].map(|kind| fs::read_to_string(file(run, kind)).unwrap_or_default())
    });
    let names = said.each_ref().map(|[printed, _]| {
        let mut lines = printed.lines();
        let name = lines.next().unwrap_or_default().to_string();
        let count = lines.next().map(str::trim);
        assert_eq!(count, Some("2"), "{ends:?}\n{said:#?}\n{state}");
        name
    });
    assert_ne!(names[0], names[1]);
    computer.assert_nothing_left();
}

#[test]
fn a_killed_run_still_has_its_phone_removed() {
    let computer = Computer::new("killed");
    let mut run = computer
        .run(&["--force"], "echo $$; exec sleep 60")
        .spawn()
        .unwrap();
    let test = first_line(&mut run);
    assert_eq!(computer.names("on").len(), 1);
    run.kill().unwrap();
    run.wait().unwrap();
    until("removed", || {
        computer.names("on").is_empty() && computer.names("avd").is_empty()
    });
    computer.assert_nothing_left();
    end(&test);
}

#[test]
fn runs_start_their_phones_one_after_another() {
    let computer = Computer::new("turn");
    let turn = fs::File::create(computer.0.join("avd/throwaway-turn.lock")).unwrap();
    turn.lock().unwrap();
    let mut run = computer.run(&[], "true").spawn().unwrap();
    let mut line = String::new();
    BufReader::new(run.stderr.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.contains("waits for another run's phone"), "{line}");
    sleep(Duration::from_millis(500));
    assert!(run.try_wait().unwrap().is_none());
    assert!(!computer.0.join("started").exists(), "not started yet");
    run.kill().unwrap();
    run.wait().unwrap();
    until("removed", || computer.names("avd").is_empty());
}

#[test]
fn a_run_needs_a_command() {
    let computer = Computer::new("usage");
    let out = Command::new(env!("CARGO_BIN_EXE_surface"))
        .args(["phone", "run", "--adb"])
        .arg(computer.0.join("sdk/platform-tools/adb"))
        .env("ANDROID_AVD_HOME", computer.0.join("avd"))
        .output()
        .unwrap();
    let (_, errors) = said(&out);
    assert!(errors.contains("-- COMMAND"), "{errors}");
    assert_eq!(out.status.code(), Some(1));
    assert!(!Path::new(&computer.0.join("started")).exists());
}
