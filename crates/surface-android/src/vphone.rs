//! Control of a virtual iPhone, pinned to vphone 3.1.1. Its program on this Mac
//! answers on a socket, and one that QEMU runs is reached as `guest` says. No
//! HTTP listener, guest credentials or generic RPC forwarding are exposed to
//! Surface clients.
use crate::guest::Guest;
use crate::ios::IosDevice;
use crate::layers::{Layer, Layers};
use crate::{ipa, INSTALL_LIMIT};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub(crate) struct VPhone {
    road: Road,
    version: String,
    width: u32,
    height: u32,
    scale: f32,
}

pub(crate) enum Road {
    /// The socket of the program that runs it on this Mac.
    #[cfg_attr(not(unix), allow(dead_code))]
    Host(PathBuf),
    Guest(Guest),
}

const REPLY: Duration = Duration::from_secs(15);
/// The first start of an app reads much, and the disk can be a slow one.
const LAUNCH: Duration = Duration::from_secs(60);

impl Road {
    /// One line of JSON to the program that runs the phone, and one back.
    #[cfg(unix)]
    fn exchange(socket: &Path, message: &Value, limit: Duration) -> std::io::Result<Vec<u8>> {
        use std::io::{BufRead, BufReader, Read, Write};
        let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(limit))?;
        stream.set_write_timeout(Some(limit))?;
        writeln!(stream, "{message}")?;
        let mut bytes = Vec::new();
        BufReader::new(stream)
            .take(16 << 20)
            .read_until(b'\n', &mut bytes)?;
        Ok(bytes)
    }
    #[cfg(not(unix))]
    fn exchange(_: &Path, _: &Value, _: Duration) -> std::io::Result<Vec<u8>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    fn host(socket: &Path, message: Value, limit: Duration) -> Result<Value, String> {
        let bytes = Self::exchange(socket, &message, limit)
            .map_err(|e| format!("iPhone VM socket: {e}"))?;
        let mut reply: Value =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid response from the iPhone VM")?;
        if reply["ok"] != true {
            let name = message["method"]
                .as_str()
                .or(message["t"].as_str())
                .unwrap_or("command");
            return Err(refused(name, reply["error"].as_str()));
        }
        Ok(reply["result"].take())
    }

    fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        self.rpc_in(method, params, REPLY)
    }

    fn rpc_in(&self, method: &str, params: Value, limit: Duration) -> Result<Value, String> {
        match self {
            Self::Host(socket) => Self::host(
                socket,
                json!({"t":"rpc","method":method,"params":params,"screen":false}),
                limit,
            ),
            Self::Guest(guest) => guest
                .rpc(method, &params, limit)
                .map_err(|e| format!("iPhone at {guest}: {e}"))?
                .map_err(|why| refused(method, Some(&why))),
        }
    }

    fn key(&self, name: &str) -> Result<(), String> {
        let done = match self {
            Self::Host(socket) => {
                Self::host(socket, json!({"t":"key","name":name,"screen":false}), REPLY)
            }
            Self::Guest(_) if name == "home" => self.rpc("input.button", json!({"name":name})),
            Self::Guest(_) => self.rpc("input.key", json!({"name":name})),
        };
        done.map(|_| ())
    }

    fn put(&self, file: &Path, there: &str) -> Result<(), String> {
        match self {
            Self::Host(socket) => {
                let put = json!({"t":"push","local":file,"path":there,"mode":"644"});
                Self::host(socket, put, INSTALL_LIMIT).map(|_| ())
            }
            Self::Guest(guest) => guest
                .put(file, there, INSTALL_LIMIT)
                .map_err(|e| format!("iPhone at {guest}: {e}"))?
                .map(|_| ())
                .map_err(|why| refused("push", Some(&why))),
        }
    }

    /// The whole screen as a PNG, from the phone itself. Not every display can
    /// be read without loss, and then its JPEG has to do.
    fn picture(&self) -> Result<Vec<u8>, String> {
        let bytes = |reply: Value, field: &str| {
            let text = reply[field].as_str().unwrap_or_default();
            STANDARD
                .decode(text)
                .map_err(|_| "The iPhone sent no picture")
        };
        if let Ok(exact) = self.rpc("display.capture_active", json!({})) {
            return Ok(bytes(exact, "base64")?);
        }
        let jpeg = bytes(self.rpc("screen.screenshot", json!({}))?, "data")?;
        let frame = surface_core::decode_jpeg(&jpeg).ok_or("The iPhone sent a broken picture")?;
        Ok(surface_core::encode_png(&frame))
    }
}

