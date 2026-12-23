//! A small packaged app, opened in a real Chrome. Packages are made here, as
//! nobody else's app may be shipped with the tests.
#![cfg(unix)]

use flate2::{write::DeflateEncoder, Compression, Crc};
use serde_json::{json, Value};
use std::{
    env,
    io::Write,
    net::{TcpListener, UdpSocket},
    path::Path,
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};
use surface_webapp::{Package, WebApp};

const PAGE: &str = r#"<!doctype html><title>Shop</title>
<h1>Shop</h1><button data-testid="add">Add</button><p id="count">empty</p>
<form><input aria-label="Name"></form><p id="sent"></p><p id="net"></p><p id="file"></p><p id="held"></p>
<div id="list" style="height:100px;overflow:auto"><p>First row</p><div style="height:900px"></div><p>Last row</p></div>
<script src="/app.js?v=2"></script>"#;
const CODE: &str = r#"
const at = (id) => document.getElementById(id);
const saved = (method, more = {}) => Capacitor.nativePromise('Preferences', method, { key: 'n', ...more });
saved('get').then(({ value }) => at('count').textContent = value || 'empty');
document.querySelector('button').onclick = async () => {
  const value = String(+((await saved('get')).value || 0) + 1);
  await saved('set', { value });
  at('count').textContent = 'count ' + value;
};
document.querySelector('form').onsubmit = (event) => { event.preventDefault(); at('sent').textContent = 'sent ' + document.querySelector('input').value; };
let timer;
document.querySelector('h1').ontouchstart = () => timer = setTimeout(() => at('held').textContent = 'held', 500);
document.querySelector('h1').ontouchend = () => clearTimeout(timer);
fetch('https://outside.invalid/').then(() => at('net').textContent = 'reached', () => at('net').textContent = 'blocked');
fetch('/d%61ta.json').then((reply) => reply.json()).then(({ word }) => at('file').textContent = word);
Capacitor.nativePromise('Camera', 'getPhoto').catch(() => {});"#;

