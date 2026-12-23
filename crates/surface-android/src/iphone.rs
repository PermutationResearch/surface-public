//! One installed iPhone, a virtual machine that Surface may start and stop. It
//! keeps running when Surface closes. Nothing here installs or changes one.
//!
//! What Surface relies on of the vphone 3.1.1 program that runs it: `--config`,
//! `--headless`, and the socket it answers on, see `vphone`.

use crate::ios::IosDevice;
use crate::{lock, vphone::VPhone};
use serde_json::{json, Value};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

const HOST: &str = "vphone-hv";
const SOCKET: &str = "vphone.sock";

pub struct IPhone {
    pub name: String,
    vm: PathBuf,
    /// Holds the machine's logs, and `library` with the machine itself.
    home: PathBuf,
    /// The Contents folder of the bundle with the program that runs it.
    host: PathBuf,
    /// Known while the Surface that started it runs, which has to notice its end.
    child: Mutex<Option<Child>>,
}

impl IPhone {
    /// The one that `SURFACE_IOS_HOME` and `SURFACE_IOS_MACHINE` name.
    pub fn chosen() -> Result<Self, String> {
        let home = folder("SURFACE_IOS_HOME")
            .unwrap_or_else(|| "/Volumes/SurfaceIOS/surface-vphone".into());
        let name = env::var("SURFACE_IOS_MACHINE").unwrap_or_else(|_| "Surface16".into());
        let bundle = bundle(&home)?;
        let phone = Self::new(&home, &name, &bundle)?;
        match folder("SURFACE_IOS_VM_SOCKET") {
            Some(socket) if resolve(&socket) != phone.socket() => Err(
                "SURFACE_IOS_VM_SOCKET belongs to another iPhone than SURFACE_IOS_MACHINE".into(),
            ),
            _ => Ok(phone),
        }
    }

    pub fn new(home: &Path, name: &str, bundle: &Path) -> Result<Self, String> {
        let plain = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
        if name.is_empty() || name.starts_with('.') || !name.chars().all(plain) {
            return Err("Invalid iPhone machine name".into());
        }
        let home = resolve(home);
        Ok(Self {
            name: name.into(),
            vm: resolve(&home.join("library").join(name)),
            home,
            host: bundle.join("Contents"),
            child: Mutex::default(),
        })
    }

    pub fn socket(&self) -> PathBuf {
        self.vm.join(SOCKET)
    }

    fn log(&self, kind: &str) -> PathBuf {
        self.home.join(format!("{}.{kind}", self.name))
    }

    fn program(&self) -> PathBuf {
        self.host.join("MacOS").join(HOST)
    }

    fn pid_file(&self) -> PathBuf {
        self.vm.join(".surface-host.pid")
    }

