//! Routes for real Android phones. They wait for the phone, never for a session.
use crate::server::{ApiError, Response, Result};
use serde_json::{json, Value};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
    thread,
};
use surface_android::{Phones, Start};

fn ok(value: Value) -> Response {
    (200, "application/json", value.to_string().into_bytes())
}

/// What follows `/v1/devices` in a path, or None for any other path.
pub fn parts(path: &str) -> Option<Vec<&str>> {
    let path = path.split('?').next().unwrap_or(path);
    let rest = path.strip_prefix("/v1/devices")?;
    (rest.is_empty() || rest.starts_with('/'))
        .then(|| rest.split('/').filter(|part| !part.is_empty()).collect())
}

pub fn route(phones: &Phones, method: &str, parts: &[&str], body: &[u8]) -> Result<Response> {
    let Some((serial, rest)) = parts.split_first() else {
        return match method {
            "GET" => Ok(ok(phones.summary())),
            _ => Err(ApiError::missing()),
        };
    };
    let value: Value = if method == "POST" {
        serde_json::from_slice(body).map_err(ApiError::bad)?
    } else {
        Value::Null
    };
    if (method, parts) == ("POST", &["claim"]) {
        let claimed = phones.claim(&value).map_err(|why| ApiError(409, why))?;
        return Ok(ok(claimed));
    }
    if (method, parts) == ("POST", &["actions"]) {
        return Ok(ok(phones.act_together(&value).map_err(ApiError::bad)?));
    }
    if (method, rest) == ("POST", &["release"]) {
        let agent = value["agent"].as_str().unwrap_or_default();
        return match phones.release(serial, agent) {
            true => Ok(ok(json!({"ok": true}))),
            false if phones.get(serial).is_some() => {
                Err(ApiError(409, "another agent has this phone".into()))
            }
            false => Err(ApiError::missing()),
        };
    }
    let phone = phones.get(serial).ok_or_else(ApiError::missing)?;
    Ok(match (method, rest) {
        ("GET", []) => ok(phone.summary()),
        ("GET", ["tree"]) => {
            let layers = phone.layers().map_err(ApiError::bad)?;
            ok(json!({"layers": layers.json()}))
        }
        ("GET", ["look"]) => ok(phone.look().map_err(ApiError::bad)?),
        ("GET", ["slim"]) => ok(phone.slim_status().map_err(ApiError::bad)?),
        ("POST", ["slim"]) if value["on"] == false => ok(phone.unslim().map_err(ApiError::bad)?),
        ("POST", ["slim"]) => ok(phone.slim(&value).map_err(ApiError::bad)?),
        ("POST", ["stop"]) => {
            phones.stop(serial).map_err(ApiError::bad)?;
            ok(json!({"ok": true}))
        }
        ("GET", ["screenshot.png"]) => {
            let png = phone.screenshot().map_err(ApiError::bad)?;
            (200, "image/png", png)
        }
        ("GET", ["log"]) => ok(phone.log()),
        ("GET", ["crashes"]) => ok(phone.crashes().map_err(ApiError::bad)?),
        ("POST", ["crashes"]) => {
            let name = value["name"].as_str().unwrap_or_default();
            ok(phone.crash(name).map_err(ApiError::bad)?)
        }
        ("POST", ["system-log"]) => ok(phone.system_log(&value).map_err(ApiError::bad)?),
        ("GET", ["notes"]) => ok(phone.notes()),
        ("POST", ["actions"]) => {
            let out = phone.act(&value);
            phone.picture_failure(&out);
            ok(out)
        }
        ("POST", ["gave-up"]) => ok(phone.gave_up(&value).map_err(ApiError::bad)?),
        ("GET", ["failures", name]) => {
            let step = name.strip_suffix(".png").and_then(|step| step.parse().ok());
            let png = step.and_then(|step| phone.failure(step));
            (200, "image/png", png.ok_or_else(ApiError::missing)?)
        }
        ("POST", ["restart"]) => ok(phone.restart().map_err(ApiError::bad)?),
        ("POST", ["notes"]) => ok(phone.add_note(&value).map_err(ApiError::bad)?),
        ("POST", ["notes", id]) => {
            let id = id.parse().map_err(|_| ApiError::missing())?;
            ok(phone.update_note(id, &value).map_err(ApiError::bad)?)
        }
        _ => return Err(ApiError::missing()),
    })
}

