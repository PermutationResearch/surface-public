//! Optional Magic Scraper bridge. Surface shells out to a pinned local install
//! and keeps saved runs under the data folder.
use crate::server::{ApiError, Result};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::Read,
    net::{IpAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const PIN: &str = include_str!("../../../third_party/magic-scraper.json");
const INSTALL: &str = "Install Magic Scraper with python3 scripts/install-magic-scraper.py";
const TIMEOUT: Duration = Duration::from_secs(180);
const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;

pub fn http(folder: &Path, method: &str, path: &str, body: &[u8]) -> Result<Value> {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let rest = path
        .strip_prefix("/v1/scrape")
        .ok_or_else(ApiError::missing)?
        .trim_start_matches('/');
    match (method, rest) {
        ("GET", "") => Ok(status(folder)),
        ("POST", "") => scrape(folder, body),
        ("POST", "session") => prepare(folder, body),
        ("GET", rest) if rest.starts_with("session/") && rest.matches('/').count() == 1 => {
            inspect_profile(folder, rest.trim_start_matches("session/"))
        }
        ("GET", run) if !run.is_empty() && !run.contains('/') => {
            let section = query_value(query, "section").unwrap_or("records");
            let limit = query_value(query, "limit")
                .unwrap_or("25")
                .parse()
                .map_err(|_| ApiError::bad("limit must be 1 to 100"))?;
            let offset = query_value(query, "offset")
                .unwrap_or("0")
                .parse()
                .map_err(|_| ApiError::bad("offset must be 0 or more"))?;
            read(folder, run, section, limit, offset)
        }
        _ => Err(ApiError::missing()),
    }
}

fn query_value<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then_some(value)
    })
}

pub fn cli(args: &[String], folder: &Path) -> std::result::Result<i32, String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        eprintln!("surface scrape status");
        eprintln!("surface scrape native COMMAND [OPTIONS]  (full local Magic Scraper CLI)");
        eprintln!("surface scrape URL [--allow-private] [--max-pages N] [--render off|auto|always] [--profile NAME]");
        eprintln!("                 [--row CSS] [--field NAME=CSS] [--next-selector CSS] [--required FIELD]");
        eprintln!(
            "surface scrape prepare PROFILE URL --ready-selector CSS [--headed] [--max-seconds N]"
        );
        eprintln!("surface scrape inspect PROFILE");
        eprintln!("surface scrape read RUN_ID [--section records] [--limit N] [--offset N]");
        return Ok(0);
    }
    if args[0] == "native" {
        // Local CLI only. Keep the caller's working directory for exports.
        let binary = program().ok_or(INSTALL)?;
        let (python, helper) = venv_helper(&binary)
            .ok_or("Native commands require the Magic Scraper virtual environment")?;
        let status = Command::new(python)
            .arg("-B")
            .arg(helper)
            .args(args)
            .env("MAGIC_SCRAPER_DATA_DIR", data_dir(folder).map_err(|e| e.1)?)
            .status()
            .map_err(|e| format!("Could not start Magic Scraper: {e}"))?;
        return Ok(status.code().unwrap_or(1));
    }
    if args[0] == "status" {
        let info = status(folder);
        println!(
            "{}",
            serde_json::to_string_pretty(&info).unwrap_or_default()
        );
        return Ok(if info["installed"] == true { 0 } else { 1 });
    }
    if args[0] == "inspect" {
        let profile = args.get(1).ok_or("Name the profile to inspect")?;
        let out = inspect_profile(folder, profile).map_err(|e| e.1)?;
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
        return Ok(0);
    }
    if args[0] == "prepare" {
        let profile = args
            .get(1)
            .ok_or("Name the profile and the page to prepare")?;
        let url = args
            .get(2)
            .ok_or("Name the profile and the page to prepare")?;
        let mut body = json!({"profile": profile, "url": url, "headed": false});
        let mut rest = args.get(3..).unwrap_or(&[]);
        while !rest.is_empty() {
            let flag = rest[0].as_str();
            if flag == "--headed" {
                body["headed"] = json!(true);
                rest = &rest[1..];
                continue;
            }
            let value = rest
                .get(1)
                .ok_or_else(|| format!("Missing value for {flag}"))?;
            match flag {
                "--ready-selector" => body["ready_selector"] = json!(value),
                "--max-seconds" => {
                    body["max_seconds"] = json!(value
                        .parse::<f64>()
                        .map_err(|_| "max_seconds must be 1 to 600")?)
                }
                _ => return Err("Unknown scrape option".into()),
            }
            rest = &rest[2..];
        }
        let out = prepare(folder, body.to_string().as_bytes()).map_err(|e| e.1)?;
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
        return Ok(if out["ok"] == false { 2 } else { 0 });
    }
    if args[0] == "read" {
        let run = args.get(1).ok_or("Name the run to read")?;
        let mut section = "records".to_string();
        let mut limit = 25usize;
        let mut offset = 0usize;
        let mut rest = args.get(2..).unwrap_or(&[]);
        while !rest.is_empty() {
            let flag = rest[0].as_str();
            let value = rest
                .get(1)
                .ok_or_else(|| format!("Missing value for {flag}"))?;
            match flag {
                "--section" => section = value.clone(),
                "--limit" => limit = value.parse().map_err(|_| "limit must be 1 to 100")?,
                "--offset" => offset = value.parse().map_err(|_| "offset must be 0 or more")?,
                _ => return Err("Unknown scrape option".into()),
            }
            rest = &rest[2..];
        }
        let out = read(folder, run, &section, limit, offset).map_err(|e| e.1)?;
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
        return Ok(0);
    }
    let private = args[0] == "--allow-private";
    let args = &args[usize::from(private)..];
    let url = args.first().ok_or("Give an http or https URL")?;
    let mut body = json!({"url": url, "fields": {}, "required": [], "allow_private": private});
    let mut rest = &args[1..];
    while !rest.is_empty() {
        let flag = rest[0].as_str();
        if flag == "--allow-private" {
            body["allow_private"] = json!(true);
            rest = &rest[1..];
            continue;
        }
        let value = rest
            .get(1)
            .ok_or_else(|| format!("Missing value for {flag}"))?;
        match flag {
            "--max-pages" => {
                body["max_pages"] = json!(value
                    .parse::<u64>()
                    .map_err(|_| "max_pages must be 1 to 20")?)
            }
            "--render" => body["render"] = json!(value),
            "--row" => body["row"] = json!(value),
            "--next-selector" => body["next_selector"] = json!(value),
            "--required" => body["required"].as_array_mut().unwrap().push(json!(value)),
            "--field" => {
                let (name, css) = value.split_once('=').ok_or("Use --field NAME=CSS")?;
                body["fields"][name] = json!(css);
            }
            "--profile" => body["profile"] = json!(value),
            _ => return Err("Unknown scrape option".into()),
        }
        rest = &rest[2..];
    }
    let out = scrape(folder, body.to_string().as_bytes()).map_err(|e| e.1)?;
    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    Ok(if out["ok"] == true { 0 } else { 2 })
}

