//! Speech to text on this Mac. The sound goes to a small program made from
//! voice.swift, which uses the speech model of macOS, and is deleted after.
use crate::store::Refused;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Empty where it could not be made.
const PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/voice"));

pub struct Voice {
    program: PathBuf,
    folder: PathBuf,
    language: String,
}

/// A file that is gone when this is.
struct Brief(PathBuf);

impl Drop for Brief {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn random_name(start: &str) -> Result<String, Refused> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes)?;
    Ok(format!("{start}-{:016x}", u64::from_le_bytes(bytes)))
}

impl Voice {
    /// None when this was built without speech.
    pub fn new(folder: &Path, language: &str) -> Result<Option<Voice>, Refused> {
        if PROGRAM.is_empty() {
            return Ok(None);
        }
        let program = folder.join("voice");
        if fs::read(&program).ok().as_deref() != Some(PROGRAM) {
            // Put in place whole: another one may be running from there.
            let new = Brief(folder.join(random_name("voice")?));
            fs::write(&new.0, PROGRAM)?;
            #[cfg(unix)]
            fs::set_permissions(&new.0, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
            fs::rename(&new.0, &program)?;
        }
        Ok(Some(Voice {
            program,
            folder: folder.into(),
            language: language.into(),
        }))
    }

    fn run(&self, words: [&str; 2], most: Duration) -> Result<Output, Refused> {
        let mut child = Command::new(&self.program)
            .args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let until = Instant::now() + most;
        // It writes a few lines at the end, which a pipe holds until then.
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() > until {
                child.kill()?;
                child.wait()?;
                return Err(Refused {
                    status: None,
                    message: "the speech took too long".into(),
                });
            }
            thread::sleep(Duration::from_millis(10));
        };
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        child
            .stdout
            .take()
            .map(|mut out| out.read_to_end(&mut stdout))
            .transpose()?;
        child
            .stderr
            .take()
            .map(|mut err| err.read_to_end(&mut stderr))
            .transpose()?;
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }

    fn said(done: Output) -> Result<String, Refused> {
        let why = String::from_utf8_lossy(&done.stderr).trim().to_owned();
        match done.status.code() {
            Some(0) => Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned()),
            // No such language here, or a macOS that is too old.
            Some(2 | 3) => Err(Refused::new(501, why)),
            _ => Err(Refused {
                status: None,
                message: format!("speech: {why}"),
            }),
        }
    }

    /// macOS fetches the speech model of a language from Apple.
    pub fn get_language(&self) -> Result<(), Refused> {
        let hour = Duration::from_secs(3600);
        Self::said(self.run(["get", &self.language], hour)?).map(drop)
    }

    pub fn write_down(&self, sound: &[u8]) -> Result<String, Refused> {
        check(sound)?;
        let file = Brief(self.folder.join(random_name("said")? + ".wav"));
        fs::write(&file.0, sound)?;
        let name = file.0.to_string_lossy();
        Self::said(self.run([&name, &self.language], Duration::from_secs(60))?)
    }
}

pub fn check(sound: &[u8]) -> Result<(), Refused> {
    let is_wav = sound.len() >= 44 && sound.starts_with(b"RIFF") && &sound[8..12] == b"WAVE";
    is_wav
        .then_some(())
        .ok_or_else(|| Refused::new(400, "send the sound as a WAV file"))
}
