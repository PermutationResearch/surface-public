//! A Chrome of our own, without a window, a network or anyone's profile. It is
//! driven over a pipe, so no other program can reach it.
use crate::{package::ORIGIN, Fault, Package, Result};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::Child,
    sync::{mpsc, Arc, Mutex, MutexGuard},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const POLICY: &str = "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; \
style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; font-src 'self' data:; \
connect-src 'self' blob: data:; media-src 'self' blob: data:; worker-src 'none'; \
object-src 'none'; frame-src 'none'; base-uri 'self'; form-action 'self'";
const BRIDGE: &str = include_str!("../../../surface_app/bridge.js");
const ANSWER: Duration = Duration::from_secs(12);
/// The first answer comes when Chrome has started, which is slow on a busy computer.
const STARTED: Duration = Duration::from_secs(40);
const CLOSING: Duration = Duration::from_secs(3);

type Log = Arc<Mutex<VecDeque<String>>>;
type Pipe = Arc<Mutex<Option<File>>>;

fn hold<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Browser {
    child: Child,
    writer: Pipe,
    answers: mpsc::Receiver<Value>,
    reader: Option<JoinHandle<()>>,
    /// Which page the calls are for, once there is one.
    page: Option<String>,
    serial: u64,
    log: Log,
    profile: PathBuf,
}

impl Browser {
    pub fn start(package: Arc<Package>) -> Result<Self> {
        let profile = start::profile()?;
        let started = start::chrome(&profile);
        let (child, writer, events) = started.inspect_err(|_| {
            let _ = fs::remove_dir_all(&profile);
        })?;
        let writer: Pipe = Arc::new(Mutex::new(Some(writer)));
        let log = Log::default();
        let (tell, answers) = mpsc::channel();
        let listener = Listener {
            package,
            writer: Arc::clone(&writer),
            log: Arc::clone(&log),
            tell,
        };
        Ok(Self {
            child,
            writer,
            answers,
            reader: Some(thread::spawn(move || listener.run(events))),
            page: None,
            serial: 0,
            log,
            profile,
        })
    }

    pub fn open(&mut self, package: &Package, width: u32, height: u32) -> Result<()> {
        let targets = self.call("Target.getTargets", json!({}))?;
        let page = targets["targetInfos"]
            .as_array()
            .and_then(|all| all.iter().find(|target| target["type"] == "page"))
            .cloned();
        let page = match page {
            Some(page) => page,
            None => self.call("Target.createTarget", json!({"url": "about:blank"}))?,
        };
        self.call("Browser.setDownloadBehavior", json!({"behavior": "deny"}))?;
        let to = json!({"targetId": page["targetId"], "flatten": true});
        let attached = self.call("Target.attachToTarget", to)?;
        self.page = attached["sessionId"].as_str().map(str::to_owned);
        let size =
            json!({"width": width, "height": height, "mobile": true, "deviceScaleFactor": 1});
        let bridge = format!("({BRIDGE})({})", package.info);
        for (method, params) in [
            ("Page.enable", json!({})),
            ("Runtime.enable", json!({})),
            ("Emulation.setDeviceMetricsOverride", size),
            (
                "Emulation.setTouchEmulationEnabled",
                json!({"enabled": true}),
            ),
            ("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]})),
            (
                "Page.addScriptToEvaluateOnNewDocument",
                json!({"source": bridge}),
            ),
            (
                "Page.navigate",
                json!({"url": format!("{ORIGIN}/index.html")}),
            ),
        ] {
            self.call(method, params)?;
        }
        Ok(())
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.serial += 1;
        let mut ask = json!({"id": self.serial, "method": method, "params": params});
        if let Some(page) = &self.page {
            ask["sessionId"] = json!(page);
        }
        let gone = || Fault::browser("The app's browser has stopped");
        send(&self.writer, &ask).map_err(|_| gone())?;
        let until = Instant::now() + if self.serial == 1 { STARTED } else { ANSWER };
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let mut answer = self.answers.recv_timeout(left).map_err(|err| match err {
                mpsc::RecvTimeoutError::Timeout => Fault::browser("The app does not answer"),
                mpsc::RecvTimeoutError::Disconnected => gone(),
            })?;
            // An answer to a call that was given up comes late.
            if answer["id"] != self.serial {
                continue;
            }
            if let Some(error) = answer.get("error") {
                let why = error["message"].as_str().unwrap_or_default();
                return Err(Fault::action(format!("{method} failed: {why}")));
            }
            return Ok(answer["result"].take());
        }
    }

