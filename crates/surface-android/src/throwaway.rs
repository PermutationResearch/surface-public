//! Phones made for one run, which leave nothing behind.
//!
//! A file beside the phone marks it as one to throw away. The run it is for
//! keeps that file locked, and the computer lets go of the lock however the run
//! ends. Whoever gets the lock then knows that the run is over, and removes
//! what is left of the phone.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::emulator::detach;
use crate::sdk::{is_name, Sdk};

const PREFIX: &str = "Throwaway_";
const MARK: &str = "throwaway";
/// How long an emulator gets to close by itself.
const CLOSE_LIMIT: Duration = Duration::from_secs(10);
const REMOVE_LIMIT: Duration = Duration::from_secs(40);

/// A phone for the run that holds this. Dropping it removes the phone.
pub struct Throwaway {
    pub name: String,
    sdk: Sdk,
    place: Place,
    /// Locked for as long as the run goes on.
    _mark: File,
}

impl Throwaway {
    /// Take a name that no phone has. Nothing is started yet.
    pub fn claim(sdk: &Sdk) -> Result<Self, String> {
        let place = Place::of(sdk)?;
        let (name, mark) = place.claim()?;
        Ok(Self {
            name,
            sdk: sdk.clone(),
            place,
            _mark: mark,
        })
    }

    /// The phone's own folder. What is kept in it goes with the phone.
    pub fn folder(&self) -> PathBuf {
        self.place.folder(&self.name)
    }

    /// Leave a program behind that removes the phone if this one is killed.
    /// `surface` is this program, whose `phone clean-after` calls `clean_after`.
    pub fn guard(&self, surface: &Path) -> Result<(), String> {
        let mut command = Command::new(surface);
        command
            .args(["phone", "clean-after", &self.name, "--adb"])
            .arg(self.sdk.adb_path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        detach(&mut command);
        command
            .spawn()
            .map(drop)
            .map_err(|err| format!("could not start what cleans up after the run: {err}"))
    }

    /// Wait until no other run is starting its phone, and keep the others waiting
    /// while the returned file is held. Each then counts the memory that is
    /// really left, as a phone takes its share only while it starts.
    pub fn turn(&self, waits: impl FnOnce()) -> Result<File, String> {
        let no_turn = |err| format!("could not wait for other runs: {err}");
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.place.home.join("throwaway-turn.lock"))
            .map_err(no_turn)?;
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => waits(),
            Err(TryLockError::Error(err)) => return Err(no_turn(err)),
        }
        file.lock().map_err(no_turn)?;
        Ok(file)
    }
}

impl Drop for Throwaway {
    fn drop(&mut self) {
        if let Err(why) = self.place.remove(&self.name) {
            eprintln!("{why}");
        }
    }
}

/// Wait until the run this phone was made for is over, then remove what the run
/// did not remove itself.
pub fn clean_after(sdk: &Sdk, name: &str) -> Result<(), String> {
    Place::of(sdk)?.clean_after(name)
}

/// Remove the phones of runs that ended without cleaning up, as when the
/// computer went off. Returns each one's name, or why it could not be removed.
pub fn sweep(sdk: &Sdk) -> Vec<Result<String, String>> {
    Place::of(sdk).map_or_else(|why| vec![Err(why)], |place| place.sweep())
}

/// Whether an emulator has this phone on, whoever started it.
pub(crate) fn is_running(sdk: &Sdk, name: &str) -> Result<bool, String> {
    Place::of(sdk)?.end(name, End::Look)
}

/// Whether the phone in this folder is one to throw away. Surface does not start
/// such a phone again after a crash: its run should see that it crashed.
pub(crate) fn is_marked(folder: &Path) -> bool {
    folder.with_extension(MARK).exists()
}

/// Where the phones are, and whether they are Windows programs.
struct Place {
    home: PathBuf,
    windows: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Ask,
    Look,
    Force,
}

impl Place {
    fn of(sdk: &Sdk) -> Result<Self, String> {
        Ok(Self {
            home: sdk.home()?.here,
            windows: sdk.is_windows(),
        })
    }

