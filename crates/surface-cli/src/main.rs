mod accounts;
mod apps;
mod builds;
mod cloud;
mod http;
mod mcp;
mod phone_command;
mod phones;
mod scrape;
mod server;
mod tunnel;
mod world;

use std::env;
use std::fs;
use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::Arc;
#[cfg(unix)]
use std::time::Duration;
use std::time::Instant;

use serde_json::{json, Value};
use surface_android::{adb::Adb, sdk::Sdk, throwaway, Phones};
#[cfg(unix)]
use surface_android::{iphone::IPhone, samsung};
use surface_runtime::{
    condo_app, condo_script, load_app_json, report_json, spec::load_source, Session,
};
use surface_webapp::{Package, WebApp};

use crate::world::World;

fn main() {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let command = if args.is_empty() {
        "serve".into()
    } else {
        args.remove(0)
    };
    match command.as_str() {
        "serve" => cmd_serve(&args).unwrap_or_else(fatal),
        "run" => cmd_run(&args),
        "render" => cmd_render(&args),
        "chat" => cmd_chat(&args),
        "bench" => cmd_bench(&args),
        "agent" => println!(
            "{}",
            surface_agent::command::run(&args, &data_folder()).unwrap_or_else(fatal)
        ),
        "mcp" => cmd_mcp(&args).unwrap_or_else(fatal),
        "scrape" => match scrape::cli(&args, &data_folder()) {
            Ok(code) => exit(code),
            Err(why) => fatal(why),
        },
        "phone" => {
            // What follows -- is for another program.
            let rest = args.iter().position(|arg| arg == "--");
            let rest = args.split_off(rest.unwrap_or(args.len()));
            let adb = Adb::new(adb_program(&args));
            match args.first().map(String::as_str) {
                Some("run") => {
                    let command = rest.get(1..).unwrap_or_default();
                    let code = phone_command::run_with_phone(adb, &args, command);
                    exit(code.unwrap_or_else(fatal));
                }
                // Left behind by `run`, see `Throwaway::guard`.
                Some("clean-after") => {
                    let name = args.get(1).map_or("", String::as_str);
                    Sdk::find(adb.program())
                        .and_then(|sdk| throwaway::clean_after(&sdk, name))
                        .unwrap_or_else(fatal);
                }
                _ => {
                    let phones =
                        Phones::new(adb, Some(data_folder().join("phones"))).with_samsung();
                    println!(
                        "{}",
                        phone_command::run(&phones, &args).unwrap_or_else(fatal)
                    );
                }
            }
        }
        "cloud" => println!("{}", cmd_cloud(&args).unwrap_or_else(fatal)),
        #[cfg(unix)]
        "ios" => println!("{}", cmd_ios(&args).unwrap_or_else(fatal)),
        #[cfg(unix)]
        "samsung" => cmd_samsung(&args).unwrap_or_else(fatal),
        _ => {
            eprintln!("usage: surface serve [--bind 127.0.0.1:8787] [--apps examples] [--adb path/to/adb|off] [--local-dashboard] [--ios-on-demand]");
            eprintln!("       surface phone list | start | run | stop | copy | slim | unslim");
            eprintln!("       surface cloud list | start | stop | remove");
            eprintln!("       surface ios status | start | stop | check");
            eprintln!("       surface samsung [--install]");
            eprintln!("       surface agent serve | customer | phone | key …");
            eprintln!("       surface mcp [--url http://127.0.0.1:8787] [--agent name]");
            eprintln!("       surface scrape status | URL | read RUN_ID");
            eprintln!("       surface run [--spec app.apk|app.ipa|app.json] [--script steps.json] [--device phone] [--png screen.png]");
            eprintln!("       surface render --spec app.json [--device phone] [--png screen.png]");
            eprintln!("       surface chat [--task \"check the lobby ticket\"]");
            eprintln!("       surface bench [--sessions 1..100000]");
            exit(2);
        }
    }
}

fn fatal<T>(reason: impl std::fmt::Display) -> T {
    eprintln!("surface: {reason}");
    exit(1)
}

fn access_token(root: &Path) -> Result<String, String> {
    let path = root.join("access-token");
    let token = if let Ok(token) = env::var("SURFACE_TOKEN") {
        token
    } else if path.exists() {
        fs::read_to_string(&path)
            .map_err(|e| e.to_string())?
            .trim()
            .to_owned()
    } else {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let token = world::random_id().map_err(|e| e.1)?;
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(|e| e.to_string())?;
        writeln!(file, "{token}").map_err(|e| e.to_string())?;
        token
    };
    if token.len() < 16 || token.len() > 256 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("access token must be 16–256 printable ASCII characters without spaces".into());
    }
    Ok(token)
}

