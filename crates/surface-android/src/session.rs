//! Programs on the phone that stay open. Starting `adb` for every touch takes
//! several times as long as the touch, and starting `uiautomator` for every look
//! takes two seconds.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::adb::Adb;

/// Built from `helper/surface/Helper.java` by `helper/build.sh`.
const HELPER: &[u8] = include_bytes!("helper.dex");
/// A phone that cannot run the helper is not asked again for this long.
const REFUSED: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq)]
pub enum Fail {
    /// It could not be opened or used, so nothing was done.
    Unopened,
    /// No answer in time.
    Late,
    /// It ended before it answered. What was asked may have been done.
    Closed,
    /// No window is in front, as for a moment after a phone wakes.
    Nothing,
}

struct Session {
    child: Child,
    input: ChildStdin,
    lines: Receiver<String>,
}

impl Session {
    fn open(adb: &Adb, serial: &str) -> Result<Self, Fail> {
        let mut child = adb.open_shell(serial).map_err(|_| Fail::Unopened)?;
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let (found, lines) = mpsc::channel();
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            let mut line = Vec::new();
            while matches!(output.read_until(b'\n', &mut line), Ok(size) if size > 0) {
                let text = String::from_utf8_lossy(&line);
                if found
                    .send(text.trim_end_matches(['\r', '\n']).into())
                    .is_err()
                {
                    return;
                }
                line.clear();
            }
        });
        Ok(Self {
            child,
            input,
            lines,
        })
    }

    fn is_open(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn send(&mut self, text: &str) -> Result<(), Fail> {
        self.input
            .write_all(text.as_bytes())
            .and_then(|()| self.input.flush())
            .map_err(|_| Fail::Closed)
    }

    fn next(&self, until: Instant) -> Result<String, Fail> {
        self.lines
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .map_err(|err| match err {
                RecvTimeoutError::Timeout => Fail::Late,
                RecvTimeoutError::Disconnected => Fail::Closed,
            })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The phone's own shell, kept open.
#[derive(Default)]
pub struct Shell {
    session: Option<Session>,
    asked: u64,
}

impl Shell {
    /// Run one line. The inner error is the line's own.
    pub fn run(
        &mut self,
        adb: &Adb,
        serial: &str,
        line: &str,
        limit: Duration,
    ) -> Result<Result<String, String>, Fail> {
        if line.contains('\n') {
            return Err(Fail::Unopened);
        }
        let until = Instant::now() + limit;
        if !self.session.as_mut().is_some_and(Session::is_open) {
            self.session = Some(Session::open(adb, serial)?);
            // Nothing was asked yet, so this is always safe to try in another way.
            let _ = self.ask("true", until).map_err(|fail| match fail {
                Fail::Closed => Fail::Unopened,
                other => other,
            })?;
        }
        self.ask(line, until)
    }

    fn ask(&mut self, line: &str, until: Instant) -> Result<Result<String, String>, Fail> {
        self.asked += 1;
        let mark = format!("surface-{} ", self.asked);
        let answer = self.session.as_mut().map_or(Err(Fail::Unopened), |open| {
            open.send(&format!(
                "{{ {line}; }} </dev/null 2>&1; r=$?\necho; echo \"{mark}$r\"\n"
            ))?;
            let mut out = String::new();
            loop {
                let next = open.next(until)?;
                if let Some(code) = next.strip_prefix(&mark) {
                    // The line before the mark is only there to start a new one.
                    out.truncate(out.trim_end_matches('\n').len());
                    return Ok((code.trim() == "0", out));
                }
                out += &next;
                out.push('\n');
            }
        });
        match answer {
            Ok((true, out)) => Ok(Ok(out)),
            Ok((false, out)) => Ok(Err(out
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("the phone refused")
                .trim()
                .to_string())),
            Err(fail) => {
                self.session = None;
                Err(fail)
            }
        }
    }
}

/// Surface's own program on the phone, which reads the screen.
#[derive(Default)]
pub struct Reader {
    session: Option<Session>,
    refused: Option<Instant>,
}

impl Reader {
    /// Wait until the screen rests. False when the helper is not reading it now.
    pub fn rest(&mut self) -> bool {
        let Some(open) = self.session.as_mut() else {
            return false;
        };
        let until = Instant::now() + Duration::from_secs(2);
        match open.send("rest\n").and_then(|()| reply(open, until)) {
            Ok(text) => text.starts_with("ok"),
            Err(_) => {
                self.session = None;
                false
            }
        }
    }

    /// The screen as `uiautomator dump` writes it.
    pub fn tree(&mut self, adb: &Adb, serial: &str, limit: Duration) -> Result<String, Fail> {
        self.ask("tree\n", adb, serial, limit)
    }

    /// The apps on the home screen: see `apps::parse`.
    pub fn apps(&mut self, adb: &Adb, serial: &str, limit: Duration) -> Result<String, Fail> {
        self.ask("apps\n", adb, serial, limit)
    }

    /// Put text into the field with the focus, where its cursor is. The inner
    /// error says why the field did not take it. Never asked twice, as the text
    /// could then be in the field twice.
    pub fn insert(
        &mut self,
        adb: &Adb,
        serial: &str,
        text: &str,
        limit: Duration,
    ) -> Result<Result<(), String>, Fail> {
        let until = Instant::now() + limit;
        if !self.session.as_mut().is_some_and(Session::is_open) {
            self.session = None;
            self.session = Some(start(adb, serial, until).map_err(|fail| match fail {
                Fail::Late => Fail::Late,
                _ => Fail::Unopened,
            })?);
        }
        let answer = self.session.as_mut().map_or(Err(Fail::Unopened), |open| {
            open.send(&format!("type {}\n", base64(text.as_bytes())))?;
            reply(open, until)
        });
        match answer {
            Ok(text) if text.starts_with("ok") => Ok(Ok(())),
            Ok(text) => Ok(Err(text.trim_start_matches("error ").into())),
            Err(fail) => {
                self.session = None;
                Err(fail)
            }
        }
    }

    fn ask(
        &mut self,
        line: &str,
        adb: &Adb,
        serial: &str,
        limit: Duration,
    ) -> Result<String, Fail> {
        if self.refused.is_some_and(|at| at.elapsed() < REFUSED) {
            return Err(Fail::Unopened);
        }
        let until = Instant::now() + limit;
        // Once more if it ended, as reading twice does no harm.
        for _ in 0..2 {
            if !self.session.as_mut().is_some_and(Session::is_open) {
                self.session = None;
                match start(adb, serial, until) {
                    Ok(session) => self.session = Some(session),
                    Err(Fail::Late) => return Err(Fail::Late),
                    Err(_) => break,
                }
            }
            let answer = self.session.as_mut().map_or(Err(Fail::Closed), |open| {
                open.send(line)?;
                reply(open, until)
            });
            match answer {
                Ok(text) => {
                    return match text.split_once(' ') {
                        Some(("ok", found)) => Ok(found.into()),
                        None if text == "none" => Err(Fail::Nothing),
                        _ => Err(Fail::Unopened),
                    }
                }
                Err(fail) => {
                    self.session = None;
                    if fail == Fail::Late {
                        return Err(fail);
                    }
                }
            }
        }
        self.refused = Some(Instant::now());
        Err(Fail::Unopened)
    }
}

/// Put the helper on the phone, unless this very one is there, and start it.
fn start(adb: &Adb, serial: &str, until: Instant) -> Result<Session, Fail> {
    let mut hasher = DefaultHasher::new();
    HELPER.hash(&mut hasher);
    let dir = "/data/local/tmp/surface-helper";
    let file = format!("{dir}-{:016x}.dex", hasher.finish());
    let mut session = Session::open(adb, serial)?;
    session.send(&format!(
        "[ -s {file} ] || {{ rm -f {dir}-*; echo {} | base64 -d > {dir}-new && chmod 444 {dir}-new && mv {dir}-new {file}; }}\n",
        base64(HELPER)
    ))?;
    session.send(&format!(
        "CLASSPATH={file} exec app_process /system/bin surface.Helper 2>/dev/null\n"
    ))?;
    reply(&mut session, until)?;
    Ok(session)
}

fn reply(session: &mut Session, until: Instant) -> Result<String, Fail> {
    loop {
        if let Some(text) = session.next(until)?.strip_prefix("surface ") {
            return Ok(text.into());
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in bytes.chunks(3) {
        let get = |index: usize| u32::from(part.get(index).copied().unwrap_or(0));
        let bits = get(0) << 16 | get(1) << 8 | get(2);
        for place in 0..4 {
            out.push(if place > part.len() {
                '='
            } else {
                LETTERS[(bits >> (18 - 6 * place) & 63) as usize] as char
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_become_base64() {
        for (text, code) in [("", ""), ("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj")] {
            assert_eq!(base64(text.as_bytes()), code);
        }
        assert_eq!(base64(&[255, 239, 190]), "/+++");
    }

    /// An `adb` whose phone is this computer's own shell.
    #[cfg(unix)]
    fn local(name: &str, script: &str) -> (std::path::PathBuf, Adb) {
        let dir = std::env::temp_dir().join(format!("surface-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("adb");
        // A shell writes it: a file this program has open cannot be run.
        let made = std::process::Command::new("sh")
            .args([
                "-c",
                r#"printf '#!/bin/sh\necho x >> "%s.starts"\n%s\n' "$0" "$1" > "$0" && chmod +x "$0""#,
            ])
            .arg(&file)
            .arg(script)
            .status()
            .unwrap();
        assert!(made.success());
        let adb = Adb::new(file.to_string_lossy());
        (dir, adb)
    }

    #[cfg(unix)]
    #[test]
    fn one_shell_answers_many_lines() {
        let (dir, adb) = local("session", "exec sh");
        let mut shell = Shell::default();
        let mut run = |line: &str| shell.run(&adb, "p", line, Duration::from_secs(5));
        assert_eq!(run("echo one; echo two"), Ok(Ok("one\ntwo".into())));
        assert_eq!(run("printf 'no end'"), Ok(Ok("no end".into())));
        assert_eq!(
            run("cat"),
            Ok(Ok(String::new())),
            "it has no input to wait for"
        );
        assert_eq!(
            run("echo no such app >&2; false"),
            Ok(Err("no such app".into()))
        );
        assert_eq!(run("echo 'surface-1 0'"), Ok(Ok("surface-1 0".into())));
        assert_eq!(run("a\nb"), Err(Fail::Unopened));
        let starts = std::fs::read_to_string(dir.join("adb.starts")).unwrap();
        assert_eq!(starts.lines().count(), 1, "adb was started once");

        assert_eq!(run("exit 3"), Err(Fail::Closed), "it may have been done");
        assert_eq!(run("echo back"), Ok(Ok("back".into())), "a new one opens");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_that_says_nothing_is_late_and_one_that_ends_was_never_open() {
        let (dir, adb) = local("late", "exec sleep 5");
        let late = Shell::default().run(&adb, "p", "true", Duration::from_millis(200));
        assert_eq!(late, Err(Fail::Late));
        std::fs::remove_dir_all(&dir).unwrap();
        let (dir, adb) = local("ends", "exit 1");
        let ends = Shell::default().run(&adb, "p", "true", Duration::from_secs(5));
        assert_eq!(ends, Err(Fail::Unopened));
        std::fs::remove_dir_all(&dir).unwrap();
        let none = Shell::default().run(&Adb::new("no-such-adb"), "p", "true", REFUSED);
        assert_eq!(none, Err(Fail::Unopened));
    }

    #[cfg(unix)]
    #[test]
    fn a_phone_without_the_helper_is_not_asked_each_time() {
        let (dir, adb) = local("helper", "exit 1");
        let mut reader = Reader::default();
        for _ in 0..3 {
            let tree = reader.tree(&adb, "p", Duration::from_secs(5));
            assert_eq!(tree, Err(Fail::Unopened));
        }
        let starts = std::fs::read_to_string(dir.join("adb.starts")).unwrap();
        assert_eq!(starts.lines().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