    /// The program that Surface started for this iPhone, if it still runs.
    fn process(&self) -> Option<i32> {
        let mut child = lock(&self.child);
        if child
            .as_mut()
            .is_some_and(|c| !matches!(c.try_wait(), Ok(None)))
        {
            *child = None;
        }
        let pid = fs::read_to_string(self.pid_file()).ok()?;
        let pid = pid.trim().parse::<i32>().ok().filter(|pid| *pid > 1)?;
        if child.as_ref().is_some_and(|c| c.id() as i32 == pid) {
            return Some(pid);
        }
        // After a restart the number can belong to any other program.
        let name = Command::new("/bin/ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output()
            .ok()?;
        let name = String::from_utf8_lossy(&name.stdout).trim().to_owned();
        (Path::new(&name).file_name()? == HOST).then_some(pid)
    }

    pub(crate) fn is_off(&self) -> bool {
        self.process().is_none() && !running(&self.socket())
    }

    /// `state` is missing, incomplete, no-host, offline, starting or connecting,
    /// or the step an installation is at.
    pub fn status(&self) -> Result<Value, String> {
        let mut out = json!({"name": self.name, "state": "missing", "engine": HOST});
        let config = self.vm.join("config.plist");
        if !config.is_file() || !self.vm.join("Disk.img").is_file() {
            return Ok(out);
        }
        let config =
            plist::Value::from_file(&config).map_err(|err| format!("config.plist: {err}"))?;
        let memory = config
            .as_dictionary()
            .and_then(|config| config.get("memorySize"));
        let memory = memory.and_then(plist::Value::as_unsigned_integer);
        out["memory_mb"] = json!(memory.ok_or("config.plist has no memorySize")? >> 20);
        if let Ok(info) = fs::read(self.vm.join("restore-info.json")) {
            let info: Value =
                serde_json::from_slice(&info).map_err(|err| format!("restore-info.json: {err}"))?;
            out["version"] = info["ios"]["version"].clone();
        }
        let (state, problem) = self.state();
        out["state"] = state.into();
        if let Some(problem) = problem {
            out["problem"] = problem.into();
        }
        Ok(out)
    }

    fn state(&self) -> (&'static str, Option<&'static str>) {
        let log = tail(&self.log("log"), 16384);
        let step = step(&log);
        if running(&self.socket()) {
            return ("connecting", None);
        }
        if self.process().is_some() {
            return ("starting", None);
        }
        if let Some(step @ ("install" | "restore" | "patch" | "cloud")) = step {
            if self.setting_up() {
                return (step, None);
            }
            let problem =
                "Setup was interrupted. After a completed restore, run scripts/ios-vm.sh resume.";
            return ("incomplete", Some(problem));
        }
        let last = log.rsplit("===").next().unwrap_or_default();
        if !self.vm.join("hv-fw/boot-manifest-hash.txt").is_file()
            || (step == Some("failed") && last.contains("installation failed"))
        {
            let install = tail(&self.log("install.log"), 8192);
            let last = install
                .rsplit("[*] Patch preset:")
                .next()
                .unwrap_or_default();
            let problem = "Guest disk mount failed. The iOS restore is still saved.";
            return (
                "incomplete",
                last.contains("failed to mount").then_some(problem),
            );
        }
        let runs = |file: fs::Metadata| file.is_file() && file.permissions().mode() & 0o111 != 0;
        if !self.program().metadata().is_ok_and(runs) {
            return ("no-host", None);
        }
        let problem = "Previous host exited. Check the boot log before retrying.";
        ("offline", self.pid_file().exists().then_some(problem))
    }

    /// `scripts/ios-vm.sh` holds this lock, which the system drops however it ends.
    fn setting_up(&self) -> bool {
        match File::open(self.log("setup.lock")) {
            Ok(file) => file.try_lock_shared().is_err(),
            Err(err) => err.kind() != ErrorKind::NotFound,
        }
    }

    /// Starts it, or says that it is on already. Its screen shows some time later.
    pub fn start(&self) -> Result<Value, String> {
        if !self.vm.is_dir() {
            return Err(format!("There is no saved iPhone at {}", self.vm.display()));
        }
        // Two starts at once must not open its disk twice.
        let turn = append(&self.vm.join(".surface-start.lock"))?;
        turn.lock().map_err(|err| err.to_string())?;
        let mut out = self.status()?;
        match out["state"].as_str().unwrap_or_default() {
            "connecting" | "starting" => {
                out["reused"] = true.into();
                return Ok(out);
            }
            "offline" => {}
            state => {
                let why = out["problem"].as_str().map(str::to_owned);
                return Err(why.unwrap_or_else(|| format!("{} is not ready: {state}", self.name)));
            }
        }
        if !disk_users(&self.vm)?.is_empty() {
            return Err("Another program uses the iPhone's disk".into());
        }
        // Left by a program that crashed.
        if let Err(err) = fs::remove_file(self.socket()) {
            if err.kind() != ErrorKind::NotFound {
                return Err(format!("{}: {err}", self.socket().display()));
            }
        }
        let child = self.launch()?;
        let pid = child.id();
        *lock(&self.child) = Some(child);
        let noted = private().truncate(true).open(self.pid_file());
        noted
            .and_then(|mut file| write!(file, "{pid}"))
            .map_err(|err| {
                format!(
                    "{} runs as {pid}, which could not be noted: {err}",
                    self.name
                )
            })?;
        out["state"] = "starting".into();
        out["reused"] = false.into();
        out.as_object_mut().map(|out| out.remove("problem"));
        Ok(out)
    }

    fn launch(&self) -> Result<Child, String> {
        let mut log = append(&self.log("boot.log"))?;
        let now = Command::new("/bin/date").arg("+%Y-%m-%d %H:%M:%S").output();
        let now = now.map(|out| out.stdout).unwrap_or_default();
        let now = String::from_utf8_lossy(&now);
        writeln!(log, "\n=== Surface boot {} ===", now.trim()).map_err(|err| err.to_string())?;
        let mut command = Command::new(self.program());
        command
            .arg("--config")
            .arg(self.vm.join("config.plist"))
            .arg("--headless");
        let daemon = self.host.join("Resources/guest-resources/vphoned");
        if daemon.is_file() {
            command.arg("--vphoned-bin").arg(daemon);
        }
        command
            .current_dir(&self.vm)
            .env("VPHONE_ROOT", &self.home)
            .env("VPHONE_LIBRARY_ROOT", self.home.join("library"))
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|err| err.to_string())?)
            .stderr(log);
        // These calls are safe between fork and exec. It outlives the terminal,
        // and what it writes, such as the guest's memory, is for its owner only.
        unsafe {
            command.pre_exec(|| {
                libc::umask(0o077);
                libc::setsid();
                // A script in the background has it ignored, and `stop` needs it.
                libc::signal(libc::SIGINT, libc::SIG_DFL);
                Ok(())
            });
        }
        command
            .spawn()
            .map_err(|err| format!("{}: {err}", self.program().display()))
    }

    /// Asks it to shut down, which is never forced.
    pub fn stop(&self) -> Result<Value, String> {
        let users = disk_users(&self.vm)?;
        let pid = self.process().filter(|pid| {
            let ours = [format!("p{pid}"), format!("c{HOST}")];
            users.windows(2).any(|two| two == ours)
        });
        let pid = pid.ok_or("No iPhone that Surface started uses this disk")?;
        if unsafe { libc::kill(pid, libc::SIGINT) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        for _ in 0..60 {
            if self.process().is_none() && !listening(&self.socket()) {
                let _ = fs::remove_file(self.pid_file());
                return self.status();
            }
            sleep(Duration::from_millis(500));
        }
        Err("It has not shut down yet, and was not forced to".into())
    }

    /// Whether the iPhone itself answers: its version, a true picture and what
    /// is on its screen. Touches nothing, and tells no text from the screen.
    pub fn check(&self, limit: Duration) -> Result<Value, String> {
        let end = Instant::now() + limit;
        loop {
            let why = match self.look() {
                Ok(found) => return Ok(found),
                Err(why) => why,
            };
            if Instant::now() >= end {
                return Err(format!("{} does not answer: {why}", self.name));
            }
            sleep(Duration::from_secs(1));
        }
    }

    fn look(&self) -> Result<Value, String> {
        let phone = VPhone::connect(&self.socket())?;
        phone.screenshot()?;
        let layers = phone.layers()?.all.len();
        if layers == 0 {
            return Err("nothing is on its screen".into());
        }
        let (width, height, _) = phone.size()?;
        Ok(json!({
            "name": self.name, "ios": phone.version(), "width": width as u32, "height": height as u32,
            "layers": layers, "state": "verified",
        }))
    }
}