fn status(folder: &Path) -> Value {
    let pin: Value = serde_json::from_str(PIN).unwrap_or(json!({}));
    let data = data_dir(folder).ok();
    match program() {
        None => {
            json!({"installed": false, "pin": pin, "data": data, "program": null, "detail": INSTALL})
        }
        Some(binary) => {
            let mut info = json!({"installed": true, "pin": pin, "data": data, "program": binary});
            match run_raw(
                &binary,
                &["--version".into()],
                folder,
                Duration::from_secs(15),
            ) {
                Ok((0, out, err)) => {
                    let version = if out.trim().is_empty() { err } else { out };
                    info["version"] = json!(version.trim());
                    if let Ok((0, extras, _)) = run_raw(
                        &binary,
                        &["status-extras".into()],
                        folder,
                        Duration::from_secs(15),
                    ) {
                        if let Ok(Value::Object(values)) = serde_json::from_str(&extras) {
                            info["extras"] = Value::Object(values);
                        }
                    }
                }
                Ok(_) => {
                    info["installed"] = json!(false);
                    info["detail"] = json!("magic-scraper did not report a version");
                }
                Err(why) => {
                    info["installed"] = json!(false);
                    info["detail"] = json!(why);
                }
            }
            info
        }
    }
}

fn scrape(folder: &Path, body: &[u8]) -> Result<Value> {
    let value: Value = serde_json::from_slice(body).map_err(ApiError::bad)?;
    let object = value
        .as_object()
        .ok_or_else(|| ApiError::bad("expected JSON object"))?;
    for key in object.keys() {
        if ![
            "url",
            "allow_private",
            "max_pages",
            "render",
            "row",
            "fields",
            "next_selector",
            "required",
            "profile",
        ]
        .contains(&key.as_str())
        {
            return Err(ApiError::bad("Unknown scrape option"));
        }
    }
    let allow_private = match object.get("allow_private") {
        None => false,
        Some(Value::Bool(value)) => *value,
        _ => return Err(ApiError::bad("allow_private must be a boolean")),
    };
    let url = checked_url(
        object.get("url").and_then(Value::as_str).unwrap_or(""),
        allow_private,
    )?;
    let pages = object.get("max_pages").and_then(Value::as_u64).unwrap_or(1);
    if !(1..=20).contains(&pages) {
        return Err(ApiError::bad("max_pages must be 1 to 20"));
    }
    let render = object
        .get("render")
        .and_then(Value::as_str)
        .unwrap_or("off");
    if !["off", "auto", "always"].contains(&render) {
        return Err(ApiError::bad("render must be off, auto or always"));
    }
    let mut args = vec![
        "scrape".into(),
        url,
        "--render".into(),
        render.into(),
        "--max-pages".into(),
        pages.to_string(),
    ];
    if allow_private {
        args.push("--allow-private".into());
    }
    if let Some(row) = optional_selector(object.get("row"), "row selector")? {
        args.extend(["--row".into(), row]);
    }
    if let Some(fields) = object.get("fields") {
        let fields = fields
            .as_object()
            .ok_or_else(|| ApiError::bad("fields must be an object of at most 40 names"))?;
        if fields.len() > 40 {
            return Err(ApiError::bad(
                "fields must be an object of at most 40 names",
            ));
        }
        for (name, css) in fields {
            field_name(name)?;
            let css = optional_selector(Some(css), "field selector")?
                .ok_or_else(|| ApiError::bad("Invalid field selector"))?;
            args.extend(["--field".into(), format!("{name}={css}")]);
        }
    }
    if let Some(next) = optional_selector(object.get("next_selector"), "next selector")? {
        args.extend(["--next-selector".into(), next]);
    }
    if let Some(required) = object.get("required") {
        let required = required
            .as_array()
            .ok_or_else(|| ApiError::bad("required must be a list of field names"))?;
        if required.len() > 40 {
            return Err(ApiError::bad("required must be a list of field names"));
        }
        for name in required {
            let name = name
                .as_str()
                .ok_or_else(|| ApiError::bad("Invalid required field"))?;
            field_name(name)?;
            args.extend(["--required".into(), name.into()]);
        }
    }
    if let Some(profile) = object.get("profile").and_then(Value::as_str) {
        profile_name(profile)?;
        args.extend(["--profile".into(), profile.into()]);
    }
    invoke(folder, &args)
}

