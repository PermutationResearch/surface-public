//! iOS Simulators on this Mac, driven through a small UI-test runner that
//! Surface builds from `simulator/Runner.swift` with Xcode and starts inside the
//! simulator. The runner answers on 127.0.0.1 only, and only requests that carry
//! the secret it was started with. It gives the screen as
//! uiautomator-style XML, so `Layers` reads it as it reads Android's, and makes
//! touches, typing and keys through Apple's XCUITest.
//!
//! Only the simulators named in `SURFACE_IOS_SIMULATORS` are used: UDIDs
//! separated by commas, or `booted` for all that are running.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

const RUNNER: &str = include_str!("../simulator/Runner.swift");
const SERVER: &str = include_str!("../simulator/Server.swift");
const BUILD: &str = include_str!("../simulator/build.sh");
/// The first start installs the runner, which takes a while.
const RUNNER_START: Duration = Duration::from_secs(120);
const CALL: Duration = Duration::from_secs(30);

pub struct Simulator {
    pub udid: String,
    pub name: String,
    pub ios: String,
    runner: Mutex<Runner>,
}

/// Where a runner answers, and the secret that it answers to.
#[derive(Clone, Default)]
struct Door {
    port: u16,
    token: String,
}

#[derive(Default)]
struct Runner {
    door: Door,
    program: Option<Child>,
}

/// The booted simulators that `wanted` names, as (udid, name, iOS version).
pub fn booted(wanted: &str) -> Vec<(String, String, String)> {
    let wanted: Vec<&str> = wanted
        .split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect();
    if wanted.is_empty() || !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let Ok(out) = Command::new("xcrun")
        .args(["simctl", "list", "devices", "booted", "-j"])
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let Ok(list) = serde_json::from_slice::<Value>(&out.stdout) else {
        return Vec::new();
    };
    pick(&list, &wanted)
}

/// From `simctl list devices -j`, the booted simulators that `wanted` names.
fn pick(list: &Value, wanted: &[&str]) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for (runtime, devices) in list["devices"].as_object().into_iter().flatten() {
        // com.apple.CoreSimulator.SimRuntime.iOS-26-5
        let Some(version) = runtime
            .rsplit('.')
            .next()
            .and_then(|v| v.strip_prefix("iOS-"))
        else {
            continue;
        };
        for device in devices.as_array().into_iter().flatten() {
            let udid = device["udid"].as_str().unwrap_or_default();
            if device["state"] == "Booted" && (wanted.contains(&"booted") || wanted.contains(&udid))
            {
                let name = device["name"].as_str().unwrap_or("iOS Simulator");
                found.push((
                    udid.to_string(),
                    name.to_string(),
                    version.replace('-', "."),
                ));
            }
        }
    }
    found
}

impl Simulator {
    pub fn new(udid: String, name: String, ios: String) -> Self {
        Self {
            udid,
            name,
            ios,
            runner: Mutex::default(),
        }
    }

