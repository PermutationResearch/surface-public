//! Changes to the phone itself that a test needs and a finger is slow at:
//! an app's permissions, the place the phone says it is at, dark mode, the
//! size of text, which way up the screen is, an app's saved data,
//! identity properties, and per-instance network exit.
//!
//! Each is one action. This file turns the action into the line to run and
//! reads the answer; the phone runs it like any other action, so the claim on
//! the phone, the log and the counts all apply.

use serde_json::Value;

use crate::adb::quote;
use crate::record::word;

/// One change, ready to run.
#[derive(Debug, PartialEq)]
pub struct Step {
    /// What the phone shows it is doing.
    pub doing: String,
    pub line: String,
    /// The line is for the emulator itself, not for the phone's shell.
    pub console: bool,
    /// What to answer when it worked.
    pub done: String,
}

/// The step for this action, or `None` when its type is not one of these.
pub fn step(value: &Value) -> Option<Result<Step, String>> {
    Some(match word(value, "type") {
        "permission" => permission(value),
        "location" => location(value),
        "display" => display(value),
        "erase_app" => erase(value),
        "identity" => identity(value),
        "network" => network(value),
        _ => return None,
    })
}

/// Short names for the permissions people mean, each with all its parts.
const GROUPS: [(&str, &[&str]); 10] = [
    ("camera", &["CAMERA"]),
    ("microphone", &["RECORD_AUDIO"]),
    (
        "location",
        &["ACCESS_FINE_LOCATION", "ACCESS_COARSE_LOCATION"],
    ),
    ("contacts", &["READ_CONTACTS", "WRITE_CONTACTS"]),
    ("calendar", &["READ_CALENDAR", "WRITE_CALENDAR"]),
    ("notifications", &["POST_NOTIFICATIONS"]),
    (
        "photos",
        &[
            "READ_MEDIA_IMAGES",
            "READ_MEDIA_VIDEO",
            "READ_EXTERNAL_STORAGE",
        ],
    ),
    (
        "bluetooth",
        &["BLUETOOTH_CONNECT", "BLUETOOTH_SCAN", "BLUETOOTH_ADVERTISE"],
    ),
    ("phone", &["READ_PHONE_STATE", "CALL_PHONE"]),
    ("sms", &["READ_SMS", "SEND_SMS", "RECEIVE_SMS"]),
];

/// What the line prints for an app the phone does not have.
const MISSING: &str = "'Unknown package'";