fn prepare(folder: &Path, body: &[u8]) -> Result<Value> {
    let value: Value = serde_json::from_slice(body).map_err(ApiError::bad)?;
    let object = value
        .as_object()
        .ok_or_else(|| ApiError::bad("expected JSON object"))?;
    for key in object.keys() {
        if !["profile", "url", "ready_selector", "headed", "max_seconds"].contains(&key.as_str()) {
            return Err(ApiError::bad("Unknown scrape option"));
        }
    }
    let profile = object
        .get("profile")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad("Name the profile to prepare"))?;
    profile_name(profile)?;
    let url = public_url(object.get("url").and_then(Value::as_str).unwrap_or(""))?;
    let ready = optional_selector(object.get("ready_selector"), "ready selector")?
        .ok_or_else(|| ApiError::bad("Give ready_selector for the signed-in page"))?;
    let headed = object
        .get("headed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let seconds = object
        .get("max_seconds")
        .and_then(Value::as_f64)
        .unwrap_or(if headed { 300.0 } else { 60.0 });
    if !(1.0..=600.0).contains(&seconds) {
        return Err(ApiError::bad("max_seconds must be 1 to 600"));
    }
    let mut args = vec![
        "prepare-session".into(),
        profile.into(),
        url,
        "--ready-selector".into(),
        ready,
        "--max-seconds".into(),
        seconds.to_string(),
    ];
    if headed {
        args.push("--headed".into());
    }
    invoke(folder, &args)
}

fn inspect_profile(folder: &Path, profile: &str) -> Result<Value> {
    profile_name(profile)?;
    invoke(folder, &["inspect-session".into(), profile.into()])
}

fn profile_name(value: &str) -> Result<()> {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return Err(ApiError::bad(
            "profile must be a short name of letters, digits, dots, dashes or underscores",
        ));
    };
    if value.len() > 48
        || !(first.is_ascii_alphanumeric())
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(ApiError::bad(
            "profile must be a short name of letters, digits, dots, dashes or underscores",
        ));
    }
    Ok(())
}