    /// The way to the runner, after starting it if it does not run.
    fn ensure(&self) -> Result<Door, String> {
        let mut runner = self
            .runner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let running = runner
            .program
            .as_mut()
            .is_some_and(|program| matches!(program.try_wait(), Ok(None)));
        if running {
            return Ok(runner.door.clone());
        }
        let folder = built()?;
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|free| free.local_addr())
            .map_err(|err| format!("no free port for the runner: {err}"))?
            .port();
        let plan = folder.join(format!("{}.xctestrun", self.udid));
        let door = Door {
            port,
            token: secret()?,
        };
        let template = std::fs::read_to_string(folder.join("SurfaceRunner.xctestrun"))
            .map_err(|err| err.to_string())?;
        private_file(&plan)?
            .write_all(plan_for(&template, &door)?.as_bytes())
            .map_err(|err| err.to_string())?;
        let log = private_file(&folder.join(format!("{}.log", self.udid)))?;
        let program = Command::new("xcrun")
            .args(["xcodebuild", "test-without-building", "-xctestrun"])
            .arg(&plan)
            .args([
                "-destination",
                &format!("id={}", self.udid),
                "-derivedDataPath",
            ])
            .arg(folder.join("derived"))
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|err| err.to_string())?)
            .stderr(log)
            .spawn()
            .map_err(|err| format!("could not start xcodebuild: {err}"))?;
        runner.door = door.clone();
        runner.program = Some(program);
        let began = Instant::now();
        while began.elapsed() < RUNNER_START {
            if call(&door, "/size", &json!({}), Duration::from_secs(3)).is_ok() {
                return Ok(door);
            }
            if let Some(program) = runner.program.as_mut() {
                if !matches!(program.try_wait(), Ok(None)) {
                    runner.program = None;
                    return Err(format!(
                        "the runner stopped while starting, see {}",
                        folder.join(format!("{}.log", self.udid)).display()
                    ));
                }
            }
            sleep(Duration::from_millis(500));
        }
        Err("the runner did not start in the simulator within 2 minutes".into())
    }

    fn ask(&self, path: &str, body: &Value) -> Result<Vec<u8>, String> {
        let door = self.ensure()?;
        call(&door, path, body, CALL)
    }

    fn act(&self, path: &str, body: Value) -> Result<(), String> {
        self.ask(path, &body).map(|_| ())
    }

    /// The apps running, which the runner checks to find the one in front.
    fn running(&self) -> Vec<String> {
        let out = Command::new("xcrun")
            .args(["simctl", "spawn", &self.udid, "launchctl", "list"])
            .stderr(Stdio::null())
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default();
        apps(&out)
    }

    /// Width and height in pixels, and pixels to a point.
    pub fn size(&self) -> Result<(f32, f32, f32), String> {
        let out: Value = serde_json::from_slice(&self.ask("/size", &json!({}))?)
            .map_err(|err| err.to_string())?;
        let number = |name: &str| out[name].as_f64().unwrap_or(0.0) as f32;
        let scale = number("scale").max(1.0);
        Ok((number("width") * scale, number("height") * scale, scale))
    }

    pub fn tree(&self) -> Result<String, String> {
        let xml = self.ask("/tree", &json!({"running": self.running()}))?;
        Ok(String::from_utf8_lossy(&xml).into_owned())
    }

    pub fn front(&self) -> Result<String, String> {
        let out: Value =
            serde_json::from_slice(&self.ask("/front", &json!({"running": self.running()}))?)
                .map_err(|err| err.to_string())?;
        Ok(out["app"].as_str().unwrap_or_default().to_string())
    }

    pub fn tap(&self, (x, y): (f32, f32)) -> Result<(), String> {
        self.act("/tap", json!({"x": x, "y": y}))
    }

    pub fn press(&self, (x, y): (f32, f32), ms: u64) -> Result<(), String> {
        self.act("/press", json!({"x": x, "y": y, "ms": ms}))
    }

    pub fn swipe(&self, from: (f32, f32), to: (f32, f32), ms: u64) -> Result<(), String> {
        self.act(
            "/swipe",
            json!({"x0": from.0, "y0": from.1, "x1": to.0, "y1": to.1, "ms": ms}),
        )
    }

    pub fn type_text(&self, text: &str) -> Result<(), String> {
        self.act("/type", json!({"text": text, "running": self.running()}))
    }

    pub fn delete(&self, count: usize) -> Result<(), String> {
        self.act(
            "/delete",
            json!({"count": count, "running": self.running()}),
        )
    }

    /// Empties the field that has the keyboard.
    pub fn clear(&self) -> Result<(), String> {
        self.act("/clear", json!({"running": self.running()}))
    }

    pub fn home(&self) -> Result<(), String> {
        self.act("/home", json!({}))
    }

    /// iOS has no back key: this touches the back button of the screen's title bar.
    pub fn back(&self) -> Result<(), String> {
        self.act("/back", json!({"running": self.running()}))
    }

    pub fn launch(&self, app: &str) -> Result<(), String> {
        run(Command::new("xcrun").args(["simctl", "launch", &self.udid, app]))
            .map(|_| ())
            .map_err(|_| format!("{app} is not installed on this simulator"))
    }

    pub fn open_url(&self, url: &str) -> Result<(), String> {
        run(Command::new("xcrun").args(["simctl", "openurl", &self.udid, url]))
            .map(|_| ())
            .map_err(|_| "no app on this simulator opens that link".into())
    }

    pub fn add_media(&self, file: &Path) -> Result<(), String> {
        run(Command::new("xcrun")
            .args(["simctl", "addmedia", &self.udid])
            .arg(file))
        .map(|_| ())
    }

    pub fn screenshot(&self) -> Result<Vec<u8>, String> {
        let file =
            std::env::temp_dir().join(format!("surface-{}-{}.png", self.udid, std::process::id()));
        run(Command::new("xcrun")
            .args(["simctl", "io", &self.udid, "screenshot", "--type=png"])
            .arg(&file))?;
        let png = std::fs::read(&file).map_err(|err| err.to_string());
        let _ = std::fs::remove_file(&file);
        png
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        let runner = self
            .runner
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(mut program) = runner.program.take() {
            let _ = call(&runner.door, "/quit", &json!({}), Duration::from_secs(2));
            let _ = program.kill();
            let _ = program.wait();
        }
    }
}

