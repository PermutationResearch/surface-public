//! Running `adb`, the Android Debug Bridge.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const PORTS: &str = "ADB_LOCAL_TRANSPORT_MAX_PORT";

#[derive(Clone, Debug)]
pub struct Adb {
    program: String,
}

impl Adb {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
        }
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    fn command(&self, serial: &str) -> Command {
        let mut command = Command::new(&self.program);
        // The server that adb starts looks for emulators on this many ports, by
        // default those of 16. An emulator uses two, up to 5683.
        if std::env::var_os(PORTS).is_none() {
            command.env(PORTS, "5683");
        }
        if !serial.is_empty() {
            command.args(["-s", serial]);
        }
        // `adb shell` reads the input it is given, so it gets none.
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Run to the end and return what it printed. Stops it after `limit`.
    fn finish(&self, mut command: Command, limit: Duration) -> Result<Vec<u8>, String> {
        let mut child = command
            .spawn()
            .map_err(|err| format!("could not run {}: {err}", self.program))?;
        let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let (done, finished) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = out.read_to_end(&mut bytes);
            let _ = done.send(bytes);
        });
        let problem = thread::spawn(move || {
            let mut text = String::new();
            let _ = err.read_to_string(&mut text);
            text
        });
        let Ok(bytes) = finished.recv_timeout(limit) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "the phone did not answer within {} s",
                limit.as_secs()
            ));
        };
        let status = child.wait().map_err(|err| err.to_string())?;
        if status.success() {
            return Ok(bytes);
        }
        let text = problem.join().unwrap_or_default();
        let text = if text.trim().is_empty() {
            String::from_utf8_lossy(&bytes).into_owned()
        } else {
            text
        };
        Err(text
            .trim()
            .lines()
            .next()
            .unwrap_or("adb failed")
            .to_string())
    }

    /// Serials of the phones that are ready to use, and of those that are not yet.
    pub fn serials(&self) -> Result<(Vec<String>, Vec<String>), String> {
        let mut command = self.command("");
        command.arg("devices");
        let out = self.finish(command, Duration::from_secs(15))?;
        Ok(parse_devices(&String::from_utf8_lossy(&out)))
    }

    /// Run the program itself with these arguments.
    pub fn run(&self, args: &[&str], limit: Duration) -> Result<String, String> {
        let mut command = self.command("");
        command.args(args);
        self.finish(command, limit)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    /// Reach a phone by its network address, which is then its serial.
    pub fn connect(&self, address: &str) -> Result<(), String> {
        let mut command = self.command("");
        command.args(["connect", address]);
        let said = self.finish(command, Duration::from_secs(30))?;
        // It says so when it fails, and still ends well.
        let said = String::from_utf8_lossy(&said);
        match said.contains("connected to") {
            true => Ok(()),
            false => Err(said.trim().to_owned()),
        }
    }

    pub fn disconnect(&self, address: &str) -> Result<(), String> {
        let mut command = self.command("");
        command.args(["disconnect", address]);
        self.finish(command, Duration::from_secs(10)).map(|_| ())
    }

    /// Run a command line in the phone's own shell.
    pub fn shell(&self, serial: &str, line: &str, limit: Duration) -> Result<String, String> {
        let mut command = self.command(serial);
        command.args(["shell", line]);
        self.finish(command, limit)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    /// Inject plain text as if typed. Used for credential entry and form fill.
    pub fn input_text(&self, serial: &str, text: &str, limit: Duration) -> Result<(), String> {
        let quoted = quote(text);
        self.shell(serial, &format!("input text {quoted}"), limit)
            .map(|_| ())
    }

    /// Put an app on the phone, or a new version over the one it has.
    pub fn install(&self, serial: &str, file: &Path, limit: Duration) -> Result<(), String> {
        let mut command = self.command(serial);
        // A build straight from Android Studio is marked as a test, which needs -t.
        command.args(["install", "-r", "-t"]).arg(file);
        self.finish(command, limit).map(|_| ())
    }

    /// Copy a file of this computer to the phone.
    pub fn push(
        &self,
        serial: &str,
        file: &Path,
        there: &str,
        limit: Duration,
    ) -> Result<(), String> {
        let mut command = self.command(serial);
        command.arg("push").arg(file).arg(there);
        self.finish(command, limit).map(|_| ())
    }

    /// Ask the emulator itself, rather than the phone in it.
    pub fn console(&self, serial: &str, line: &str, limit: Duration) -> Result<String, String> {
        let mut command = self.command(serial);
        command.arg("emu").args(line.split(' '));
        self.finish(command, limit)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    /// Like `shell`, for commands that print bytes such as a picture.
    pub fn bytes(&self, serial: &str, line: &str, limit: Duration) -> Result<Vec<u8>, String> {
        let mut command = self.command(serial);
        command.args(["exec-out", line]);
        self.finish(command, limit)
    }

    /// Open the phone's shell to send it lines.
    pub fn open_shell(&self, serial: &str) -> Result<Child, String> {
        let mut command = self.command(serial);
        command
            .arg("shell")
            .stdin(Stdio::piped())
            .stderr(Stdio::null());
        command
            .spawn()
            .map_err(|err| format!("could not run {}: {err}", self.program))
    }

    /// Start a command whose output is read while it runs.
    pub fn stream(&self, serial: &str, line: &str) -> Result<Child, String> {
        let mut command = self.command(serial);
        command.args(["exec-out", line]).stderr(Stdio::null());
        command
            .spawn()
            .map_err(|err| format!("could not run {}: {err}", self.program))
    }
}

fn parse_devices(out: &str) -> (Vec<String>, Vec<String>) {
    let (ready, waiting): (Vec<_>, Vec<_>) = out
        .lines()
        .filter_map(|line| line.trim_end().split_once('\t'))
        .partition(|(_, state)| *state == "device");
    let names = |list: Vec<(&str, &str)>| list.into_iter().map(|(name, _)| name.into()).collect();
    (names(ready), names(waiting))
}

/// Quote text so the phone's shell takes it as one plain word.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ready_phones_are_listed() {
        let out = "List of devices attached\r\nemulator-5554\tdevice\r\nR5CT\tunauthorized\r\nemulator-5556\toffline\r\n\r\n";
        let (ready, waiting) = parse_devices(out);
        assert_eq!(ready, ["emulator-5554"]);
        assert_eq!(waiting, ["R5CT", "emulator-5556"]);
    }

    #[test]
    fn quoted_text_cannot_leave_its_quotes() {
        assert_eq!(quote("it's; reboot $(id)"), r"'it'\''s; reboot $(id)'");
    }

    #[test]
    fn a_missing_adb_is_an_error_that_names_it() {
        let err = Adb::new("no-such-adb").serials().unwrap_err();
        assert!(err.contains("no-such-adb"), "{err}");
    }
}