fn folder(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(Into::into)
}

/// The same path without links, also when its last part does not exist.
fn resolve(path: &Path) -> PathBuf {
    let whole = path.canonicalize().ok();
    whole
        .or_else(|| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?)))
        .unwrap_or_else(|| path.into())
}

/// The bundle with the program that runs the iPhone.
fn bundle(home: &Path) -> Result<PathBuf, String> {
    if let Some(chosen) = folder("SURFACE_IOS_BUNDLE") {
        return Ok(chosen);
    }
    match env::var("SURFACE_IOS_HOST").as_deref() {
        Ok("source") => {
            let mut source = home.join("source");
            if !source.is_dir() {
                source = "/Volumes/SurfaceAndroid/surface-vphone/source".into();
            }
            Ok(source.join(".build/XcodeBundle/Build/Products/Debug/VPhone.bundle"))
        }
        Ok("release") | Err(_) => {
            let user = folder("HOME").unwrap_or_default();
            let installed =
                user.join("Library/Application Support/Surface/vphone-3.1.1/VPhone.bundle");
            let local = home.join("runtime/VPhone.bundle");
            Ok(if installed.is_dir() { installed } else { local })
        }
        Ok(_) => Err("SURFACE_IOS_HOST is source or release".into()),
    }
}

fn private() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create(true).mode(0o600);
    options
}

