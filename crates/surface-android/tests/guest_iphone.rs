//! An iPhone that QEMU runs, on Windows or Linux. A stand-in answers as QEMU and
//! vphoned do, and refuses what they refuse, so no iPhone is needed.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use surface_android::{adb::Adb, Phones};

#[derive(Default)]
struct Asked {
    calls: Mutex<Vec<(String, Value)>>,
    files: Mutex<Vec<(String, Vec<u8>)>>,
    locked: AtomicBool,
    /// iOS starts after QEMU, which until then has nobody to pass on to.
    booting: AtomicBool,
    /// Not every display can be read without loss.
    only_jpeg: AtomicBool,
}

fn base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

fn answer(asked: &Asked, method: &str, params: &Value) -> Result<Value, &'static str> {
    Ok(match method {
        "device.info" => json!({"ios_version": "27.0.1", "screen": {"width": 30, "height": 60},
            "lock": {"locked": asked.locked.load(Ordering::SeqCst), "screen_off": false, "passcode_enabled": false}}),
        "display.capture_active" if asked.only_jpeg.load(Ordering::SeqCst) => {
            return Err("the display has no identity")
        }
        "display.capture_active" => {
            let clear = surface_core::Color::rgb(200, 30, 30);
            json!({"base64": base64(&surface_core::encode_png(&surface_core::Frame::new(60, 120, clear)))})
        }
        "screen.screenshot" => {
            json!({"data": base64(include_bytes!("screen.jpg")), "mime_type": "image/jpeg"})
        }
        "apps.foreground" => json!({"bundle_id": "com.apple.Preferences"}),
        "ui.tree" => json!({"elements": [
            {"label": "General", "role": "button", "frame": {"x": 5, "y": 10, "width": 20, "height": 10}},
            {"label": "Search", "role": "textfield", "placeholder": "Search", "value": "",
             "frame": {"x": 5, "y": 30, "width": 20, "height": 10}}]}),
        "screen.unlock" => {
            asked.locked.store(false, Ordering::SeqCst);
            json!({})
        }
        "apps.launch" if asked.locked.load(Ordering::SeqCst) => return Err("the phone is locked"),
        "input.type" if params["text"] == "secret" => return Err("cannot type secret"),
        "apps.install" => return Err("the app is encrypted"),
        "input.tap" | "input.swipe" | "input.type" | "input.key" | "input.button"
        | "apps.launch" | "files.remove" => json!({}),
        _ => return Err("unknown method"),
    })
}

fn serve(stream: TcpStream, asked: &Asked) -> std::io::Result<()> {
    let mut from = BufReader::new(stream.try_clone()?);
    let mut to = stream;
    let mut line = String::new();
    from.read_line(&mut line)?;
    if line != "CONNECT 1339\n" || asked.booting.load(Ordering::SeqCst) {
        return Ok(());
    }
    to.write_all(b"OK 1073741824\n")?;
    let mut head = Vec::new();
    loop {
        line.clear();
        // Surface also connects only to see whether somebody is there.
        if from.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line == "\r\n" {
            break;
        }
        head.push(line.trim_end().to_ascii_lowercase());
    }
    let has = |field: &str| head.iter().any(|line| line == field);
    let size = head
        .iter()
        .find_map(|line| line.strip_prefix("content-length: "));
    let mut body = vec![0; size.unwrap().parse().unwrap()];
    from.read_exact(&mut body)?;
    // As the real one: a browser's request is refused, and so is another host's.
    assert!(has("host: localhost") && !head.iter().any(|line| line.starts_with("origin")));
    let reply = if let Some(path) = head[0].strip_prefix("put /v1/files/content?path=") {
        let path = path.split(' ').next().unwrap().to_owned();
        asked.files.lock().unwrap().push((path, body));
        Ok(json!({}))
    } else {
        assert_eq!(head[0], "post /v1/rpc http/1.1");
        assert!(has("content-type: application/json"));
        let request: Value = serde_json::from_slice(&body).unwrap();
        let method = request["method"].as_str().unwrap().to_owned();
        let reply = answer(asked, &method, &request["params"]);
        asked
            .calls
            .lock()
            .unwrap()
            .push((method, request["params"].clone()));
        reply
    };
    let (status, reply) = match reply {
        Ok(result) => (
            "200 OK",
            json!({"type": "response", "id": 1, "result": result}),
        ),
        Err(why) => (
            "400 Bad Request",
            json!({"type": "response", "id": 1, "error": {"code": "failed", "message": why}}),
        ),
    };
    let reply = reply.to_string();
    write!(
        to,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\ncontent-length: {}\r\n\r\n{reply}",
        reply.len()
    )?;
    // QEMU leaves the connection open after the reply.
    let _ = from.read(&mut [0]);
    Ok(())
}

