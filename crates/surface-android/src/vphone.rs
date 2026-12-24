//! Local VM control protocol, pinned to the 3.1.1 host. No HTTP listener,
//! guest credentials or generic RPC forwarding are exposed to Surface clients.
use crate::ios::IosDevice;
use crate::layers::{Layer, Layers};
use crate::{ipa, INSTALL_LIMIT};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub(crate) struct VPhone {
    socket: PathBuf,
    version: String,
    width: u32,
    height: u32,
    scale: f32,
}

const REPLY: Duration = Duration::from_secs(15);
/// The first start of an app reads much, and the disk can be a slow one.
const LAUNCH: Duration = Duration::from_secs(60);

fn request(socket: &Path, message: Value) -> Result<Value, String> {
    request_in(socket, message, REPLY)
}

fn request_in(socket: &Path, message: Value, limit: Duration) -> Result<Value, String> {
    let exchange = || -> std::io::Result<Vec<u8>> {
        let mut stream = UnixStream::connect(socket)?;
        let timeout = Some(limit);
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        writeln!(stream, "{message}")?;
        let mut bytes = Vec::new();
        BufReader::new(stream)
            .take(16 << 20)
            .read_until(b'\n', &mut bytes)?;
        Ok(bytes)
    };
    let bytes = exchange().map_err(|e| format!("iPhone VM socket: {e}"))?;
    let reply: Value =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid response from the iPhone VM")?;
    if reply["ok"] != true {
        // Never echo a rejected request (which may contain typed text).
        let name = message["method"]
            .as_str()
            .or(message["t"].as_str())
            .unwrap_or("command");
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
        let why = reply["error"].as_str().filter(|_| told.contains(&name));
        return Err(match why {
            Some(why) => format!("iPhone VM refused {name}: {why}"),
            None => format!("iPhone VM refused {name}"),
        });
    }
    Ok(reply)
}

fn rpc(socket: &Path, method: &str, params: Value) -> Result<Value, String> {
    rpc_in(socket, method, params, REPLY)
}

fn rpc_in(socket: &Path, method: &str, params: Value, limit: Duration) -> Result<Value, String> {
    let mut reply = request_in(
        socket,
        json!({"t":"rpc","method":method,"params":params,"screen":false}),
        limit,
    )?;
    Ok(reply["result"].take())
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
    pub(crate) fn connect(socket: &Path) -> Result<Self, String> {
        let info = rpc(socket, "device.info", json!({}))?;
        let version = info["ios_version"]
            .as_str()
            .ok_or("Missing iOS version in device.info")?
            .to_owned();
        let screen = &info["screen"];
        let capture = request(socket, json!({"t":"screenshot","save":false}))?;
        let panel = &capture["result"]["screen"];
        let width = number(&panel["width"]) as u32;
        let height = number(&panel["height"]) as u32;
        let scale = width as f32 / number(&screen["width"]);
        if width == 0
            || height == 0
            || !(1.0..=4.0).contains(&scale)
            || (number(&screen["height"]) * scale - height as f32).abs() > 1.0
        {
            return Err("iPhone VM screen geometry unavailable or inconsistent".into());
        }
        Ok(Self {
            socket: socket.into(),
            version,
            width,
            height,
            scale,
        })
    }

    fn act(&self, method: &str, params: Value) -> Result<(), String> {
        rpc(&self.socket, method, params).map(|_| ())
    }

    fn key(&self, name: &str) -> Result<(), String> {
        request(&self.socket, json!({"t":"key","name":name,"screen":false})).map(|_| ())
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
        let state = rpc(&self.socket, "apps.foreground", json!({}))?;
        Ok(state["bundle_id"].as_str().unwrap_or_default().to_owned())
    }

    fn layers(&self) -> Result<Layers, String> {
        let tree = rpc(&self.socket, "ui.tree", json!({"visible_only":true}))?;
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
            let reply = request(
                &self.socket,
                json!({"t":"screenshot","format":"png","path":file}),
            )?;
            if reply["result"]["lossless"] != true {
                return Err(
                    "Lossless capture needs a windowed, upright VM with its full display visible"
                        .into(),
                );
            }
            let png = fs::read(&file).map_err(|e| format!("iPhone capture: {e}"))?;
            if !png.starts_with(b"\x89PNG\r\n\x1a\n")
                || png.get(16..20) != Some(&self.width.to_be_bytes()[..])
                || png.get(20..24) != Some(&self.height.to_be_bytes()[..])
            {
                return Err("iPhone PNG does not match the connected display. Restore portrait orientation.".into());
            }
            Ok(png)
        };
        let result = read();
        let _ = fs::remove_file(file);
        result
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
        rpc_in(&self.socket, "apps.launch", params, LAUNCH).map(|_| ())
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.unlock()?;
        self.act("apps.open_url", json!({"url":url}))
    }

    /// Nothing can be opened from the lock screen, where it is after each start.
    fn unlock(&self) -> Result<(), String> {
        let info = rpc(&self.socket, "device.info", json!({}))?;
        let is = |name: &str| info["lock"][name] == true;
        if !is("locked") && !is("screen_off") {
            return Ok(());
        }
        if is("passcode_enabled") {
            return Err("this iPhone is locked, and its passcode is for a person to enter".into());
        }
        rpc_in(&self.socket, "screen.unlock", json!({}), LAUNCH).map(|_| ())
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
        let put = json!({"t":"push","local":ipa,"path":there,"mode":"644"});
        let done = request_in(&self.socket, put, INSTALL_LIMIT).and_then(|_| {
            let params = json!({"path":there});
            rpc_in(&self.socket, "apps.install", params, INSTALL_LIMIT)
        });
        if done.is_err() {
            // It may never have arrived, and then there is nothing to delete.
            let _ = self.act("files.remove", json!({"path":there}));
        }
        done.map(|_| ())
    }

    fn crashes(&self) -> Result<Value, String> {
        let list = rpc(&self.socket, "logs.crashes", json!({"limit":200}))?;
        let one = |report: &Value| json!({"name": report["name"], "process": report["process"], "bytes": report["size"], "at": report["mtime"]});
        let list = list["crashes"].as_array().map(Vec::as_slice);
        Ok(json!({"crashes": list.unwrap_or_default().iter().map(one).collect::<Vec<_>>()}))
    }

    /// Only a report that the phone lists is read, as it would read any file.
    fn crash(&self, name: &str) -> Result<Value, String> {
        let list = rpc(&self.socket, "logs.crashes", json!({"limit":1000}))?;
        let mut reports = list["crashes"].as_array().into_iter().flatten();
        let path = reports
            .find(|report| report["name"] == name)
            .map(|report| report["path"].clone())
            .ok_or("this iPhone has no such report")?;
        let report = rpc(&self.socket, "logs.crash", json!({"path":path}))?;
        Ok(json!({"name": name, "text": report["content"], "cut": report["truncated"]}))
    }

    fn system_log(&self, seconds: f64, process: &str) -> Result<Value, String> {
        let mut params = json!({"seconds":seconds,"max_lines":500});
        if !process.is_empty() {
            params["process"] = process.into();
        }
        let limit = REPLY + Duration::from_secs_f64(seconds);
        let log = rpc_in(&self.socket, "logs.syslog", params, limit)?;
        // Told in a reply that says it worked.
        if let Some(why) = log["error"].as_str() {
            return Err(why.into());
        }
        Ok(json!({"lines": log["entries"], "cut": log["truncated"]}))
    }
}
