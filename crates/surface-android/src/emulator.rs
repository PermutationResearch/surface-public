//! The emulator program behind a phone, so a crashed one can be started again.
//!
//! The emulator keeps two things in the phone's folder: a lock, which a normal
//! close removes and a crash leaves behind, and the command it was started with.
//!
//! Per-instance network exit can be injected at start.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::adb::Adb;
use crate::throwaway;

#[derive(Clone, Debug)]
pub struct Emulator {
    pub name: String,
    port: u16,
    folder: PathBuf,
    /// What the emulator prints goes here, as it says why a start failed.
    output: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnPort {
    This,
    Another,
    Nobody,
}

impl Emulator {
    /// None for a real phone, or when the emulator's folder is on another computer.
    pub fn find(adb: &Adb, serial: &str, name: &str, output: Option<PathBuf>) -> Option<Self> {
        let port = serial.strip_prefix("emulator-")?.parse().ok()?;
        let out = adb
            .console(serial, "avd path", Duration::from_secs(5))
            .ok()?;
        let folder = local(out.lines().next()?.trim());
        folder.is_dir().then(|| Self {
            name: name.into(),
            port,
            folder,
            output,
        })
    }

    /// Whether it runs, or stopped without closing.
    pub fn is_locked(&self) -> bool {
        self.folder.join("hardware-qemu.ini.lock").exists()
    }

    /// Whether it was made for one run, and is removed after it.
    pub fn is_throwaway(&self) -> bool {
        throwaway::is_marked(&self.folder)
    }

    /// Start it as it was started before, on the same port so it keeps its id.
    /// `fresh` leaves its saved state out, as that of a frozen phone is frozen.
    /// `proxy` injects an HTTP proxy flag when present.
    pub fn start(&self, fresh: bool, proxy: Option<&str>) -> Result<Child, String> {
        let file = self.folder.join("emu-launch-params.txt");
        let text = fs::read_to_string(&file)
            .map_err(|err| format!("could not read how it was started: {err}"))?;
        let (program, mut args) =
            read_start(&text, self.port).ok_or("its start command could not be read")?;
        if fresh && !args.iter().any(|arg| arg == "-no-snapshot-load") {
            add(&mut args, ["-no-snapshot-load".into()]);
        }
        if let Some(proxy) = proxy.filter(|p| !p.is_empty()) {
            add(
                &mut args,
                ["-http-proxy".into(), proxy.to_string()],
            );
        }
        run(&local(&program), &args, self.output.as_deref())
    }

    /// The last thing it complained about.
    pub fn complaint(&self) -> Option<String> {
        last_complaint(self.output.as_ref()?)
    }

    /// Who answers on its port. A frozen one still does, and a crashed one does
    /// not, but another emulator can have taken its port.
    pub fn on_port(&self, adb: &Adb, serial: &str) -> OnPort {
        let Ok(out) = adb.console(serial, "avd name", Duration::from_secs(4)) else {
            return OnPort::Nobody;
        };
        let name = out.lines().next().unwrap_or("").trim();
        if name.is_empty() || name == "OK" || name == self.name {
            OnPort::This
        } else {
            OnPort::Another
        }
    }
}

/// Run the emulator so that it outlives Surface.
pub(crate) fn run(program: &Path, args: &[String], output: Option<&Path>) -> Result<Child, String> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    if let Some(folder) = program.parent().filter(|folder| folder.is_dir()) {
        command.current_dir(folder);
    }
    match output.map(open) {
        Some(Ok((out, err))) => command.stdout(out).stderr(err),
        _ => command.stdout(Stdio::null()).stderr(Stdio::null()),
    };
    detach(&mut command);
    command
        .spawn()
        .map_err(|err| format!("could not run {}: {err}", program.display()))
}

pub(crate) fn last_complaint(output: &Path) -> Option<String> {
    complaint(&String::from_utf8_lossy(&fs::read(output).ok()?))
}

fn open(path: &Path) -> std::io::Result<(File, File)> {
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    let file = File::create(path)?;
    Ok((file.try_clone()?, file))
}

/// Stopping Surface with Ctrl+C must not stop the phones it started.
pub(crate) fn detach(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    {
        const NEW_GROUP_WITHOUT_CONSOLE: u32 = 0x0800_0200;
        std::os::windows::process::CommandExt::creation_flags(command, NEW_GROUP_WITHOUT_CONSOLE);
    }
}

/// On Linux inside Windows the emulator is a Windows program, so its paths are too.
pub(crate) fn local(path: &str) -> PathBuf {
    let windows = path.as_bytes().get(1..3) == Some(b":\\");
    if windows && cfg!(unix) {
        let out = Command::new("wslpath").args(["-u", path]).output();
        if let Ok(out) = out {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout).trim().into();
            }
        }
    }
    path.into()
}

/// Everything after -qemu goes to another program, so this goes before it.
fn add<const N: usize>(args: &mut Vec<String>, more: [String; N]) {
    let end = args.iter().position(|arg| arg == "-qemu");
    let end = end.unwrap_or(args.len());
    args.splice(end..end, more);
}

/// The file holds a folder, the program, the number of words, then each word of
/// the command, the program's name first.
fn read_start(text: &str, port: u16) -> Option<(String, Vec<String>)> {
    let mut lines = text.lines().map(str::trim_end).skip(1);
    let program = lines.next().filter(|line| !line.is_empty())?;
    let count: usize = lines.next()?.parse().ok()?;
    let mut words = lines.take(count).skip(1);
    let mut args = Vec::new();
    while let Some(word) = words.next() {
        if matches!(word, "-port" | "-ports") {
            words.next();
        } else {
            args.push(word.to_string());
        }
    }
    add(&mut args, ["-port".into(), port.to_string()]);
    Some((program.into(), args))
}

fn complaint(text: &str) -> Option<String> {
    let line = text
        .lines()
        .rev()
        .find(|line| line.contains("ERROR") || line.contains("FATAL"))?;
    let said = line.rsplit_once('|').map_or(line, |(_, said)| said);
    Some(said.trim().chars().take(200).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_starts_as_before_on_its_own_port() {
        let text = "C:\\Sdk\\emulator\r\nC:\\Sdk\\emulator\\emulator.exe\r\n7\r\nemulator.exe\r\n-avd\r\nPixel_A\r\n-port\r\n5580\r\n-no-window\r\n-no-audio\r\n";
        let (program, args) = read_start(text, 5554).unwrap();
        assert_eq!(program, "C:\\Sdk\\emulator\\emulator.exe");
        assert_eq!(
            args,
            [
                "-avd",
                "Pixel_A",
                "-no-window",
                "-no-audio",
                "-port",
                "5554"
            ]
        );
        let deep = "a\nemulator\n6\nemulator\n-avd\nA\n-qemu\n-m\n2048\n";
        let (_, args) = read_start(deep, 5556).unwrap();
        assert_eq!(args, ["-avd", "A", "-port", "5556", "-qemu", "-m", "2048"]);
        assert!(read_start("", 5554).is_none());
        assert!(read_start("a\nb\nmany\n", 5554).is_none());
    }

    #[test]
    fn the_last_complaint_is_the_reason() {
        let text = "INFO         | Starting\nERROR        | Not enough disk space\nINFO | Bye\n";
        assert_eq!(complaint(text).as_deref(), Some("Not enough disk space"));
        assert_eq!(complaint("INFO | fine"), None);
    }
}