/// One test, as the setting is one for the whole program.
#[test]
fn an_iphone_that_qemu_runs_is_driven_like_any_other_phone() {
    let asked = Arc::new(Asked::default());
    asked.locked.store(true, Ordering::SeqCst);
    asked.booting.store(true, Ordering::SeqCst);
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    let there = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in door.incoming().flatten() {
            let asked = Arc::clone(&there);
            std::thread::spawn(move || serve(stream, &asked));
        }
    });
    std::env::set_var("SURFACE_IPHONES", format!("Shop={port}, Gone=127.0.0.1:1"));
    let phones = Phones::new(Adb::new("off"), None);
    let calls = |method: &str| {
        let all = asked.calls.lock().unwrap();
        let of = all.iter().filter(|(name, _)| name == method);
        of.map(|(_, params)| params.clone()).collect::<Vec<_>>()
    };

    // QEMU answers before iOS does.
    phones.look();
    assert!(phones.get("ios-vm-Shop").is_none());
    assert!(phones.summary()["problem"]
        .as_str()
        .unwrap()
        .contains("Waiting for the iPhone Shop"));
    asked.booting.store(false, Ordering::SeqCst);

    let began = Instant::now();
    phones.look();
    let phone = phones.get("ios-vm-Shop").expect("the phone is found");
    let problem = phones.summary()["problem"].to_string();
    assert!(
        problem.contains("Gone") && !problem.contains("Shop"),
        "{problem}"
    );
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "one that is off holds nothing up"
    );
    assert_eq!(phone.summary()["name"], "Shop");
    assert!(phones.get("ios-vm-Gone").is_none());

    // Pictures are in pixels, two for each of the phone's points.
    let png = |bytes: Vec<u8>| surface_core::decode_png(&bytes).unwrap();
    let exact = png(phone.screenshot().unwrap());
    assert_eq!(
        (exact.width, exact.height, &exact.pixels[..3]),
        (60, 120, &[200, 30, 30][..])
    );
    asked.only_jpeg.store(true, Ordering::SeqCst);
    let near = png(phone.screenshot().unwrap());
    assert_eq!((near.width, near.height), (60, 120));
    assert!(
        near.pixels[0] > 170 && near.pixels[1] < 70,
        "{:?}",
        &near.pixels[..4]
    );

    let done = |value: Value| {
        let out = phone.act(&value);
        assert_eq!(out["ok"], true, "{value}: {out}");
    };
    done(json!({"type": "tap", "query": {"label": "General"}}));
    assert_eq!(calls("input.tap"), [json!({"x": 15.0, "y": 15.0})]);
    done(json!({"type": "home"}));
    assert_eq!(calls("input.button"), [json!({"name": "home"})]);
    // The lock screen is left first.
    done(json!({"type": "open", "app": "com.apple.Preferences"}));
    assert_eq!(
        calls("apps.launch"),
        [json!({"bundle_id": "com.apple.Preferences"})]
    );
    assert_eq!(calls("screen.unlock").len(), 1);

    // What was typed is not repeated when it is refused.
    let out = phone.act(&json!({"type": "type", "text": "secret", "query": {"label": "Search"}}));
    assert_eq!(out["ok"], false, "{out}");
    assert!(!calls("input.type").is_empty(), "{out}");
    let said = out["detail"].as_str().unwrap();
    assert!(
        said.contains("refused input.type") && !said.contains("cannot type"),
        "{said}"
    );

    // An app is copied to the phone, and removed when it cannot be installed.
    let ipa = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tiny.ipa");
    let out = phone.install("org.surface.tiny", &ipa, &json!({}));
    assert!(
        out["detail"]
            .as_str()
            .unwrap()
            .contains("the app is encrypted"),
        "{out}"
    );
    let there = "/private/var/tmp/surface-tiny.ipa";
    assert_eq!(
        *asked.files.lock().unwrap(),
        [(there.to_owned(), std::fs::read(&ipa).unwrap())]
    );
    assert_eq!(calls("apps.install"), [json!({"path": there})]);
    assert_eq!(calls("files.remove"), [json!({"path": there})]);

    // One that stops leaves the list, and comes back.
    asked.booting.store(true, Ordering::SeqCst);
    phones.look();
    assert!(phones.get("ios-vm-Shop").is_none());
    asked.booting.store(false, Ordering::SeqCst);
    phones.look();
    assert!(phones.get("ios-vm-Shop").is_some());
}