fn append(path: &Path) -> Result<File, String> {
    let file = private().append(true).open(path);
    file.map_err(|err| format!("{}: {err}", path.display()))
}

/// The last bytes of a file, or nothing when there is none.
fn tail(path: &Path, most: u64) -> String {
    let read = || {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(most);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(most).read_to_end(&mut bytes)?;
        std::io::Result::Ok(bytes)
    };
    String::from_utf8_lossy(&read().unwrap_or_default()).into_owned()
}

/// The step an installation was at when it last wrote to its log, if any.
fn step(log: &str) -> Option<&'static str> {
    for line in log.lines().rev() {
        if line.contains("CFW VM created") || line.contains("vphoned ping succeeded") {
            return None;
        }
        if ["Error:", "[-]", "[!] Error"]
            .iter()
            .any(|start| line.starts_with(start))
        {
            return Some("failed");
        }
        if line.contains("Restoring cloudOS") {
            return Some("cloud");
        }
        if line.starts_with("===") {
            let line = line.to_lowercase();
            let steps = [
                ("boot", "boot"),
                ("cfw", "install"),
                ("restore", "restore"),
                ("patch", "patch"),
            ];
            return steps
                .iter()
                .find(|(word, _)| line.contains(word))
                .map(|(_, step)| *step);
        }
    }
    None
}

/// Whether a program answers. The socket's file outlives one that crashed.
fn listening(socket: &Path) -> bool {
    for _ in 0..3 {
        match UnixStream::connect(socket) {
            Ok(_) => return true,
            Err(err) if err.kind() == ErrorKind::NotFound => return false,
            // On macOS a program with a full queue refuses as well.
            Err(err) if err.kind() == ErrorKind::ConnectionRefused => {
                sleep(Duration::from_millis(100));
            }
            Err(_) => return is_socket(socket),
        }
    }
    false
}

fn is_socket(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|file| file.file_type().is_socket())
}

/// One that refuses is only taken for dead when nothing uses its disk.
pub(crate) fn running(socket: &Path) -> bool {
    let vm = socket.parent().unwrap_or(socket);
    is_socket(socket)
        && (listening(socket) || disk_users(vm).map_or(true, |users| !users.is_empty()))
}

/// The programs that have its disk open, as `lsof` writes them: a line with p
/// and the number, then one with c and the name.
fn disk_users(vm: &Path) -> Result<Vec<String>, String> {
    let out = Command::new("/usr/sbin/lsof")
        .args(["-nP", "-Fpc"])
        .arg(vm.join("Disk.img"))
        .output();
    let out = out.map_err(|err| format!("lsof: {err}"))?;
    // It ends with 1 both when nobody has it open and when it could not look.
    if out.status.success() || (out.status.code() == Some(1) && out.stderr.is_empty()) {
        let users = String::from_utf8_lossy(&out.stdout);
        return Ok(users.lines().map(str::to_owned).collect());
    }
    Err("Could not find out who uses the iPhone's disk".into())
}
