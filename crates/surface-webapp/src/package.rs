//! Finds the web app in an APK or IPA, and answers for its files.
use crate::{zip::Zip, Fault, Result};
use serde_json::{json, Value};

pub const MAX_PACKAGE: usize = 128 << 20;
const MAX_FILE: usize = 32 << 20;
const MAX_SETTINGS: usize = 1 << 20;
/// `.invalid` never exists on a network, so nothing can answer in its place.
pub const ORIGIN: &str = "https://surface-app.invalid";

pub struct Package {
    zip: Zip,
    /// The folder with index.html.
    folder: String,
    pub info: Value,
}

impl Package {
    /// None for a package whose screens are not web pages.
    pub fn detect(data: Vec<u8>) -> Result<Option<Self>> {
        if data.len() > MAX_PACKAGE {
            let detail = "The package exceeds 128 MiB";
            return Err(Fault::new(413, "INVALID_PACKAGE", detail));
        }
        if !data.starts_with(b"PK") {
            return Ok(None);
        }
        let zip = Zip::open(data)?;
        let (base, platform, version, fallback);
        if zip.has("AndroidManifest.xml") && zip.has("classes.dex") {
            (base, platform) = ("assets/".to_owned(), "android");
            (version, fallback) = (String::new(), "Android app".to_owned());
        } else {
            let mut apps = zip.names().filter_map(|name| {
                let app = name.strip_prefix("Payload/")?.strip_suffix("/Info.plist")?;
                (app.ends_with(".app") && !app.contains('/')).then(|| format!("Payload/{app}/"))
            });
            let (Some(only), None) = (apps.next(), apps.next()) else {
                return Ok(None);
            };
            let bytes = zip.read(&format!("{only}Info.plist"), MAX_SETTINGS)?;
            let about = plist::Value::from_reader(std::io::Cursor::new(bytes))
                .ok()
                .and_then(plist::Value::into_dictionary)
                .ok_or_else(|| Fault::package("The app's Info.plist cannot be read"))?;
            let word = |key: &str| {
                let word = about.get(key).and_then(plist::Value::as_string);
                word.filter(|word| !word.is_empty()).map(str::to_owned)
            };
            if !word("CFBundleExecutable").is_some_and(|name| zip.has(&format!("{only}{name}"))) {
                return Err(Fault::package("The app has no program in it"));
            }
            (base, platform) = (only, "ios");
            version = word("CFBundleShortVersionString").unwrap_or_default();
            fallback = word("CFBundleDisplayName")
                .or_else(|| word("CFBundleName"))
                .unwrap_or_else(|| "iOS app".into());
        }
        let Some(folder) = ["public/", "www/"]
            .map(|folder| format!("{base}{folder}"))
            .into_iter()
            .find(|folder| zip.has(&format!("{folder}index.html")))
        else {
            return Ok(None);
        };
        let config = format!("{base}capacitor.config.json");
        let capacitor = zip.has(&config);
        let settings = if capacitor {
            serde_json::from_slice::<Value>(&zip.read(&config, MAX_SETTINGS)?)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| Fault::package("The app's Capacitor settings cannot be read"))?
        } else {
            Value::Null
        };
        let set = |key: &str| settings[key].as_str().filter(|word| !word.is_empty());
        let info = json!({
            "platform": platform,
            "name": set("appName").unwrap_or(&fallback),
            "id": set("appId").unwrap_or_default(),
            "version": version,
            "engine": if capacitor { "Capacitor" } else { "WebView" },
        });
        Ok(Some(Self { zip, folder, info }))
    }

    /// The file behind an address, with its type. A page that does not exist
    /// is the app's first page, as these apps make their pages themselves.
    pub fn asset(&self, url: &str, page: bool) -> Result<Option<(&'static str, Vec<u8>)>> {
        let Some(path) = url
            .strip_prefix(ORIGIN)
            .and_then(|rest| rest.strip_prefix('/'))
        else {
            return Ok(None);
        };
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let Some(mut name) = decoded(path) else {
            return Ok(None);
        };
        if name.is_empty() {
            name = "index.html".into();
        }
        if name.contains('\\') || name.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return Ok(None);
        }
        if !self.zip.has(&format!("{}{name}", self.folder)) {
            if !page {
                return Ok(None);
            }
            name = "index.html".into();
        }
        let data = self.zip.read(&format!("{}{name}", self.folder), MAX_FILE)?;
        Ok(Some((kind(&name), data)))
    }
}

fn decoded(path: &str) -> Option<String> {
    let mut out = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let [first, tail @ ..] = rest {
        let pair = tail.get(..2).and_then(|two| std::str::from_utf8(two).ok());
        match pair.and_then(|two| u8::from_str_radix(two, 16).ok()) {
            Some(byte) if *first == b'%' => {
                out.push(byte);
                rest = &tail[2..];
            }
            _ => {
                out.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn kind(name: &str) -> &'static str {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    match ending.to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" | "map" => "application/json",
        "wasm" => "application/wasm",
        "txt" => "text/plain",
        "xml" => "text/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}