    fn mark(&self, name: &str) -> PathBuf {
        self.home.join(format!("{name}.{MARK}"))
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.home.join(format!("{name}.avd"))
    }

    fn known(&self, name: &str) -> PathBuf {
        self.home.join(format!("{name}.ini"))
    }

    fn claim(&self) -> Result<(String, File), String> {
        let failed = |err| format!("could not make a throwaway phone: {err}");
        fs::create_dir_all(&self.home).map_err(failed)?;
        for number in 1..1000 {
            let name = format!("{PREFIX}{}_{number}", std::process::id());
            if self.known(&name).exists() || self.folder(&name).exists() {
                continue;
            }
            let path = self.mark(&name);
            let mark = match File::options().create_new(true).write(true).open(&path) {
                Ok(mark) => mark,
                Err(_) if path.exists() => continue,
                Err(err) => return Err(failed(err)),
            };
            match mark.try_lock() {
                // Another Surface may have swept it away before it was locked.
                Ok(()) if path.exists() => return Ok((name, mark)),
                Ok(()) | Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(err)) => {
                    let _ = fs::remove_file(&path);
                    return Err(failed(err));
                }
            }
        }
        Err("could not find a free name for a throwaway phone".into())
    }

    fn clean_after(&self, name: &str) -> Result<(), String> {
        if !is_throwaway(name) {
            return Err(format!("{name} is not a throwaway phone"));
        }
        let path = self.mark(name);
        let Ok(mark) = File::open(&path) else {
            return Ok(());
        };
        mark.lock()
            .map_err(|err| format!("could not wait for the run of {name}: {err}"))?;
        if path.exists() {
            self.remove(name)?;
        }
        Ok(())
    }

    fn sweep(&self) -> Vec<Result<String, String>> {
        let Ok(entries) = fs::read_dir(&self.home) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                let name = file.strip_suffix(MARK)?.strip_suffix('.')?;
                if !is_throwaway(name) {
                    return None;
                }
                let mark = File::open(entry.path()).ok()?;
                mark.try_lock().ok()?;
                // Its run may have removed it just now.
                entry
                    .path()
                    .exists()
                    .then(|| self.remove(name).map(|()| name.to_string()))
            })
            .collect()
    }

    /// Close the phone and delete it. The mark goes last, so that a removal that
    /// is cut off is done again. Call it with the mark locked.
    fn remove(&self, name: &str) -> Result<(), String> {
        let began = Instant::now();
        let mut end = End::Ask;
        let mut deleted = false;
        loop {
            if self.end(name, end)? {
                deleted = false;
            } else if deleted {
                // None was started while its files were being deleted.
                break;
            } else {
                let _ = fs::remove_file(self.known(name));
                let _ = fs::remove_dir_all(self.folder(name));
                deleted = !self.known(name).exists() && !self.folder(name).exists();
            }
            if began.elapsed() > REMOVE_LIMIT {
                return Err(format!(
                    "could not remove {name}. Surface tries again when it starts, or close its emulator and delete {}",
                    self.folder(name).display()
                ));
            }
            end = if began.elapsed() < CLOSE_LIMIT {
                End::Look
            } else {
                End::Force
            };
            if !deleted {
                sleep(Duration::from_millis(200));
            }
        }
        fs::remove_file(self.mark(name)).map_err(|err| format!("could not remove {name}: {err}"))
    }

    /// Whether a program runs this phone, after doing as asked to each. They are
    /// found by the phone's name in their command, which no other program has,
    /// so one is found however it was started and none is taken for another.
    fn end(&self, name: &str, end: End) -> Result<bool, String> {
        let command = format!("-avd {name} ");
        let mut ask = if self.windows {
            // Windows has no way to ask a program without a window to close.
            let stop = if end == End::Look {
                ""
            } else {
                "; Stop-Process -Id $_.ProcessId -Force"
            };
            let script = format!("Get-CimInstance Win32_Process | Where-Object {{ $_.ProcessId -ne $PID -and $_.CommandLine -like '*{command}*' }} | ForEach-Object {{ $_.ProcessId{stop} }}");
            let mut ask = Command::new("powershell.exe");
            ask.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
            ask
        } else {
            let mut ask = Command::new(if end == End::Look { "pgrep" } else { "pkill" });
            match end {
                End::Ask => drop(ask.arg("-TERM")),
                End::Force => drop(ask.arg("-KILL")),
                End::Look => {}
            }
            ask.args(["-f", "--", &command]);
            ask
        };
        let out = ask
            .stdin(Stdio::null())
            .output()
            .map_err(|err| format!("could not look for the programs of {name}: {err}"))?;
        match out.status.code() {
            Some(0) if self.windows => Ok(!out.stdout.trim_ascii().is_empty()),
            Some(0) => Ok(true),
            Some(1) if !self.windows => Ok(false),
            _ => Err(format!(
                "could not look for the programs of {name}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )),
        }
    }
}

/// Only such a phone is ever deleted.
fn is_throwaway(name: &str) -> bool {
    name.starts_with(PREFIX) && is_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Child;

    fn place(name: &str) -> Place {
        let home = std::env::temp_dir().join(format!("surface-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        Place {
            home,
            windows: cfg!(windows),
        }
    }

    /// Files as a phone has them, and a program that has the phone's name in its
    /// command as the emulator does.
    fn make(place: &Place, name: &str) -> Child {
        fs::create_dir_all(place.folder(name).join("hardware-qemu.ini.lock")).unwrap();
        fs::write(place.folder(name).join("userdata-qemu.img"), "apps").unwrap();
        fs::write(place.known(name), "path=x").unwrap();
        let mut command = if cfg!(windows) {
            let mut command = Command::new("powershell.exe");
            let script = format!("Start-Sleep 60 # -avd {name} -no-audio");
            command.args(["-NoProfile", "-Command", &script]);
            command
        } else {
            let mut command = Command::new("sh");
            let script = "while :; do sleep 0.1; done";
            command.args(["-c", script, "emulator", "-avd", name, "-no-audio"]);
            command
        };
        command.stdin(Stdio::null()).spawn().unwrap()
    }

    fn files(place: &Place) -> Vec<String> {
        let mut files: Vec<String> = fs::read_dir(&place.home)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        files
    }

    #[test]
    fn a_phone_of_a_run_that_ended_is_removed_and_no_other_is() {
        let place = place("sweep");
        let (over, mark) = place.claim().unwrap();
        let (going_on, _held) = place.claim().unwrap();
        assert_ne!(over, going_on);
        let mut ended = make(&place, &over);
        let mut running = make(&place, &going_on);
        // Not a throwaway phone, whatever lies beside it.
        fs::create_dir_all(place.folder("Pixel_A")).unwrap();
        fs::write(place.mark("Pixel_A"), "").unwrap();
        // The lock goes when its run ends, also when that is killed.
        drop(mark);

        // A program that another test is just starting can hold the lock a moment
        // longer.
        let began = Instant::now();
        let mut swept = place.sweep();
        while swept.is_empty() && began.elapsed() < Duration::from_secs(10) {
            sleep(Duration::from_millis(50));
            swept = place.sweep();
        }
        assert_eq!(swept, [Ok(over.clone())]);
        assert!(ended.try_wait().unwrap().is_some(), "its program ended");
        assert!(running.try_wait().unwrap().is_none(), "the other runs on");
        assert_eq!(
            files(&place),
            [
                "Pixel_A.avd".to_string(),
                "Pixel_A.throwaway".into(),
                format!("{going_on}.avd"),
                format!("{going_on}.ini"),
                format!("{going_on}.throwaway"),
            ]
        );

        place.remove(&going_on).unwrap();
        assert!(running.try_wait().unwrap().is_some());
        assert_eq!(files(&place), ["Pixel_A.avd", "Pixel_A.throwaway"]);
        assert!(place.clean_after("Pixel_A").is_err());
        assert!(place.folder("Pixel_A").exists());
        fs::remove_dir_all(&place.home).unwrap();
    }
}