pub fn read(folder: &Path, run: &str, section: &str, limit: usize, offset: usize) -> Result<Value> {
    run_id(run)?;
    if !["records", "pages", "tables", "warnings"].contains(&section) {
        return Err(ApiError::bad(
            "section must be records, pages, tables or warnings",
        ));
    }
    if !(1..=100).contains(&limit) {
        return Err(ApiError::bad("limit must be 1 to 100"));
    }
    if offset > 100_000 {
        return Err(ApiError::bad("offset must be 0 or more"));
    }
    invoke(
        folder,
        &[
            "read".into(),
            run.into(),
            "--section".into(),
            section.into(),
            "--limit".into(),
            limit.to_string(),
            "--offset".into(),
            offset.to_string(),
        ],
    )
}

fn invoke(folder: &Path, args: &[String]) -> Result<Value> {
    let binary = program().ok_or_else(|| ApiError(503, INSTALL.into()))?;
    let (code, out, err) = run_raw(&binary, args, folder, TIMEOUT).map_err(|why| {
        if why.contains("too long") {
            ApiError(504, why)
        } else {
            ApiError(503, why)
        }
    })?;
    if out.len() > OUTPUT_LIMIT {
        return Err(ApiError(502, "Magic Scraper output was too large".into()));
    }
    let mut payload: Value = if out.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_slice(out.as_bytes()).map_err(|_| {
            let line = err
                .lines()
                .chain(out.lines())
                .last()
                .unwrap_or("Magic Scraper failed");
            ApiError(502, line.into())
        })?
    };
    if !payload.is_object() {
        return Err(ApiError(502, "Magic Scraper returned no object".into()));
    }
    if payload.get("ok").is_none() {
        let ok = code == 0
            && matches!(
                payload["status"].as_str(),
                None | Some("ok" | "prepared" | "stored" | "expired" | "not_saved")
            );
        payload["ok"] = json!(ok);
    }
    if code != 0 && code != 2 && payload.get("status").is_none() {
        let line = err.lines().last().unwrap_or("Magic Scraper failed");
        return Err(ApiError(502, line.into()));
    }
    Ok(payload)
}

fn run_raw(
    binary: &str,
    args: &[String],
    folder: &Path,
    timeout: Duration,
) -> std::result::Result<(i32, String, String), String> {
    let data = data_dir(folder).map_err(|e| e.1)?;
    let mut command = if binary.ends_with(".py") {
        let mut command = Command::new(python());
        command.arg("-B").arg(binary);
        command
    } else if let Some((py, helper)) = venv_helper(binary) {
        let mut command = Command::new(py);
        command.arg("-B").arg(helper);
        command
    } else {
        Command::new(binary)
    };
    if let Some(path) = env::var_os("SURFACE_BLOOD_BROWSER") {
        let path = Path::new(&path);
        if path.components().count() > 1 {
            command.env(
                "SURFACE_BLOOD_BROWSER",
                std::path::absolute(path).map_err(|e| e.to_string())?,
            );
        }
    }
    command
        .args(args)
        .current_dir(&data)
        .env("MAGIC_SCRAPER_DATA_DIR", &data)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not start Magic Scraper: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                let mut err = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = stdout.read_to_string(&mut out);
                }
                if let Some(mut stderr) = child.stderr.take() {
                    let _ = stderr.read_to_string(&mut err);
                }
                return Ok((status.code().unwrap_or(1), out, err));
            }
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Magic Scraper took too long".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn data_dir(folder: &Path) -> Result<PathBuf> {
    let path = folder.join("magic-scraper");
    fs::create_dir_all(&path).map_err(ApiError::storage)?;
    fs::canonicalize(path).map_err(ApiError::storage)
}

fn program() -> Option<String> {
    if let Ok(named) = env::var("SURFACE_MAGIC_SCRAPER") {
        if matches!(named.as_str(), "off" | "none" | "0") {
            return None;
        }
        if !named.is_empty() {
            return Some(named);
        }
    }
    let mut locals = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        locals.push(cwd.join("var/magic-scraper/venv"));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            locals.push(dir.join("var/magic-scraper/venv"));
            if let Some(root) = dir.parent().and_then(Path::parent) {
                locals.push(root.join("var/magic-scraper/venv"));
            }
        }
    }
    for venv in locals {
        let binary = if cfg!(windows) {
            venv.join("Scripts/magic-scraper.exe")
        } else {
            venv.join("bin/magic-scraper")
        };
        if binary.is_file() {
            return Some(binary.to_string_lossy().into_owned());
        }
    }
    which("magic-scraper")
}