/// The phones made on this computer: `GET /v1/phones` lists them, a POST with a
/// name starts one. A start the computer has no memory for is held until it
/// has, and the reply says what it waits for. `cancel` takes it out again, `stop`
/// turns it off, and `copy` makes a new phone from the one named.
pub fn computer(phones: &Phones, method: &str, body: &[u8]) -> Result<Response> {
    match method {
        "GET" => Ok(ok(phones.computer().map_err(ApiError::bad)?)),
        "POST" => {
            let value: Value = serde_json::from_slice(body).map_err(ApiError::bad)?;
            if value["cancel"] == true {
                let name = value["name"].as_str().unwrap_or_default();
                phones.cancel(name).map_err(ApiError::bad)?;
                return Ok(ok(json!({"ok": true})));
            }
            if value["stop"] == true {
                let name = value["name"].as_str().unwrap_or_default();
                phones.stop(name).map_err(ApiError::bad)?;
                return Ok(ok(json!({"ok": true})));
            }
            if let Some(from) = value["copy"].as_str() {
                let to = value["name"].as_str().unwrap_or_default();
                let name = phones.copy(from, to).map_err(ApiError::bad)?;
                return Ok(ok(json!({"ok": true, "name": name})));
            }
            Ok(ok(match phones.start(&value).map_err(ApiError::bad)? {
                Start::Now => json!({"ok": true}),
                Start::Waiting(why) => json!({"ok": true, "waiting": why}),
            }))
        }
        _ => Err(ApiError::missing()),
    }
}

/// Steps kept under a name: `GET /v1/procedures` lists them, a POST keeps one,
/// and a POST to `/NAME/run` does one on `phones`.
pub fn procedures(phones: &Phones, method: &str, rest: &str, body: &[u8]) -> Result<Response> {
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    let value = || serde_json::from_slice::<Value>(body).map_err(ApiError::bad);
    Ok(ok(match (method, parts.as_slice()) {
        ("GET", []) => phones.procedures(),
        ("POST", []) => phones.keep_procedure(&value()?).map_err(ApiError::bad)?,
        ("GET", [name]) => phones.procedure(name).map_err(ApiError::bad)?,
        ("DELETE", [name]) => {
            phones.forget_procedure(name).map_err(ApiError::bad)?;
            json!({"ok": true})
        }
        ("POST", [name, "run"]) => phones
            .run_procedure(name, &value()?)
            .map_err(ApiError::bad)?,
        _ => return Err(ApiError::missing()),
    }))
}

/// Pass a phone's live screen on until the viewer leaves or the phone stops.
pub fn send_video(stream: &mut TcpStream, phones: &Phones, serial: &str) -> Result<()> {
    let phone = phones.get(serial).ok_or_else(ApiError::missing)?;
    let mut recording = phone.video().map_err(ApiError::bad)?;
    let sent = (|| -> io::Result<()> {
        let mut video = recording.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/h264\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n")?;
        let mut viewer = stream.try_clone()?;
        thread::spawn(move || {
            let _ = io::copy(&mut video, &mut viewer);
            let _ = viewer.shutdown(Shutdown::Both);
        });
        // A still screen sends nothing, so watch for the viewer leaving instead.
        stream.set_read_timeout(None)?;
        let _ = stream.read(&mut [0; 16]);
        Ok(())
    })();
    let _ = recording.kill();
    let _ = recording.wait();
    // The reply has begun, so there is nobody left to tell about an error.
    if let Err(err) = sent {
        eprintln!("live screen: {err}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_phone_paths_are_taken() {
        assert_eq!(parts("/v1/devices"), Some(vec![]));
        assert_eq!(parts("/v1/devices/a/tree?x=1"), Some(vec!["a", "tree"]));
        assert_eq!(parts("/v1/devicesx"), None);
        assert_eq!(parts("/v1/sessions"), None);
    }
}