/// Never repeats a request that was refused, which may contain typed text.
fn refused(name: &str, why: Option<&str>) -> String {
    // Of these the reason says what to do, and holds nothing typed.
    let told = [
        "push",
        "apps.install",
        "apps.launch",
        "screen.unlock",
        "logs.crashes",
        "logs.crash",
        "logs.syslog",
    ];
    match why.filter(|_| told.contains(&name)) {
        Some(why) => format!("iPhone VM refused {name}: {why}"),
        None => format!("iPhone VM refused {name}"),
    }
}

/// The width and height that a PNG says it has.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    png.starts_with(b"\x89PNG\r\n\x1a\n")
        .then(|| Some((side(16)?, side(20)?)))?
}

fn number(value: &Value) -> f32 {
    value.as_f64().unwrap_or_default() as f32
}

/// Whether version `a` comes before `b`, as 9.3 does before 26.
fn older(a: &str, b: &str) -> bool {
    let parts = |version: &str| {
        let mut parts = [0u32; 3];
        for (part, text) in parts.iter_mut().zip(version.split('.')) {
            *part = text.parse().unwrap_or(0);
        }
        parts
    };
    parts(a) < parts(b)
}

impl VPhone {
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn connect(socket: &Path) -> Result<Self, String> {
        Self::at(Road::Host(socket.into()))
    }

    pub(crate) fn at(road: Road) -> Result<Self, String> {
        let info = road.rpc("device.info", json!({}))?;
        let version = info["ios_version"]
            .as_str()
            .ok_or("Missing iOS version in device.info")?
            .to_owned();
        let screen = &info["screen"];
        let (width, height) = match &road {
            Road::Host(socket) => {
                let capture = Road::host(socket, json!({"t":"screenshot","save":false}), REPLY)?;
                let side = |name: &str| number(&capture["screen"][name]) as u32;
                (side("width"), side("height"))
            }
            Road::Guest(_) => png_size(&road.picture()?).unwrap_or_default(),
        };
        let scale = width as f32 / number(&screen["width"]);
        if width == 0
            || height == 0
            || !(1.0..=4.0).contains(&scale)
            || (number(&screen["height"]) * scale - height as f32).abs() > 1.0
        {
            return Err("iPhone VM screen geometry unavailable or inconsistent".into());
        }
        Ok(Self {
            road,
            version,
            width,
            height,
            scale,
        })
    }

    fn act(&self, method: &str, params: Value) -> Result<(), String> {
        self.road.rpc(method, params).map(|_| ())
    }

    fn key(&self, name: &str) -> Result<(), String> {
        self.road.key(name)
    }

    fn point(&self, (x, y): (f32, f32)) -> [f32; 2] {
        [x / self.scale, y / self.scale]
    }
}