    pub fn evaluate(&mut self, code: &str) -> Result<Value> {
        let ask = json!({"expression": code, "returnByValue": true, "timeout": 2500});
        let mut out = self.call("Runtime.evaluate", ask)?;
        if out.get("exceptionDetails").is_some() {
            return Err(Fault::action("The app's page cannot be read now"));
        }
        Ok(out["result"]["value"].take())
    }

    pub fn screenshot(&mut self) -> Result<Vec<u8>> {
        let ask = json!({"format": "png", "optimizeForSpeed": true});
        let out = self.call("Page.captureScreenshot", ask)?;
        BASE64
            .decode(out["data"].as_str().unwrap_or_default())
            .map_err(|_| Fault::browser("The app's picture cannot be read"))
    }

    /// The last errors of the app's own code.
    pub fn errors(&self) -> Vec<String> {
        hold(&self.log).iter().cloned().collect()
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Chrome ends by itself when its pipe closes.
        hold(&self.writer).take();
        start::close(&mut self.child);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        // What the app saved goes with the folder, so one try is not enough.
        let until = Instant::now() + CLOSING;
        while fs::remove_dir_all(&self.profile).is_err()
            && self.profile.exists()
            && Instant::now() < until
        {
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn send(writer: &Pipe, message: &Value) -> std::io::Result<()> {
    let mut bytes = message.to_string().into_bytes();
    bytes.push(0);
    match hold(writer).as_mut() {
        Some(pipe) => pipe.write_all(&bytes),
        None => Err(std::io::ErrorKind::BrokenPipe.into()),
    }
}

/// Passes on Chrome's answers, and gives the page the files it asks for.
struct Listener {
    package: Arc<Package>,
    writer: Pipe,
    log: Log,
    tell: mpsc::Sender<Value>,
}

impl Listener {
    fn run(self, events: File) {
        let mut events = BufReader::with_capacity(1 << 16, events);
        let mut bytes = Vec::new();
        while events.read_until(0, &mut bytes).is_ok_and(|n| n > 0) {
            let message = serde_json::from_slice::<Value>(bytes.strip_suffix(&[0]).unwrap_or(&[]));
            bytes.clear();
            let Ok(message) = message else { break };
            if message["id"].as_u64().is_some_and(|id| id > 0) {
                let _ = self.tell.send(message);
            } else if message["method"] == "Fetch.requestPaused" {
                self.serve(&message);
            } else if message["method"] == "Page.javascriptDialogOpening" {
                self.dismiss(&message);
            } else if message["method"] == "Runtime.exceptionThrown" {
                let about = &message["params"]["exceptionDetails"];
                let text = about["exception"]["description"].as_str();
                self.note(text.or(about["text"].as_str()).unwrap_or_default());
            }
        }
    }

    /// The page stands still until its dialog is closed, and nobody sees one here.
    /// Nothing is agreed to but leaving the page, which is what was asked for.
    fn dismiss(&self, message: &Value) {
        let kind = message["params"]["type"].as_str().unwrap_or_default();
        let text = message["params"]["message"].as_str().unwrap_or_default();
        self.note(&format!("Closed the {kind} dialog: {text}"));
        let accept = matches!(kind, "alert" | "beforeunload");
        let reply = json!({"id": 0, "sessionId": message["sessionId"], "method": "Page.handleJavaScriptDialog", "params": {"accept": accept}});
        let _ = send(&self.writer, &reply);
    }

    fn note(&self, text: &str) {
        let mut log = hold(&self.log);
        log.push_back(text.chars().take(180).collect());
        if log.len() > 30 {
            log.pop_front();
        }
    }

    fn serve(&self, message: &Value) {
        let params = &message["params"];
        let request = &params["request"];
        let url = request["url"].as_str().unwrap_or_default();
        let asset = if request["method"] == "GET" {
            let page = params["resourceType"] == "Document";
            self.package.asset(url, page).unwrap_or_else(|fault| {
                self.note(&fault.detail);
                None
            })
        } else {
            None
        };
        let id = &params["requestId"];
        let (method, params) = if let Some((kind, data)) = asset {
            let header = |name: &str, value: &str| json!({"name": name, "value": value});
            let headers = [
                header("Content-Type", kind),
                header("Content-Security-Policy", POLICY),
                header(
                    "Permissions-Policy",
                    "camera=(), microphone=(), geolocation=(), usb=()",
                ),
            ];
            let answer = json!({"requestId": id, "responseCode": 200, "responseHeaders": headers, "body": BASE64.encode(data)});
            ("Fetch.fulfillRequest", answer)
        } else {
            let ours = url.strip_prefix(ORIGIN).is_some_and(|r| r.starts_with('/'));
            let why = if ours {
                "FileNotFound"
            } else {
                "BlockedByClient"
            };
            (
                "Fetch.failRequest",
                json!({"requestId": id, "errorReason": why}),
            )
        };
        // Answers to these have the number 0, which nobody waits for.
        let reply =
            json!({"id": 0, "sessionId": message["sessionId"], "method": method, "params": params});
        let _ = send(&self.writer, &reply);
    }
}

#[cfg(not(unix))]
mod start {
    use super::*;
    pub fn profile() -> Result<PathBuf> {
        Err(Fault::browser("Packaged web apps need macOS or Linux"))
    }
    pub fn chrome(_: &std::path::Path) -> Result<(Child, File, File)> {
        Err(Fault::browser("Packaged web apps need macOS or Linux"))
    }
    pub fn close(_: &mut Child) {}
}

#[cfg(unix)]
mod start {
    use super::*;
    use std::{
        env,
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd},
            unix::{
                fs::{DirBuilderExt, PermissionsExt},
                process::CommandExt,
            },
        },
        path::Path,
        process::{Command, Stdio},
    };

    const NAME: &str = "surface-webview-";

    /// A new folder for Chrome's files. Its name holds the number of this
    /// program, so that what a program left that was killed can be told apart.
    pub fn profile() -> Result<PathBuf> {
        let temp = env::temp_dir();
        for old in fs::read_dir(&temp).into_iter().flatten().flatten() {
            let name = old.file_name();
            let owner = name
                .to_str()
                .and_then(|name| name.strip_prefix(NAME)?.split_once('-'))
                .and_then(|(owner, _)| owner.parse::<i32>().ok());
            // SAFETY: signal 0 is never delivered, it only asks who is there.
            let gone = |owner| unsafe { libc::kill(owner, 0) } != 0 && errno() == libc::ESRCH;
            if owner.is_some_and(|owner| owner > 0 && gone(owner)) {
                let _ = fs::remove_dir_all(old.path());
            }
        }
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(Fault::browser)?;
        let random = u64::from_le_bytes(random);
        let folder = temp.join(format!("{NAME}{}-{random:016x}", std::process::id()));
        let made = fs::DirBuilder::new().mode(0o700).create(&folder);
        made.map_err(|err| Fault::browser(format!("No folder for the app's browser: {err}")))?;
        Ok(folder)
    }

    fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    fn program() -> Result<PathBuf> {
        let runs = |path: &Path| {
            path.metadata()
                .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
        };
        let found = |name: &str| {
            if name.contains('/') {
                return Some(PathBuf::from(name)).filter(|path| runs(path));
            }
            let folders = env::var_os("PATH")?;
            let mut paths = env::split_paths(&folders).map(|folder| folder.join(name));
            paths.find(|path| runs(path))
        };
        let missing =
            || Fault::browser("Install Chrome or Chromium, or set SURFACE_CHROME to its program");
        if let Some(chosen) = env::var("SURFACE_CHROME").ok().filter(|c| !c.is_empty()) {
            return found(&chosen).ok_or_else(missing);
        }
        [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "chromium",
            "chromium-browser",
            "google-chrome",
        ]
        .into_iter()
        .find_map(found)
        .ok_or_else(missing)
    }

    /// A pipe whose ends are out of the way of 3 and 4, where Chrome wants its own.
    fn pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
        let (read, write) = std::io::pipe()?;
        let away = |fd: i32| {
            // SAFETY: duplicates a descriptor that is open here into a new one.
            let new = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) };
            if new < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: `new` was just made and nobody else owns it.
            Ok(unsafe { OwnedFd::from_raw_fd(new) })
        };
        Ok((away(read.as_raw_fd())?, away(write.as_raw_fd())?))
    }

    pub fn chrome(profile: &Path) -> Result<(Child, File, File)> {
        let failed =
            |err: std::io::Error| Fault::browser(format!("The browser did not start: {err}"));
        let (orders, writer) = pipe().map_err(failed)?;
        let (events, replies) = pipe().map_err(failed)?;
        let mut command = Command::new(program()?);
        let mut folder = std::ffi::OsString::from("--user-data-dir=");
        folder.push(profile);
        command
            .arg(folder)
            .args([
                "--headless=new",
                "--remote-debugging-pipe",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-sync",
                "--disable-extensions",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-default-apps",
                "--disable-dev-shm-usage",
                "--disable-notifications",
                "--disable-breakpad",
                "--disable-features=MediaRouter,Translate",
                "--proxy-server=http://127.0.0.1:0",
                "--proxy-bypass-list=<-loopback>",
                "--host-resolver-rules=MAP * ~NOTFOUND",
                // Calls between browsers go around the proxy otherwise. Older ones
                // know only the second name.
                "--webrtc-ip-handling-policy=disable_non_proxied_udp",
                "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
                "--mute-audio",
                "about:blank",
            ])
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for name in [
            "PATH",
            "HOME",
            "TMPDIR",
            "LANG",
            "DISPLAY",
            "XDG_RUNTIME_DIR",
        ] {
            if let Some(value) = env::var_os(name) {
                command.env(name, value);
            }
        }
        let (from, to) = (orders.as_raw_fd(), replies.as_raw_fd());
        // SAFETY: only dup2 runs between fork and exec, which is allowed there.
        // Both descriptors are 10 or more, so neither call overwrites the other's.
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(from, 3) < 0 || libc::dup2(to, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        // A group of its own, so that its helpers can be ended with it.
        let child = command.process_group(0).spawn().map_err(failed)?;
        Ok((child, File::from(writer), File::from(events)))
    }

    /// Waits until Chrome has ended, or ends it. Then ends the helpers that
    /// outlive it, which could still write a file, and waits until they are gone.
    pub fn close(child: &mut Child) {
        let group = child.id() as i32;
        let wait = |more: &dyn Fn() -> bool| {
            let until = Instant::now() + CLOSING;
            while more() && Instant::now() < until {
                thread::sleep(Duration::from_millis(10));
            }
        };
        // SAFETY: all zeroes is a valid siginfo_t, and waitid only fills it in.
        // WNOWAIT leaves the child to be collected, so its number stays its own.
        // macOS also tells of a child that was only stopped, hence the code.
        wait(&|| unsafe {
            let mut about: libc::siginfo_t = std::mem::zeroed();
            let how = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            let ended = [libc::CLD_EXITED, libc::CLD_KILLED, libc::CLD_DUMPED];
            libc::waitid(libc::P_PID, child.id(), &mut about, how) == 0
                && !ended.contains(&about.si_code)
        });
        // SAFETY: the group is Chrome's own, and still has its number.
        unsafe { libc::killpg(group, libc::SIGKILL) };
        let _ = child.wait();
        // SAFETY: signal 0 is never delivered, it only asks who is there.
        wait(&|| unsafe { libc::killpg(group, 0) } == 0);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Command;

    /// The numbers of the programs that use this folder.
    fn using(folder: &str, kind: &str) -> Vec<i32> {
        let ps = Command::new("ps").args(["-axwwo", "pid,command"]).output();
        String::from_utf8_lossy(&ps.unwrap().stdout)
            .lines()
            .filter(|line| line.contains(folder) && line.contains(kind))
            .map(|line| line.split_whitespace().next().unwrap().parse().unwrap())
            .collect()
    }

    /// A Chrome that is too slow to close is ended, and so are its helpers, which
    /// it can then no longer end itself.
    #[test]
    fn no_helper_outlives_a_chrome_that_hangs() {
        let profile = start::profile().unwrap();
        let folder = profile.to_str().unwrap().to_owned();
        let (mut child, writer, events) = match start::chrome(&profile) {
            Err(fault)
                if fault.detail.starts_with("Install Chrome")
                    && std::env::var_os("CI").is_none() =>
            {
                eprintln!("SKIPPED: {fault}");
                return fs::remove_dir(profile).unwrap();
            }
            started => started.unwrap_or_else(|fault| panic!("{fault}")),
        };
        let until = Instant::now() + STARTED;
        let helper = loop {
            if let [helper, ..] = using(&folder, "network.mojom.NetworkService")[..] {
                break helper;
            }
            assert!(Instant::now() < until, "Chrome started no network helper");
            thread::sleep(Duration::from_millis(50));
        };
        for hangs in [child.id() as i32, helper] {
            // SAFETY: this is the Chrome that was started here, and its helper.
            assert_eq!(unsafe { libc::kill(hangs, libc::SIGSTOP) }, 0);
        }
        drop((writer, events));
        start::close(&mut child);
        let left = using(&folder, "");
        for helper in &left {
            // SAFETY: as above.
            unsafe { libc::kill(*helper, libc::SIGKILL) };
        }
        let _ = fs::remove_dir_all(profile);
        assert!(left.is_empty(), "still running: {left:?}");
    }
}