fn run(command: &mut Command) -> Result<String, String> {
    let out = command
        .stdin(Stdio::null())
        .output()
        .map_err(|err| err.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .chars()
            .take(300)
            .collect())
    }
}

/// The runner, built once for each version of its source.
fn built() -> Result<PathBuf, String> {
    static BUILDING: Mutex<()> = Mutex::new(());
    let _one = BUILDING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in RUNNER.bytes().chain(SERVER.bytes()).chain(BUILD.bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is not set")?;
    let folder = home
        .join("Library/Caches/dev.surface/ios-runner")
        .join(format!("{hash:016x}"));
    let result = folder.join("runner");
    if result.join("SurfaceRunner.xctestrun").exists() {
        return Ok(result);
    }
    // Builds of older versions of the runner are not used again.
    if let Some(parent) = folder.parent() {
        for old in std::fs::read_dir(parent).into_iter().flatten().flatten() {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    std::fs::write(folder.join("Runner.swift"), RUNNER).map_err(|err| err.to_string())?;
    std::fs::write(folder.join("Server.swift"), SERVER).map_err(|err| err.to_string())?;
    std::fs::write(folder.join("build.sh"), BUILD).map_err(|err| err.to_string())?;
    run(Command::new("sh").arg(folder.join("build.sh")).arg(&result))
        .map_err(|err| format!("could not build the iOS runner (Xcode is needed): {err}"))?;
    Ok(result)
}

fn secret() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut bytes))
        .map_err(|err| format!("no secret for the runner: {err}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// How Xcode starts the runner, with its port and secret. They go in a file, as
/// anybody on this computer can read the words of a command.
fn plan_for(template: &str, door: &Door) -> Result<String, String> {
    const EMPTY: &str = "<key>TestingEnvironmentVariables</key><dict/>";
    if !template.contains(EMPTY) {
        return Err("the runner's start file has no place for its secret".into());
    }
    let filled = format!(
        "<key>TestingEnvironmentVariables</key><dict><key>SURFACE_RUNNER_PORT</key><string>{}</string><key>SURFACE_RUNNER_TOKEN</key><string>{}</string></dict>",
        door.port, door.token
    );
    Ok(template.replace(EMPTY, &filled))
}

/// A new file that only this user can read.
fn private_file(path: &Path) -> Result<std::fs::File, String> {
    // An old one would keep the rights it had.
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .map_err(|err| format!("could not write {}: {err}", path.display()))
}

/// One request to the runner, which closes the connection after its answer.
fn call(door: &Door, path: &str, body: &Value, limit: Duration) -> Result<Vec<u8>, String> {
    let body = body.to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", door.port))
        .map_err(|err| format!("the runner does not answer: {err}"))?;
    stream
        .set_read_timeout(Some(limit))
        .map_err(|err| err.to_string())?;
    write!(stream, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", door.token, body.len())
        .map_err(|err| err.to_string())?;
    let mut answer = Vec::new();
    stream
        .read_to_end(&mut answer)
        .map_err(|_| format!("the simulator did not answer within {} s", limit.as_secs()))?;
    let end = answer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("the runner sent no answer")?;
    let head = String::from_utf8_lossy(&answer[..end]);
    let rest = answer[end + 4..].to_vec();
    if head.split_whitespace().nth(1) == Some("200") {
        return Ok(rest);
    }
    let detail: Value = serde_json::from_slice(&rest).unwrap_or_default();
    Err(detail["detail"]
        .as_str()
        .unwrap_or("the runner refused")
        .chars()
        .take(300)
        .collect())
}

/// The apps in `launchctl list`, the last started first, other than the home
/// screen, the runner and the system's own background renderers, which iOS also
/// counts as in front.
fn apps(out: &str) -> Vec<String> {
    const BACKGROUND: [&str; 4] = [
        "com.apple.springboard",
        "dev.surface.runner",
        "com.apple.chrono.",
        "com.apple.Spotlight",
    ];
    let mut apps: Vec<(u64, String)> = out
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let app = fields
                .nth(1)?
                .strip_prefix("UIKitApplication:")?
                .split('[')
                .next()?;
            (!BACKGROUND.iter().any(|skip| app.starts_with(skip))).then(|| (pid, app.to_string()))
        })
        .collect();
    apps.sort_by_key(|(pid, _)| std::cmp::Reverse(*pid));
    let mut seen = Vec::new();
    for (_, app) in apps {
        if !seen.contains(&app) {
            seen.push(app);
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layers::Layers;

    #[test]
    fn only_the_named_booted_simulators_are_used() {
        let list = json!({"devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [
                {"udid": "A", "name": "Phone A", "state": "Booted"},
                {"udid": "B", "name": "Phone B", "state": "Shutdown"},
                {"udid": "C", "name": "Phone C", "state": "Booted"}],
            "com.apple.CoreSimulator.SimRuntime.watchOS-11-0": [
                {"udid": "W", "name": "Watch", "state": "Booted"}]}});
        let ids = |wanted: &[&str]| {
            pick(&list, wanted)
                .into_iter()
                .map(|(udid, ..)| udid)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&["booted"]), ["A", "C"]);
        assert_eq!(ids(&["C", "B"]), ["C"]);
        assert_eq!(
            pick(&list, &["A"]),
            [("A".into(), "Phone A".into(), "26.5".into())]
        );
    }

    #[test]
    fn the_running_apps_come_last_started_first_without_background_ones() {
        let out = "PID\tStatus\tLabel\n12\t0\tUIKitApplication:com.apple.Preferences[9a1f][rb-legacy]\n13\t0\tUIKitApplication:com.apple.springboard[1]\n14\t0\tUIKitApplication:dev.surface.runner.xctrunner[2]\n15\t0\tcom.apple.backboardd\n90\t0\tUIKitApplication:com.apple.chrono.WidgetRenderer-Default[3]\n40\t0\tUIKitApplication:com.apple.mobilecal[4]\n";
        assert_eq!(apps(out), ["com.apple.mobilecal", "com.apple.Preferences"]);
    }

    /// The runner's own server, with an answer that says what it was asked.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_runner_only_listens_to_the_surface_that_started_it() {
        const MAIN: &str = r##"
import Foundation
let given = ProcessInfo.processInfo.environment
let server = try Server(port: UInt16(given["PORT"]!)!, token: given["TOKEN"]!) { request in
    print(request.path, request.json["text"] ?? "")
    return (200, Data(#"{"did":true}"#.utf8))
}
server.start()
let end = Date().addingTimeInterval(60)
while !server.done && Date() < end { RunLoop.current.run(until: Date().addingTimeInterval(0.02)) }
"##;
        let dir = std::env::temp_dir().join(format!("surface-runner-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Server.swift"), SERVER).unwrap();
        std::fs::write(dir.join("main.swift"), MAIN).unwrap();
        run(Command::new("xcrun")
            .args(["swiftc", "main.swift", "Server.swift", "-o", "server"])
            .current_dir(&dir))
        .unwrap();
        let start = |token: &str| {
            let free = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = free.local_addr().unwrap().port();
            drop(free);
            let program = Command::new(dir.join("server"))
                .env("PORT", port.to_string())
                .env("TOKEN", token)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let up = (0..500).any(|_| {
                sleep(Duration::from_millis(20));
                TcpStream::connect(("127.0.0.1", port)).is_ok()
            });
            assert!(up, "the server did not start");
            (port, program)
        };
        let ask = |port: u16, token: &str, path: &str, text: &str| {
            let token = token.to_string();
            let limit = Duration::from_secs(5);
            call(&Door { port, token }, path, &json!({ "text": text }), limit)
        };

        let token = secret().unwrap();
        assert!(token.len() == 64 && token != secret().unwrap());
        let (port, program) = start(&token);
        for wrong in ["", "x", &token[1..], &secret().unwrap()] {
            assert!(ask(port, wrong, "/type", "bad").is_err(), "{wrong:?}");
            assert!(ask(port, wrong, "/quit", "").is_err(), "{wrong:?}");
        }
        // As a web page sends it, which cannot add the secret.
        let mut page = TcpStream::connect(("127.0.0.1", port)).unwrap();
        page.write_all(b"POST /type HTTP/1.1\r\nOrigin: https://a.example\r\nContent-Type: text/plain\r\nContent-Length: 14\r\n\r\n{\"text\":\"bad\"}")
            .unwrap();
        let mut answer = String::new();
        let _ = page.read_to_string(&mut answer);
        assert!(answer.starts_with("HTTP/1.1 401 "), "{answer}");
        assert_eq!(
            ask(port, &token, "/type", "good").unwrap(),
            b"{\"did\":true}"
        );
        ask(port, &token, "/quit", "").unwrap();
        let out = program.wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "/type good\n");

        let (port, mut program) = start("");
        assert!(ask(port, "", "/type", "bad").is_err(), "it has no secret");
        let _ = program.kill();
        let _ = program.wait();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_start_file_gives_the_runner_its_secret() {
        let door = Door {
            port: 8123,
            token: "abc".into(),
        };
        let plan = plan_for(BUILD, &door).unwrap();
        assert!(plan.contains("<key>SURFACE_RUNNER_PORT</key><string>8123</string>"));
        assert!(plan.contains("<key>SURFACE_RUNNER_TOKEN</key><string>abc</string>"));
        assert!(plan_for("<plist/>", &door).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn only_this_user_can_read_the_start_file() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("surface-plan-{}", std::process::id()));
        std::fs::write(&path, "old").unwrap();
        drop(private_file(&path).unwrap());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_file(&path).unwrap();
    }

    /// As the runner writes a Settings screen with a search field and a
    /// password field: a row that wraps a button of its size, and a twin that
    /// the runner already left out.
    const SCREEN: &str = r#"<?xml version='1.0' encoding='UTF-8'?><hierarchy rotation="0"><node class="ios.View" package="com.apple.Preferences" text="" content-desc="" bounds="[0,0][1170,2532]" clickable="false" enabled="true"><node class="ios.ScrollView" package="com.apple.Preferences" text="" content-desc="" bounds="[0,0][1170,2400]" scrollable="true" enabled="true"><node class="ios.View" package="com.apple.Preferences" text="" content-desc="" bounds="[48,1096][1122,1252]" enabled="true"><node class="ios.Button" package="com.apple.Preferences" text="General" content-desc="" bounds="[48,1096][1122,1252]" clickable="true" enabled="true"><node class="ios.TextView" text="General" bounds="[88,1131][393,1218]" enabled="true"/></node></node><node class="ios.Switch" text="" content-desc="Airplane Mode" bounds="[48,1300][1122,1400]" clickable="true" enabled="true" checked="true"/></node><node class="ios.EditText" text="wallpaper" content-desc="Search" hint="Search" bounds="[48,2340][940,2412]" clickable="true" enabled="true" focused="true"/><node class="ios.EditText" text="" content-desc="Password" bounds="[48,2420][940,2500]" clickable="true" enabled="true" password="true"/></node></hierarchy>"#;

    #[test]
    fn a_simulator_screen_reads_as_numbered_lines() {
        let layers = Layers::parse(SCREEN).unwrap();
        let (_, text) = layers.targets();
        assert_eq!(
            text,
            "1 button \"General\" at 585,1174\n2 checkbox \"Airplane Mode\" at 585,1350 on\n3 textbox \"Search\" at 494,2376 focused holding 9 characters\n4 textbox \"Password\" at 494,2460"
        );
        assert!(layers.json().to_string().contains(r#""password":true"#));
    }
}