fn cmd_mcp(args: &[String]) -> Result<(), String> {
    server_client(args)?
        .serve(std::io::stdin().lock(), std::io::stdout().lock())
        .map_err(|why| why.to_string())
}

fn cmd_cloud(args: &[String]) -> Result<String, String> {
    let client = server_client(args)?;
    let words = args.iter().position(|arg| arg == "--url");
    let words = &args[..words.unwrap_or(args.len())];
    cloud::command(|path, body| client.json(path, body), words)
}

/// Speaks to the `surface serve` that runs, with its own key.
fn server_client(args: &[String]) -> Result<mcp::Mcp, String> {
    let root = data_folder();
    // One made here would not be the server's.
    if env::var_os("SURFACE_TOKEN").is_none() && !root.join("access-token").exists() {
        return Err(format!(
            "there is no key in {}. Set SURFACE_OPTCHAT_DIR to the folder that `surface serve` keeps its files in",
            root.display()
        ));
    }
    let url = flag(args, "--url").unwrap_or_else(|| "http://127.0.0.1:8787".into());
    let agent = flag(args, "--agent").unwrap_or_else(|| format!("mcp-{}", std::process::id()));
    mcp::Mcp::new(&url, access_token(&root)?, agent)
}

fn cmd_serve(args: &[String]) -> Result<(), String> {
    let addr = flag(args, "--bind")
        .unwrap_or_else(|| "127.0.0.1:8787".into())
        .parse::<SocketAddr>()
        .map_err(|e| e.to_string())?;
    if !addr.ip().is_loopback() {
        return Err("bind must be a loopback address".into());
    }
    let listener = TcpListener::bind(addr).map_err(|e| e.to_string())?;
    let mut world = World::new(data_folder());
    if let Some(dir) = flag(args, "--apps") {
        load_apps(&mut world, &dir)?;
    }
    world.android_apps.tidy();
    let token = access_token(&world.root)?;
    eprintln!(
        "surface http://{}/canvas",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    eprintln!(
        "Phones: http://{}/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    if env::var_os("SURFACE_TOKEN").is_none() {
        eprintln!(
            "Access token file: {}",
            world.root.join("access-token").display()
        );
    }
    let adb = Adb::new(adb_program(args));
    let cloud = cloud::Settings::from_env()?;
    if cloud.is_some() && adb.program() == "off" {
        return Err("cloud phones need adb, which is off".into());
    }
    let cloud_adb = adb.clone();
    if let Ok(sdk) = Sdk::find(adb.program()) {
        std::thread::spawn(move || phone_command::clean_up(&sdk));
    }
    let phones = Phones::new(adb, Some(world.root.join("phones"))).with_samsung();
    #[cfg(unix)]
    let phones = match args.iter().any(|arg| arg == "--ios-on-demand") {
        true => phones.with_iphone(IPhone::chosen()?),
        false => phones,
    };
    if let Err(reason) = phones.start_samsung() {
        eprintln!("{reason}");
    }
    let dashboard_key = args
        .iter()
        .any(|arg| arg == "--local-dashboard")
        .then(world::random_id)
        .transpose()
        .map_err(|e| e.1)?;
    let phones = Arc::new(phones);
    let cloud = cloud.map(|with| cloud::Cloud::new(with, cloud_adb, Arc::clone(&phones)));
    if let Some(cloud) = &cloud {
        cloud.watch();
    }
    http::serve(world, phones, cloud, listener, token, dashboard_key).map_err(|e| e.to_string())
}

/// The saved iPhone, which keeps running when this ends.
#[cfg(unix)]
fn cmd_ios(args: &[String]) -> Result<Value, String> {
    let iphone = IPhone::chosen()?;
    match args {
        [action] if action == "status" => iphone.status(),
        [action] if action == "start" => iphone.start(),
        [action] if action == "stop" => iphone.stop(),
        [action] if action == "check" => iphone.check(Duration::from_secs(60)),
        _ => Err("usage: surface ios status | start | stop | check".into()),
    }
}

/// Becomes the saved Samsung phone's program, so it stays until that is off.
#[cfg(unix)]
fn cmd_samsung(args: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let home = env::var_os("HOME").ok_or("HOME is not set")?;
    match args {
        [] => {}
        [install] if install == "--install" => {
            let program = env::current_exe().map_err(|err| err.to_string())?;
            println!(
                "{}",
                match samsung::install(Path::new(&home), &program)? {
                    true => "The Samsung phone turns on at your next login",
                    false => "The Samsung phone already turns on at login",
                }
            );
            return Ok(());
        }
        _ => return Err("usage: surface samsung [--install]".into()),
    }
    match samsung::command(
        Path::new(&home),
        &samsung::Storage::default(),
        &adb_program(&[]),
    )? {
        Some(mut command) => Err(format!("run-stock.sh: {}", command.exec())),
        None => {
            println!("{} is already on", samsung::MODEL);
            Ok(())
        }
    }
}

fn data_folder() -> PathBuf {
    env::var_os("SURFACE_OPTCHAT_DIR").map_or_else(|| "var/optchat".into(), Into::into)
}

/// The one asked for, else the one in Android's SDK, else whatever is installed.
fn adb_program(args: &[String]) -> String {
    flag(args, "--adb")
        .or_else(|| env::var("SURFACE_ADB").ok())
        .or_else(|| {
            let adb = Sdk::find("adb").ok()?.adb()?;
            Some(adb.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "adb".into())
}

/// Opens an app or a screen, does what the script says and prints how it went.
/// Without a script it prints what is on the screen.
fn cmd_run(args: &[String]) {
    let asked = |name: &str| {
        let value = flag(args, name);
        if value.is_none() && args.iter().any(|arg| arg == name) {
            fatal(format!("{name} requires a value"))
        }
        value
    };
    let (spec, png) = (asked("--spec"), asked("--png"));
    let device = asked("--device").unwrap_or_else(|| "phone".into());
    let script = asked("--script").map(|path| read_script(&path));
    let (out, ok, picture) = match &spec {
        Some(path) if is_package(path) => run_package(path, &device, script),
        _ => {
            let app = match &spec {
                Some(path) => {
                    let text = fs::read_to_string(path);
                    let text = text.unwrap_or_else(|err| fatal(format!("{path}: {err}")));
                    load_source(path, &text).unwrap_or_else(|err| fatal(format!("{path}: {err}")))
                }
                None => condo_app(),
            };
            let mut session = Session::open(app, &device).unwrap_or_else(fatal);
            // The built-in app comes with a script of its own.
            let script = script.or_else(|| spec.is_none().then(condo_script));
            let (out, ok) = match script {
                Some(script) => {
                    let report = session.run_script(&script);
                    (report_json(&report), report.ok)
                }
                None => {
                    session.settle();
                    (session.observation(), true)
                }
            };
            let picture = png
                .is_some()
                .then(|| surface_core::encode_png(&session.screenshot()));
            (out, ok, picture.unwrap_or_default())
        }
    };
    if let Some(path) = png {
        fs::write(&path, picture).unwrap_or_else(|err| fatal(format!("{path}: {err}")));
    }
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    if !ok {
        exit(1);
    }
}

fn is_package(path: &str) -> bool {
    let ending = Path::new(path).extension().unwrap_or_default();
    ending.eq_ignore_ascii_case("apk") || ending.eq_ignore_ascii_case("ipa")
}

fn run_package(path: &str, device: &str, script: Option<Value>) -> (Value, bool, Vec<u8>) {
    if !matches!(device, "phone" | "phone120" | "tablet" | "narrow") {
        fatal(format!("unknown device {device}"))
    }
    let size = surface_runtime::spec::device(device);
    let run = || {
        let data = fs::read(path).map_err(|err| format!("{path}: {err}"))?;
        let package = Package::detect(data).map_err(|err| err.to_string())?;
        let package = package.ok_or("the screens of this app are not web pages")?;
        let opened = WebApp::open(package, size.width as u32, size.height as u32);
        let mut app = opened.map_err(|err| err.to_string())?;
        let report = script.map_or(json!({"ok": true}), |script| app.act(&script));
        let mut out = app.scene().map_err(|err| err.to_string())?;
        let ok = report["ok"] == true;
        out["package"] = app.info.clone();
        out["report"] = report;
        Ok::<_, String>((out, ok, app.screenshot().map_err(|err| err.to_string())?))
    };
    // The browser is closed by now, which `exit` would not do.
    run().unwrap_or_else(fatal)
}

/// Lays out and paints one screen description, as `surface serve` would, and
/// prints what an agent observes. Used by `surface source` for its pixels.
fn cmd_render(args: &[String]) {
    let path = flag(args, "--spec").unwrap_or_else(|| fatal("render needs --spec app.json"));
    let text = fs::read_to_string(&path).unwrap_or_else(|err| fatal(format!("{path}: {err}")));
    let app = load_app_json(&text).unwrap_or_else(|err| fatal(format!("{path}: {err}")));
    let device = flag(args, "--device").unwrap_or_else(|| "phone".into());
    let mut session = Session::open(app, &device).unwrap_or_else(fatal);
    session.settle();
    if let Some(out) = flag(args, "--png") {
        let png = surface_core::encode_png(&session.screenshot());
        fs::write(&out, png).unwrap_or_else(|err| fatal(format!("{out}: {err}")));
    }
    println!("{}", session.observation());
}

fn cmd_chat(args: &[String]) {
    let task = flag(args, "--task")
        .unwrap_or_else(|| "check the lobby ticket and file the heating request".into());
    let mut session = Session::open(condo_app(), "phone").unwrap_or_else(|err| {
        eprintln!("{err}");
        exit(1);
    });
    let mut chat = surface_optchat::Chat::new("local", 8);
    let report =
        surface_optchat::run_subagent(&mut chat, &mut session, &task).unwrap_or_else(fatal);
    println!(
        "{}",
        serde_json::to_string_pretty(&surface_optchat::view_json(&chat.view())).unwrap()
    );
    if !report.ok {
        exit(1);
    }
}

fn cmd_bench(args: &[String]) {
    let count = match args {
        [] => 1,
        [flag, n] if flag == "--sessions" => n
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=100_000).contains(n))
            .unwrap_or_else(|| fatal("expected 1..100000 sessions")),
        _ => fatal("expected --sessions 1..100000"),
    };
    let start = Instant::now();
    // One spec for all sessions, as `serve` holds one per loaded app.
    let app = Arc::new(condo_app());
    let mut sessions = (0..count)
        .map(|_| Session::open(app.clone(), "phone").unwrap_or_else(fatal))
        .collect::<Vec<_>>();
    let open_ms = start.elapsed().as_secs_f64() * 1000.0 / count as f64;
    let script = condo_script();
    for session in &mut sessions {
        let report = session.run_script(&script);
        if !report.ok {
            return fatal(report.detail);
        }
    }
    let after_ms = start.elapsed().as_secs_f64() * 1000.0;
    println!("sessions {count}");
    println!("session_open_ms {open_ms:.3}");
    println!("script_done_ms {after_ms:.3}");
    if let Some(rss) = vm_rss_kb() {
        println!("vm_rss_kb {rss}");
        println!("vm_rss_mb {:.2}", rss as f64 / 1024.0);
    } else {
        println!("vm_rss_kb unavailable");
    }
    std::hint::black_box(&sessions);
}

fn load_apps(world: &mut World, dir: &str) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("json" | "jsx" | "tsx" | "swift" | "kt" | "kts")
        ) || name == "check-ticket"
        {
            continue;
        }
        if entry.metadata().map_err(|e| e.to_string())?.len() > 1024 * 1024 {
            return Err(format!("app too large: {}", path.display()));
        }
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        match surface_runtime::load_source(&path.to_string_lossy(), &text) {
            Ok(app) => {
                world.apps.insert(name.into(), Arc::new(app));
            }
            Err(error) => eprintln!("skipped {}: {error}", path.display()),
        }
    }
    Ok(())
}
fn read_script(path: &str) -> Value {
    let text = fs::read_to_string(path).unwrap_or_else(|err| fatal(format!("{path}: {err}")));
    serde_json::from_str(&text).unwrap_or_else(|err| fatal(format!("{path}: {err}")))
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1).cloned())
}

#[cfg(target_os = "macos")]
fn vm_rss_kb() -> Option<u64> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    String::from_utf8(out.stdout).ok()?.trim().parse().ok()
}
#[cfg(not(target_os = "macos"))]
fn vm_rss_kb() -> Option<u64> {
    let text = fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("VmRSS:") else {
            continue;
        };
        return rest.split_whitespace().next()?.parse().ok();
    }
    None
}