fn plain(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

fn app_of(value: &Value, action: &str) -> Result<String, String> {
    let app = word(value, "app");
    if plain(app) && app.contains('.') {
        Ok(app.into())
    } else {
        Err(format!(
            "{action} needs app, a package name such as org.example.app"
        ))
    }
}

fn permission(value: &Value) -> Result<Step, String> {
    let app = app_of(value, "permission")?;
    let name = word(value, "permission");
    let Some(allow) = value.get("allow").and_then(Value::as_bool) else {
        return Err("permission needs allow, true or false".into());
    };
    let parts: Vec<String> = match GROUPS.iter().find(|(short, _)| *short == name) {
        Some((_, parts)) => parts
            .iter()
            .map(|part| format!("android.permission.{part}"))
            .collect(),
        None if plain(name) && name.contains('.') => vec![name.into()],
        None => {
            let known: Vec<&str> = GROUPS.iter().map(|(short, _)| *short).collect();
            return Err(format!(
                "unknown permission {name}: use {} or a full name such as android.permission.CAMERA",
                known.join(", ")
            ));
        }
    };
    let verb = if allow { "grant" } else { "revoke" };
    // An app need not ask for every part, so one that takes is enough. The
    // shell stays open between actions, so the counters start again each time.
    // Android answers nothing at all for an app it does not have, so ask first.
    let app = quote(&app);
    let line = format!(
        "if pm path {app} >/dev/null 2>&1; then n=0; e=; for p in {}; do o=$(pm {verb} {app} $p 2>&1); if [ -z \"$o\" ]; then n=$((n+1)); else e=$o; fi; done; echo \"changed=$n\"; echo \"$e\"; else echo changed=0; echo {MISSING}; fi",
        parts.join(" ")
    );
    Ok(Step {
        doing: format!("{} {name}", if allow { "Allowing" } else { "Taking away" }),
        line,
        console: false,
        done: if allow {
            format!("{name} allowed")
        } else {
            // Android does this itself, and an agent should expect it.
            format!("{name} taken away, and Android closed the app")
        },
    })
}

fn location(value: &Value) -> Result<Step, String> {
    let number = |name: &str, most: f64| {
        value
            .get(name)
            .and_then(Value::as_f64)
            .filter(|n| n.abs() <= most)
            .ok_or("location needs lat, -90 to 90, and lon, -180 to 180".to_string())
    };
    let (lat, lon) = (number("lat", 90.0)?, number("lon", 180.0)?);
    Ok(Step {
        doing: "Setting the place".into(),
        // The emulator takes the longitude first.
        line: format!("geo fix {lon} {lat}"),
        console: true,
        done: format!("the phone is at {lat}, {lon}"),
    })
}

fn display(value: &Value) -> Result<Step, String> {
    let mut lines = Vec::new();
    let mut done = Vec::new();
    if let Some(dark) = value.get("dark") {
        let dark = dark.as_bool().ok_or("dark is true or false")?;
        lines.push(format!(
            "cmd uimode night {} 2>&1",
            if dark { "yes" } else { "no" }
        ));
        done.push(format!("dark mode {}", if dark { "on" } else { "off" }));
    }
    if let Some(scale) = value.get("font_scale") {
        let scale = scale
            .as_f64()
            .filter(|scale| (0.85..=2.0).contains(scale))
            .ok_or("font_scale is a number from 0.85 to 2, and 1 is the usual size")?;
        lines.push(format!("settings put system font_scale {scale} 2>&1"));
        done.push(format!("text size {scale}"));
    }
    if value.get("rotation").is_some() {
        // The setting alone does not turn the screen on Android 14; this does.
        let turn = match word(value, "rotation") {
            "portrait" => "lock 0",
            "landscape" => "lock 1",
            "auto" => "free",
            _ => return Err("rotation is portrait, landscape or auto".into()),
        };
        lines.push(format!("wm user-rotation {turn} 2>&1"));
        done.push(format!("rotation {}", word(value, "rotation")));
    }
    if lines.is_empty() {
        return Err("display needs dark, font_scale or rotation".into());
    }
    Ok(Step {
        doing: "Changing the display".into(),
        line: lines.join("; "),
        console: false,
        done: done.join(", "),
    })
}

fn erase(value: &Value) -> Result<Step, String> {
    let app = app_of(value, "erase_app")?;
    if value.get("sure") != Some(&Value::Bool(true)) {
        return Err(format!(
            "erase_app deletes everything {app} has saved on this phone, its sign-in too, and that cannot be undone: send \"sure\": true to do it"
        ));
    }
    Ok(Step {
        doing: format!("Erasing the data of {app}"),
        line: format!(
            "if pm path {0} >/dev/null 2>&1; then pm clear {0} 2>&1; else echo {MISSING}; fi",
            quote(&app)
        ),
        console: false,
        done: format!("{app} is as it was when first installed"),
    })
}

fn identity(value: &Value) -> Result<Step, String> {
    let mut lines = Vec::new();
    let mut done = Vec::new();

    if let Some(model) = value.get("model").and_then(Value::as_str) {
        if !plain(model) {
            return Err("identity model must be plain".into());
        }
        lines.push(format!("setprop ro.product.model {model}"));
        done.push(format!("model {model}"));
    }
    if let Some(brand) = value.get("brand").and_then(Value::as_str) {
        if !plain(brand) {
            return Err("identity brand must be plain".into());
        }
        lines.push(format!("setprop ro.product.brand {brand}"));
        done.push(format!("brand {brand}"));
    }
    if let Some(device) = value.get("device").and_then(Value::as_str) {
        if !plain(device) {
            return Err("identity device must be plain".into());
        }
        lines.push(format!("setprop ro.product.device {device}"));
        done.push(format!("device {device}"));
    }
    if let Some(name) = value.get("name").and_then(Value::as_str) {
        if !plain(name) {
            return Err("identity name must be plain".into());
        }
        lines.push(format!("settings put global device_name {name}"));
        lines.push(format!("settings put secure bluetooth_name {name}"));
        done.push(format!("name {name}"));
    }

    if lines.is_empty() {
        return Err("identity needs model, brand, device or name".into());
    }

    Ok(Step {
        doing: "Setting identity".into(),
        line: lines.join("; "),
        console: false,
        done: done.join(", "),
    })
}

fn network(value: &Value) -> Result<Step, String> {
    let proxy = word(value, "proxy");
    if proxy.is_empty() {
        return Err("needs proxy".into());
    }
    if proxy.contains(|c: char| {
        c == ';' || c == '&' || c == '|' || c == '`' || c == '$' || c == '\n' || c == '\''
    }) {
        return Err("proxy may only be host:port".into());
    }

    let rotate = value
        .get("rotate")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let line = if rotate {
        // Dedicated 5G rotation: toggle mobile data so the carrier hands out a new IP.
        // Keep the proxy string for the exit that comes back.
        format!(
            "svc data disable; sleep 2; svc data enable; settings put global http_proxy {proxy}"
        )
    } else {
        format!("settings put global http_proxy {proxy}")
    };

    Ok(Step {
        doing: if rotate {
            format!("rotate and set proxy {proxy}")
        } else {
            format!("set proxy {proxy}")
        },
        line,
        console: false,
        done: if rotate {
            format!("rotated, proxy {proxy}")
        } else {
            format!("proxy {proxy}")
        },
    })
}

/// Whether the phone did it, from what the line printed.
pub fn check(action: &str, out: &str) -> Result<(), String> {
    let out = out.trim();
    let reason = |out: &str| {
        if out.contains("Unknown package") || out.contains("not installed") {
            "that app is not installed on this phone".to_string()
        } else if out.contains("has not requested permission") {
            "the app does not ask for that permission".into()
        } else if out.contains("not a changeable permission type") {
            "Android does not let that permission be changed by hand".into()
        } else {
            let last = out.lines().rfind(|line| !line.trim().is_empty());
            format!("the phone refused: {}", last.unwrap_or("it gave no reason"))
        }
    };
    match action {
        "permission" => match out.lines().find_map(|line| line.strip_prefix("changed=")) {
            Some("0") | None => Err(reason(out)),
            Some(_) => Ok(()),
        },
        "location" if out.contains("OK") => Ok(()),
        "erase_app" if out.contains("Success") => Ok(()),
        "display" | "identity" | "network"
            if !["Exception", "Error", "Failure"]
                .iter()
                .any(|bad| out.contains(bad)) =>
        {
            Ok(())
        }
        _ => Err(reason(out)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn made(value: Value) -> Step {
        step(&value).expect("a control").expect("a valid one")
    }

    fn refused(value: Value) -> String {
        step(&value).expect("a control").expect_err("refused")
    }

    #[test]
    fn a_short_permission_name_covers_all_its_parts() {
        let step = made(
            json!({"type": "permission", "app": "org.chat", "permission": "location", "allow": true}),
        );
        assert!(step.line.contains("for p in android.permission.ACCESS_FINE_LOCATION android.permission.ACCESS_COARSE_LOCATION;"));
        assert!(step.line.contains("pm grant 'org.chat' $p"));
        assert!(step
            .line
            .starts_with("if pm path 'org.chat' >/dev/null 2>&1; then n=0; e=;"));
        assert!(step
            .line
            .ends_with("else echo changed=0; echo 'Unknown package'; fi"));
        assert_eq!(step.done, "location allowed");

        let step = made(
            json!({"type": "permission", "app": "org.chat", "permission": "android.permission.CAMERA", "allow": false}),
        );
        assert!(step.line.contains("for p in android.permission.CAMERA;"));
        assert!(step.line.contains("pm revoke 'org.chat' $p"));
    }

    #[test]
    fn a_wrong_control_is_refused_before_anything_runs() {
        for (value, reason) in [
            (
                json!({"type": "permission", "permission": "camera", "allow": true}),
                "needs app",
            ),
            (
                json!({"type": "permission", "app": "org.chat; reboot", "permission": "camera", "allow": true}),
                "needs app",
            ),
            (
                json!({"type": "permission", "app": "org.chat", "permission": "camera"}),
                "needs allow",
            ),
            (
                json!({"type": "permission", "app": "org.chat", "permission": "x; reboot", "allow": true}),
                "unknown permission",
            ),
            (
                json!({"type": "location", "lat": 91, "lon": 0}),
                "needs lat",
            ),
            (json!({"type": "location", "lat": 45}), "needs lat"),
            (json!({"type": "display"}), "needs dark"),
            (json!({"type": "display", "font_scale": 5}), "0.85 to 2"),
            (
                json!({"type": "display", "rotation": "sideways"}),
                "portrait, landscape or auto",
            ),
            (json!({"type": "display", "dark": "yes"}), "true or false"),
            (
                json!({"type": "erase_app", "app": "org.chat"}),
                "cannot be undone",
            ),
            (
                json!({"type": "erase_app", "app": "org.chat", "sure": "true"}),
                "cannot be undone",
            ),
            (json!({"type": "identity"}), "needs model"),
            (json!({"type": "network"}), "needs proxy"),
        ] {
            let said = refused(value.clone());
            assert!(said.contains(reason), "{value}: {said}");
        }
        assert!(step(&json!({"type": "tap"})).is_none());
    }

    #[test]
    fn the_place_goes_to_the_emulator_with_the_longitude_first() {
        let step = made(json!({"type": "location", "lat": 45.5, "lon": -73.57}));
        assert_eq!(
            (step.line.as_str(), step.console),
            ("geo fix -73.57 45.5", true)
        );
    }

    #[test]
    fn display_changes_can_go_together() {
        let step = made(
            json!({"type": "display", "dark": true, "font_scale": 1.3, "rotation": "landscape"}),
        );
        assert_eq!(
            step.line,
            "cmd uimode night yes 2>&1; settings put system font_scale 1.3 2>&1; wm user-rotation lock 1 2>&1"
        );
        assert_eq!(step.done, "dark mode on, text size 1.3, rotation landscape");
    }

    #[test]
    fn erasing_needs_to_be_meant() {
        let step = made(json!({"type": "erase_app", "app": "org.chat", "sure": true}));
        assert!(step
            .line
            .ends_with("then pm clear 'org.chat' 2>&1; else echo 'Unknown package'; fi"));
    }

    #[test]
    fn network_sets_proxy() {
        let step = made(json!({"type": "network", "proxy": "127.0.0.1:8080"}));
        assert_eq!(step.line, "settings put global http_proxy 127.0.0.1:8080");
        assert_eq!(step.done, "proxy 127.0.0.1:8080");
    }

    #[test]
    fn the_phones_answer_says_whether_it_worked() {
        assert!(check("permission", "changed=2\n").is_ok());
        assert!(check("permission", "changed=1\njava.lang.SecurityException: Package org.chat has not requested permission android.permission.ACCESS_COARSE_LOCATION").is_ok());
        for (out, reason) in [
            (
                "changed=0\nException: Unknown package: org.chat",
                "not installed",
            ),
            (
                "changed=0\nSecurityException: Package org.chat has not requested permission x",
                "does not ask",
            ),
            (
                "changed=0\nPermission x is not a changeable permission type",
                "by hand",
            ),
            ("", "refused"),
        ] {
            let said = check("permission", out).unwrap_err();
            assert!(said.contains(reason), "{out}: {said}");
        }
        assert!(check("location", "OK\n").is_ok());
        assert!(check("location", "KO: unknown command").is_err());
        assert!(check("erase_app", "Success").is_ok());
        assert!(check("erase_app", "Failed")
            .unwrap_err()
            .contains("refused: Failed"));
        assert!(check("erase_app", "Unknown package")
            .unwrap_err()
            .contains("not installed"));
        assert!(check("display", "Night mode: yes").is_ok());
        assert!(check("display", "Exception occurred while executing 'put'").is_err());
        assert!(check("identity", "").is_ok());
        assert!(check("network", "").is_ok());
        assert!(check("identity", "Exception").is_err());
    }

    #[test]
    fn identity_sets_properties() {
        let step = made(
            json!({"type": "identity", "model": "Pixel_7", "brand": "google", "name": "TestPhone"}),
        );
        assert!(step.line.contains("setprop ro.product.model Pixel_7"));
        assert!(step.line.contains("setprop ro.product.brand google"));
        assert!(step
            .line
            .contains("settings put global device_name TestPhone"));
        assert_eq!(step.done, "model Pixel_7, brand google, name TestPhone");
    }
}