impl IosDevice for VPhone {
    fn model(&self) -> &'static str {
        "iPhone VM"
    }
    fn version(&self) -> &str {
        &self.version
    }
    fn size(&self) -> Result<(f32, f32, f32), String> {
        Ok((self.width as f32, self.height as f32, self.scale))
    }

    fn front(&self) -> Result<String, String> {
        let state = self.road.rpc("apps.foreground", json!({}))?;
        Ok(state["bundle_id"].as_str().unwrap_or_default().to_owned())
    }

    fn layers(&self) -> Result<Layers, String> {
        let tree = self.road.rpc("ui.tree", json!({"visible_only":true}))?;
        let elements = tree["elements"]
            .as_array()
            .ok_or("iPhone VM returned no accessibility tree")?;
        let mut layers = Layers::default();
        for item in elements {
            let frame = &item["frame"];
            let dimension = |key: &str| number(&frame[key]) * self.scale;
            let (w, h) = (dimension("width"), dimension("height"));
            if w <= 0.0 || h <= 0.0 || item["visible"] == false {
                continue;
            }
            let text = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
            let role = text("role").to_ascii_lowercase();
            let password =
                role.contains("secure") || item["secure"] == true || item["is_secure"] == true;
            let field = password
                || role.contains("textfield")
                || role.contains("text_field")
                || role.contains("textview")
                || role.contains("text_view")
                || role.contains("search");
            let scrollable = role.contains("scroll") || item["scrollable"] == true;
            let clickable = item["clickable"] == true
                || role.contains("button")
                || role.contains("cell")
                || role.contains("switch")
                || field;
            let class = if field {
                "ios.EditText"
            } else if role.contains("switch") {
                "ios.Switch"
            } else if scrollable {
                "ios.ScrollView"
            } else if clickable {
                "ios.Button"
            } else if role.contains("image") {
                "ios.Image"
            } else {
                "ios.TextView"
            };
            let traits = item["traits"]
                .as_u64()
                .or_else(|| u64::from_str_radix(text("traits").trim_start_matches("0x"), 16).ok())
                .unwrap_or_default();
            layers.all.push(Layer {
                id: layers.all.len(),
                class: class.into(),
                resource: text("identifier"),
                description: text("label"),
                hint: text("placeholder"),
                text: if field { String::new() } else { text("value") },
                length: if text("value") == text("placeholder") {
                    0
                } else {
                    text("value").chars().count()
                },
                x: dimension("x"),
                y: dimension("y"),
                w,
                h,
                clickable,
                scrollable,
                password,
                enabled: item["enabled"] != false,
                focused: item["focused"] == true || (field && traits & 0x200000 != 0),
                checked: item["checked"] == true || item["value"] == "1",
                ..Layer::default()
            });
        }
        Ok(layers)
    }

    fn screenshot(&self) -> Result<Vec<u8>, String> {
        // Ask the host to save the frame, never use the compact JPEG preview.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let file =
            std::env::temp_dir().join(format!("surface-iphone-{}-{id}.png", std::process::id()));
        let read = || {
            let Road::Host(socket) = &self.road else {
                return self.road.picture();
            };
            let ask = json!({"t":"screenshot","format":"png","path":file});
            let reply = Road::host(socket, ask, REPLY)?;
            if reply["lossless"] != true {
                return Err(
                    "Lossless capture needs a windowed, upright VM with its full display visible"
                        .into(),
                );
            }
            fs::read(&file).map_err(|e| format!("iPhone capture: {e}"))
        };
        let result = read();
        let _ = fs::remove_file(&file);
        let png = result?;
        if png_size(&png) != Some((self.width, self.height)) {
            return Err(
                "iPhone PNG does not match the connected display. Restore portrait orientation."
                    .into(),
            );
        }
        Ok(png)
    }
    fn tap(&self, at: (f32, f32)) -> Result<(), String> {
        let [x, y] = self.point(at);
        self.act("input.tap", json!({"x":x,"y":y}))
    }
    fn press(&self, at: (f32, f32), ms: u64) -> Result<(), String> {
        let [x, y] = self.point(at);
        self.act(
            "input.long_press",
            json!({"x":x,"y":y,"seconds":ms as f64/1000.0}),
        )
    }
    fn swipe(&self, from: (f32, f32), to: (f32, f32), ms: u64) -> Result<(), String> {
        self.act(
            "input.swipe",
            json!({"from":self.point(from),"to":self.point(to),"seconds":ms as f64/1000.0}),
        )
    }
    fn type_text(&self, text: &str) -> Result<(), String> {
        let typed = text.strip_suffix('\n').unwrap_or(text);
        if !typed.is_empty() {
            self.act("input.type", json!({"text":typed,"delay_ms":0}))?;
        }
        if text.ends_with('\n') {
            self.key("return")?;
        }
        Ok(())
    }
    fn clear(&self) -> Result<(), String> {
        self.key("cmd+a")?;
        self.key("delete")
    }
    fn delete(&self, count: usize) -> Result<(), String> {
        for _ in 0..count {
            self.key("delete")?;
        }
        Ok(())
    }
    fn home(&self) -> Result<(), String> {
        self.key("home")
    }
    fn back(&self) -> Result<(), String> {
        let layers = self.layers()?;
        let button = layers
            .all
            .iter()
            .find(|layer| {
                layer.clickable
                    && layer.enabled
                    && layer.y < self.scale * 112.0
                    && layer.x < self.scale * 60.0
                    && (layer.description.eq_ignore_ascii_case("back")
                        || layer.resource.eq_ignore_ascii_case("back"))
            })
            .ok_or(
                "No Back button identified. Tap the navigation control by label or coordinates.",
            )?;
        self.tap(button.center())
    }
    fn launch(&self, app: &str) -> Result<(), String> {
        self.unlock()?;
        let params = json!({"bundle_id":app});
        self.road.rpc_in("apps.launch", params, LAUNCH).map(|_| ())
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.unlock()?;
        self.act("apps.open_url", json!({"url":url}))
    }

    /// Nothing can be opened from the lock screen, where it is after each start.
    fn unlock(&self) -> Result<(), String> {
        let info = self.road.rpc("device.info", json!({}))?;
        let is = |name: &str| info["lock"][name] == true;
        if !is("locked") && !is("screen_off") {
            return Ok(());
        }
        if is("passcode_enabled") {
            return Err("this iPhone is locked, and its passcode is for a person to enter".into());
        }
        self.road
            .rpc_in("screen.unlock", json!({}), LAUNCH)
            .map(|_| ())
    }

    /// The phone deletes the file once the app is installed.
    fn install(&self, ipa: &Path) -> Result<(), String> {
        let needs = ipa::about(ipa)?.needs;
        if older(&self.version, &needs) {
            return Err(format!(
                "this app needs iOS {needs}, and this iPhone has {}",
                self.version
            ));
        }
        let ipa = std::path::absolute(ipa).map_err(|err| err.to_string())?;
        let name = ipa.file_name().unwrap_or_default().to_string_lossy();
        let there = format!("/private/var/tmp/surface-{name}");
        let done = self.road.put(&ipa, &there).and_then(|()| {
            let params = json!({"path":there});
            self.road.rpc_in("apps.install", params, INSTALL_LIMIT)
        });
        if done.is_err() || matches!(self.road, Road::Guest(_)) {
            // It may be gone or never have arrived: then there is nothing to delete.
            let _ = self.act("files.remove", json!({"path":there}));
        }
        done.map(|_| ())
    }

    fn crashes(&self) -> Result<Value, String> {
        let list = self.road.rpc("logs.crashes", json!({"limit":200}))?;
        let one = |report: &Value| json!({"name": report["name"], "process": report["process"], "bytes": report["size"], "at": report["mtime"]});
        let list = list["crashes"].as_array().map(Vec::as_slice);
        Ok(json!({"crashes": list.unwrap_or_default().iter().map(one).collect::<Vec<_>>()}))
    }

    /// Only a report that the phone lists is read, as it would read any file.
    fn crash(&self, name: &str) -> Result<Value, String> {
        let list = self.road.rpc("logs.crashes", json!({"limit":1000}))?;
        let mut reports = list["crashes"].as_array().into_iter().flatten();
        let path = reports
            .find(|report| report["name"] == name)
            .map(|report| report["path"].clone())
            .ok_or("this iPhone has no such report")?;
        let report = self.road.rpc("logs.crash", json!({"path":path}))?;
        Ok(json!({"name": name, "text": report["content"], "cut": report["truncated"]}))
    }

    fn system_log(&self, seconds: f64, process: &str) -> Result<Value, String> {
        let mut params = json!({"seconds":seconds,"max_lines":500});
        if !process.is_empty() {
            params["process"] = process.into();
        }
        let limit = REPLY + Duration::from_secs_f64(seconds);
        let log = self.road.rpc_in("logs.syslog", params, limit)?;
        // Told in a reply that says it worked.
        if let Some(why) = log["error"].as_str() {
            return Err(why.into());
        }
        Ok(json!({"lines": log["entries"], "cut": log["truncated"]}))
    }
}