/// A ZIP of these files, packed or stored.
fn zip(files: &[(&str, &[u8])], packed: bool) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let body = if packed {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        } else {
            data.to_vec()
        };
        let mut crc = Crc::new();
        crc.update(data);
        let mut head = vec![20, 0, 0, 0, if packed { 8 } else { 0 }, 0, 0, 0, 0, 0];
        for number in [crc.sum(), body.len() as u32, data.len() as u32] {
            head.extend(number.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        list.extend(b"PK\x01\x02\x14\0");
        list.extend(&head);
        list.extend([0; 10]);
        list.extend((out.len() as u32).to_le_bytes());
        list.extend(name.as_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(head);
        out.extend(name.as_bytes());
        out.extend(body);
    }
    let start = out.len() as u32;
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([(files.len() as u16).to_le_bytes(); 2].concat());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn apk(more: &[(&str, &[u8])]) -> Vec<u8> {
    let mut files: Vec<(&str, &[u8])> = vec![
        ("AndroidManifest.xml", b"x"),
        ("classes.dex", b"x"),
        (
            "assets/capacitor.config.json",
            br#"{"appName":"Shop","appId":"local.shop"}"#,
        ),
        ("assets/public/index.html", PAGE.as_bytes()),
        ("assets/public/app.js", CODE.as_bytes()),
        ("assets/public/data.json", r#"{"word":"café"}"#.as_bytes()),
    ];
    files.extend(more);
    zip(&files, true)
}

/// None where there is no Chrome. GitHub's computers have one, so there it must run.
fn open(package: Vec<u8>) -> Option<WebApp> {
    let package = Package::detect(package).unwrap().expect("a web app");
    match WebApp::open(package, 390, 844) {
        Err(fault) if fault.detail.starts_with("Install Chrome") && env::var_os("CI").is_none() => {
            eprintln!("SKIPPED: {fault}");
            None
        }
        opened => Some(opened.unwrap_or_else(|fault| panic!("{fault}"))),
    }
}

fn labels(app: &mut WebApp) -> Vec<String> {
    let scene = app.scene().unwrap();
    let nodes = scene["nodes"].as_array().unwrap().iter();
    nodes
        .map(|node| node["label"].as_str().unwrap().to_owned())
        .collect()
}

fn done(app: &mut WebApp, actions: Value) {
    let out = app.act(&json!({ "actions": actions }));
    assert_eq!(out["ok"], true, "{out}");
}

#[test]
fn an_app_is_used_as_a_person_would() {
    let Some(mut app) = open(apk(&[])) else {
        return;
    };
    let first = app.latest().png.clone();
    done(
        &mut app,
        json!([
            {"type": "wait", "contains": "blocked"},
            {"type": "wait", "contains": "café"},
            {"type": "tap", "query": {"testID": "add"}},
            {"type": "tap", "query": {"label": "Add"}},
            {"type": "wait", "contains": "count 2"},
            {"type": "type", "query": {"label": "Name"}, "text": "Zoéx"},
            {"type": "backspace"},
            {"type": "enter"},
            {"type": "wait", "contains": "sent Zoé"},
            {"type": "long_press", "query": {"role": "h1"}},
            {"type": "wait", "contains": "held"},
        ]),
    );
    assert_eq!(app.touched.as_ref().unwrap().name, "Shop");
    // What it saved is still there when it starts again.
    done(
        &mut app,
        json!([{"type": "reload"}, {"type": "wait", "query": {"testID": "count"}, "contains": "2"}]),
    );
    assert_eq!(
        app.scene().unwrap()["unsupported"],
        json!(["Camera.getPhoto"])
    );
    assert_eq!(app.shot(0).unwrap().png, first, "the first picture is kept");
    assert!(app.latest().revision > 3);

    // Another copy of the app starts with nothing saved.
    let mut other = open(apk(&[])).unwrap();
    done(&mut other, json!([{"type": "wait", "contains": "empty"}]));
}

#[test]
fn a_list_scrolls_and_a_drag_goes_the_other_way() {
    let Some(mut app) = open(apk(&[])) else {
        return;
    };
    let scene = app.scene().unwrap();
    let row = |scene: &Value| {
        let mut nodes = scene["nodes"].as_array().unwrap().iter();
        let row = nodes.find(|node| node["label"] == "First row");
        row.map(|row| row["frame"]["y"].as_f64().unwrap())
    };
    let before = row(&scene).expect("the row shows");
    let from = json!([100, before + 20.0]);
    done(
        &mut app,
        json!([{"type": "scroll", "from": from, "dy": 60}]),
    );
    let after = row(&app.scene().unwrap()).unwrap_or(-1000.0);
    let moved = before - after;
    assert!((55.0..65.0).contains(&moved), "asked for 60, moved {moved}");
    done(
        &mut app,
        json!([{"type": "swipe", "from": from, "to": [100, before + 300.0]}]),
    );
    assert_eq!(row(&app.scene().unwrap()), Some(before));
}

#[test]
fn what_cannot_be_done_is_said_and_stops_the_list() {
    let Some(mut app) = open(apk(&[])) else {
        return;
    };
    let refused = [
        (
            json!({"type": "tap", "query": {"label": "Pay"}}),
            "NOT_FOUND",
        ),
        (
            json!({"type": "assert", "contains": "Pay"}),
            "ASSERTION_FAILED",
        ),
        (
            json!({"type": "wait", "contains": "Pay", "ms": 100}),
            "WAIT_TIMEOUT",
        ),
        (
            json!({"type": "tap", "x": 5, "y": 5, "revision": 99}),
            "STALE_REVISION",
        ),
        (json!({"type": "tap", "query": {}}), "INVALID_ACTION"),
        (json!({"type": "tap", "x": 5}), "INVALID_ACTION"),
        (json!({"type": "dance"}), "INVALID_ACTION"),
        (json!({"actions": []}), "INVALID_ACTION"),
        (json!({"actions": "tap"}), "INVALID_ACTION"),
    ];
    for (action, code) in refused {
        let out = app.act(&action);
        assert_eq!(
            (&out["ok"], &out["code"]),
            (&json!(false), &json!(code)),
            "{action}"
        );
    }
    let out = app.act(&json!({"actions": [
        {"type": "assert", "contains": "Shop"}, {"type": "assert", "contains": "Pay"}, {"type": "tap", "query": {"testID": "add"}},
    ]}));
    assert_eq!(out["done"], 1);
    assert!(!labels(&mut app)
        .iter()
        .any(|label| label.starts_with("count")));
}

/// The app asks a server that is really there, in every way a page can.
#[test]
fn an_app_reaches_nothing_outside_its_package() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let at = server.local_addr().unwrap();
    let calls = UdpSocket::bind("127.0.0.1:0").unwrap();
    calls.set_nonblocking(true).unwrap();
    let stun = calls.local_addr().unwrap();
    let page = format!(
        r#"<!doctype html><title>Out</title><p id="out">waiting</p><img src="http://{at}/image">
<script>
fetch('http://{at}/fetch', {{ mode: 'no-cors' }}).catch(() => {{}});
try {{ new WebSocket('ws://{at}/socket'); }} catch {{}}
const call = new RTCPeerConnection({{ iceServers: [{{ urls: 'stun:{stun}' }}] }});
call.createDataChannel('x');
call.createOffer().then((offer) => call.setLocalDescription(offer));
setTimeout(() => document.getElementById('out').textContent = 'tried', 2000);
document.onclick = () => location.href = 'http://{at}/page';
</script>"#
    );
    let package = zip(
        &[
            ("AndroidManifest.xml", b"x"),
            ("classes.dex", b"x"),
            ("assets/www/index.html", page.as_bytes()),
        ],
        true,
    );
    let Some(mut app) = open(package) else {
        return;
    };
    done(&mut app, json!([{"type": "wait", "contains": "tried"}]));
    // Leaving the app may fail or not, but it must not get anywhere.
    app.act(&json!({"type": "tap", "x": 20, "y": 20}));
    let reached = server.accept();
    assert!(reached.is_err(), "the app reached {reached:?}");
    let reached = calls.recv_from(&mut [0; 2048]);
    assert!(reached.is_err(), "a call reached {reached:?}");
}

#[test]
fn a_dialog_does_not_stop_the_app_and_agrees_to_nothing() {
    let page = r#"<!doctype html><title>Ask</title><button>Go</button><p id="out">waiting</p>
<script>document.querySelector('button').onclick = () => {
  alert('Hello');
  const yes = confirm('Delete everything?'), name = prompt('Your name?', 'Ana');
  document.getElementById('out').textContent = `went on, ${yes}, ${name}`;
};</script>"#;
    let package = zip(
        &[
            ("AndroidManifest.xml", b"x"),
            ("classes.dex", b"x"),
            ("assets/www/index.html", page.as_bytes()),
        ],
        true,
    );
    let Some(mut app) = open(package) else {
        return;
    };
    done(
        &mut app,
        json!([
            {"type": "tap", "query": {"label": "Go"}},
            {"type": "wait", "contains": "went on, false, null"},
        ]),
    );
}

/// Chrome and its folder go when the app is closed, and what a killed program
/// left goes when the next one opens.
#[test]
fn nothing_is_left_behind() {
    let temp = env::temp_dir();
    let ours = |id: u32| {
        let start = format!("surface-webview-{id}-");
        let all = temp.read_dir().unwrap().flatten();
        all.filter(|entry| entry.file_name().to_string_lossy().starts_with(&start))
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    };
    // The number of a program that has ended.
    let mut ended = Command::new("true").spawn().unwrap();
    ended.wait().unwrap();
    let old = temp.join(format!("surface-webview-{}-00", ended.id()));
    std::fs::create_dir_all(old.join("Default")).unwrap();
    let kept = temp.join("surface-webview-notes");
    std::fs::create_dir_all(&kept).unwrap();

    let before = ours(std::process::id());
    let app = open(apk(&[]));
    if let Some(app) = app {
        assert!(!old.exists(), "a dead program's folder is removed");
        let mut new = ours(std::process::id());
        new.retain(|folder| !before.contains(folder));
        let running = |folder: &Path| {
            let all = Command::new("ps")
                .args(["-axo", "command"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&all.stdout).contains(folder.to_str().unwrap())
        };
        // Other tests may have opened theirs in the meantime.
        assert!(!new.is_empty() && new.iter().any(|folder| running(folder)));
        drop(app);
        let gone = |folder: &std::path::PathBuf| !folder.exists() && !running(folder);
        let until = Instant::now() + Duration::from_secs(5);
        while !new.iter().any(gone) {
            assert!(Instant::now() < until, "still there: {new:?}");
            sleep(Duration::from_millis(50));
        }
    } else {
        std::fs::remove_dir_all(&old).unwrap();
    }
    assert!(kept.exists(), "a folder that only looks alike stays");
    std::fs::remove_dir(kept).unwrap();
}

const PLIST: &str = r#"<?xml version="1.0"?><plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Shop</string><key>CFBundleName</key><string>Corner shop</string>
<key>CFBundleShortVersionString</key><string>1.2</string></dict></plist>"#;

#[test]
fn an_iphone_app_tells_its_name_and_version() {
    let app = |folder: &str| {
        let page = format!("Payload/Shop.app/{folder}/index.html");
        zip(
            &[
                ("Payload/Shop.app/Info.plist", PLIST.as_bytes()),
                ("Payload/Shop.app/Shop", b"x"),
                (&page, b"<p>Hi</p>"),
            ],
            false,
        )
    };
    let package = Package::detect(app("www")).unwrap().unwrap();
    let info = json!({"platform": "ios", "name": "Corner shop", "id": "", "version": "1.2", "engine": "WebView"});
    assert_eq!(package.info, info);
    assert!(Package::detect(app("pages")).unwrap().is_none());
}

#[test]
fn files_come_only_from_the_web_folder() {
    let package = Package::detect(apk(&[("assets/secret.txt", b"no")]));
    let package = package.unwrap().unwrap();
    let get = |url: &str, page| {
        let asset = package.asset(&format!("https://surface-app.invalid/{url}"), page);
        asset.unwrap().map(|(kind, _)| kind)
    };
    assert_eq!(get("", false), Some("text/html"));
    assert_eq!(get("app.js?v=1#x", false), Some("text/javascript"));
    for outside in [
        "../secret.txt",
        "%2e%2e/secret.txt",
        "a/../../secret.txt",
        "..\\secret.txt",
        "/app.js",
    ] {
        assert_eq!(get(outside, true), None, "{outside}");
    }
    // The app makes its pages itself, so a page that is no file is its first one.
    assert_eq!(
        (get("cart/7", true), get("cart/7", false)),
        (Some("text/html"), None)
    );
    let other = package.asset("https://surface-app.invalid.example/app.js", true);
    assert!(other.unwrap().is_none());
}

#[test]
fn a_damaged_package_is_refused_and_another_kind_is_not_a_web_app() {
    let refused = |data: Vec<u8>, why: &str| match Package::detect(data) {
        Err(fault) => assert_eq!(fault.status, 400, "{why}: {fault}"),
        Ok(_) => panic!("{why} was accepted"),
    };
    let whole = apk(&[]);
    refused(b"PK invalid archive".to_vec(), "no file list");
    refused(whole[..whole.len() / 2].to_vec(), "half a file");
    refused(
        zip(&[("Payload/A.app/Info.plist", b"junk")], false),
        "a bad plist",
    );
    refused(
        zip(&[("Payload/A.app/Info.plist", PLIST.as_bytes())], false),
        "an app without its program",
    );
    refused(
        zip(
            &[
                ("AndroidManifest.xml", b"x"),
                ("classes.dex", b"x"),
                ("assets/capacitor.config.json", b"[]"),
                ("assets/www/index.html", b"x"),
            ],
            true,
        ),
        "bad settings",
    );
    // A file whose content was changed is found out when it is read.
    let mut changed = zip(
        &[
            ("AndroidManifest.xml", b"x"),
            ("classes.dex", b"x"),
            ("assets/www/index.html", b"hello"),
        ],
        false,
    );
    let at = changed
        .windows(5)
        .position(|five| five == b"hello")
        .unwrap();
    changed[at] = b'j';
    let package = Package::detect(changed).unwrap().unwrap();
    assert!(package.asset("https://surface-app.invalid/", true).is_err());

    assert!(Package::detect(b"dex\n035".to_vec()).unwrap().is_none());
    let native = zip(
        &[("AndroidManifest.xml", b"x"), ("classes.dex", b"x")],
        true,
    );
    assert!(Package::detect(native).unwrap().is_none());
}