fn which(name: &str) -> Option<String> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
        if cfg!(windows) {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                return Some(exe.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn python() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
}

fn venv_helper(binary: &str) -> Option<(PathBuf, PathBuf)> {
    let dir = Path::new(binary).parent()?;
    let py = dir.join(if cfg!(windows) {
        "python.exe"
    } else {
        "python"
    });
    if !py.is_file() {
        return None;
    }
    let mut helpers = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        helpers.push(cwd.join("surface_app/magic_scraper_call.py"));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            helpers.push(parent.join("surface_app/magic_scraper_call.py"));
            if let Some(root) = parent.parent().and_then(Path::parent) {
                helpers.push(root.join("surface_app/magic_scraper_call.py"));
            }
        }
    }
    helpers
        .into_iter()
        .find(|path| path.is_file())
        .map(|helper| (py, helper))
}

fn public_url(url: &str) -> Result<String> {
    checked_url(url, false)
}

fn checked_url(url: &str, allow_private: bool) -> Result<String> {
    if url.is_empty() || url.len() > 8000 {
        return Err(ApiError::bad("Give an http or https URL"));
    }
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| ApiError::bad("Give an http or https URL"))?;
    if scheme != "http" && scheme != "https" {
        return Err(ApiError::bad("Give an http or https URL"));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(ApiError::bad(if authority.contains('@') {
            "URLs with credentials are refused"
        } else {
            "Give an http or https URL"
        }));
    }
    let (host, port) = host_port(authority, scheme)?;
    let allow_private =
        allow_private || env::var("SURFACE_SCRAPE_ALLOW_PRIVATE").ok().as_deref() == Some("1");
    let mut addresses = Vec::new();
    if let Ok(ip) = host.parse::<IpAddr>() {
        addresses.push(ip);
    } else {
        let found = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|_| ApiError::bad("The host did not resolve"))?;
        for addr in found {
            addresses.push(addr.ip());
        }
    }
    if addresses.is_empty() {
        return Err(ApiError::bad("The host did not resolve"));
    }
    if !allow_private && addresses.iter().copied().any(local_ip) {
        return Err(ApiError::bad("Private and local addresses are refused"));
    }
    Ok(url.to_string())
}

fn host_port(authority: &str, scheme: &str) -> Result<(String, u16)> {
    let default = if scheme == "https" { 443 } else { 80 };
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .ok_or_else(|| ApiError::bad("Give an http or https URL"))?;
        let port = if let Some(port) = tail.strip_prefix(':') {
            port.parse()
                .map_err(|_| ApiError::bad("Give an http or https URL"))?
        } else if tail.is_empty() {
            default
        } else {
            return Err(ApiError::bad("Give an http or https URL"));
        };
        return Ok((host.to_string(), port));
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        if host.contains(':') {
            return Err(ApiError::bad("Give an http or https URL"));
        }
        let port = port
            .parse()
            .map_err(|_| ApiError::bad("Give an http or https URL"))?;
        return Ok((host.to_string(), port));
    }
    Ok((authority.to_string(), default))
}

fn local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.octets()[0] == 0
                || (ip.octets()[0] == 100 && (ip.octets()[1] & 0xc0) == 64)
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_unspecified()
                || ip.is_multicast()
        }
    }
}

fn optional_selector(value: Option<&Value>, what: &str) -> Result<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let text = value
        .as_str()
        .ok_or_else(|| ApiError::bad(format!("Invalid {what}")))?;
    if text.trim().is_empty() || text.len() > 200 || text.contains('\n') {
        return Err(ApiError::bad(format!("Invalid {what}")));
    }
    Ok(Some(text.trim().to_string()))
}

fn field_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(ApiError::bad("Invalid field name"));
    };
    if !(first.is_ascii_alphabetic() || first == '_')
        || name.len() > 64
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(ApiError::bad("Invalid field name"));
    }
    Ok(())
}

fn run_id(value: &str) -> Result<()> {
    if value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(ApiError::bad("run_id must be 32 hex characters"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_local_and_credentialed_urls() {
        assert!(public_url("file:///etc/passwd").is_err());
        assert!(public_url("http://user:pass@example.com/").is_err());
        assert!(public_url("http://127.0.0.1/").is_err());
        assert!(checked_url("http://127.0.0.1/", true).is_ok());
        assert!(checked_url("http://user:pass@127.0.0.1/", true).is_err());
        assert!(public_url("https://192.168.0.5/item").is_err());
        assert!(public_url("https://198.18.128.6/").is_ok());
        assert!(public_url("not a url").is_err());
    }

    #[test]
    fn run_ids_are_hex() {
        assert!(run_id("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").is_ok());
        assert!(run_id("../secret").is_err());
        assert!(run_id("abc").is_err());
    }
}
