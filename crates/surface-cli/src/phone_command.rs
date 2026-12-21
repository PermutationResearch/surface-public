//! `surface phone ...`: the same on Windows, macOS and Linux, without a server.

use std::env;
use std::process::Command;
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use surface_android::{adb::Adb, sdk::Sdk, throwaway, Phone, Phones, Start, FIRST_START_LIMIT};

use crate::flag;

const BOOT_LIMIT: Duration = Duration::from_secs(360);

pub const USAGE: &str = "usage: surface phone list
       surface phone start NAME [--small | --lite] [--slim] [--window] [--force]
       surface phone run [--small | --lite] [--slim] [--window] [--force] -- COMMAND...
       surface phone stop NAME
       surface phone slim NAME [--keep maps,messages] [--restart]
       surface phone unslim NAME";

pub fn run(phones: &Phones, args: &[String]) -> Result<String, String> {
    let is = |name: &str| args.iter().any(|arg| arg == name);
    let name = args.get(1).map_or("", String::as_str);
    match args.first().map(String::as_str) {
        Some("list") => {
            phones.look();
            Ok(list(&phones.computer()?))
        }
        Some("start") if !name.is_empty() => {
            let id = start(phones, name, args, false)?;
            Ok(format!("{name} is ready as {id}"))
        }
        Some("stop") if !name.is_empty() => {
            find(phones, name)?.stop()?;
            Ok(format!("{name} is off"))
        }
        Some("slim") if !name.is_empty() => {
            let keep = flag(args, "--keep").unwrap_or_default();
            let keep: Vec<&str> = keep.split(',').filter(|id| !id.is_empty()).collect();
            let phone = find(phones, name)?;
            let slim = phone.slim(&json!({"keep": keep, "restart": is("--restart")}))?;
            if is("--restart") {
                // Surface starts it again when it has closed, so stay until then.
                wait_for(phones, name, BOOT_LIMIT)?;
            }
            Ok(format!("{} apps are off", count(&slim)))
        }
        Some("unslim") if !name.is_empty() => {
            find(phones, name)?.unslim()?;
            Ok(format!("every app on {name} is on again"))
        }
        _ => Err(USAGE.into()),
    }
}

/// Start a phone and stay until it can be used. Returns its id.
fn start(phones: &Phones, name: &str, args: &[String], once: bool) -> Result<String, String> {
    let is = |name: &str| args.iter().any(|arg| arg == name);
    phones.look();
    let start = phones
        .start(&json!({"name": name, "window": is("--window"), "force": is("--force"), "small": is("--small"), "lite": is("--lite"), "once": once}))?;
    if let Start::Waiting(why) = start {
        eprintln!("{name} waits for memory, --force starts it anyway: {why}");
        while phones.waiting(name).is_some() {
            sleep(Duration::from_secs(3));
            phones.start_waiting();
        }
    }
    eprintln!("starting {name}");
    let samsung = phones.is_samsung(name);
    let limit = if samsung {
        Duration::from_secs(3 * 3600)
    } else if once {
        FIRST_START_LIMIT
    } else {
        BOOT_LIMIT
    };
    let phone = wait_for(phones, name, limit)?;
    if is("--slim") && !samsung {
        phone.slim(&Value::Null)?;
    }
    Ok(phone.summary()["id"].as_str().unwrap_or("").into())
}

/// Run a command with a new phone of its own, which is removed afterwards.
/// Returns the command's exit code.
pub fn run_with_phone(adb: Adb, args: &[String], command: &[String]) -> Result<i32, String> {
    let (program, words) = command.split_first().ok_or(USAGE)?;
    let sdk = Sdk::find(adb.program())?;
    clean_up(&sdk);
    let own = throwaway::Throwaway::claim(&sdk)?;
    let surface = env::current_exe().map_err(|err| err.to_string())?;
    own.guard(&surface)?;
    let id = {
        let turn = || eprintln!("{} waits for another run's phone to start", own.name);
        let _turn = (!args.iter().any(|arg| arg == "--force"))
            .then(|| own.turn(turn))
            .transpose()?;
        // What Surface keeps about the phone goes with it.
        let phones = Phones::new(adb.clone(), Some(own.folder()));
        let id = start(&phones, &own.name, args, true)?;
        wait_for_files(&adb, &id)?;
        id
    };
    eprintln!("{} is ready as {id}", own.name);
    let status = Command::new(program)
        .args(words)
        .env("ANDROID_SERIAL", &id)
        .status()
        .map_err(|err| format!("could not run {program}: {err}"))?;
    Ok(status.code().unwrap_or(1))
}

/// A new phone says that it has started some seconds before apps can keep files
/// on it, which a test may do at once.
fn wait_for_files(adb: &Adb, id: &str) -> Result<(), String> {
    let began = Instant::now();
    let write = "f=/sdcard/Download/.surface-ready; : > $f && rm $f";
    while let Err(why) = adb.shell(id, write, Duration::from_secs(10)) {
        if began.elapsed() > FIRST_START_LIMIT {
            return Err(format!("the phone's storage did not get ready: {why}"));
        }
        sleep(Duration::from_secs(1));
    }
    Ok(())
}

/// Remove the throwaway phones of runs that were cut off.
pub fn clean_up(sdk: &Sdk) {
    for phone in throwaway::sweep(sdk) {
        match phone {
            Ok(name) => eprintln!("removed {name}, whose run was cut off"),
            Err(why) => eprintln!("{why}"),
        }
    }
}

fn count(slim: &Value) -> usize {
    slim["off"].as_array().map_or(0, Vec::len)
}

/// By the name it was made with, the name shown, or its id.
fn find(phones: &Phones, name: &str) -> Result<Arc<Phone>, String> {
    phones.look();
    phones
        .named(name)
        .ok_or_else(|| format!("{name} is not on"))
}

fn wait_for(phones: &Phones, name: &str, limit: Duration) -> Result<Arc<Phone>, String> {
    let began = Instant::now();
    while began.elapsed() < limit {
        phones.look();
        if let Some(phone) = phones.named(name) {
            let now = phone.summary();
            match now["power"].as_str() {
                Some("on") if now["answering"] == true => return Ok(phone),
                Some("stopped") => {
                    return Err(now["stopped"].as_str().unwrap_or("it stopped").into())
                }
                _ => {}
            }
        }
        if let Some(problem) = phones.start_problem(name) {
            return Err(format!("{name} did not start: {problem}"));
        }
        sleep(Duration::from_secs(1));
    }
    Err(format!(
        "{name} did not start within {} minutes",
        limit.as_secs() / 60
    ))
}

fn list(computer: &Value) -> String {
    let mut lines: Vec<String> = computer["phones"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|phone| {
            let text = |name: &str| phone[name].as_str().unwrap_or("").to_string();
            let kind = if phone["lite"] == true { "  lite" } else { "" };
            format!("{:<24} {}{kind}", text("name"), text("state"))
        })
        .collect();
    if lines.is_empty() {
        lines.push("no phones yet, make one with: surface phone start Pixel_A".into());
    }
    if let (Some(free), Some(needs)) = (computer["free_mb"].as_u64(), computer["needs_mb"].as_u64())
    {
        let gb = |mb: u64| mb as f64 / 1024.0;
        let mut line = format!(
            "{:.1} GB of memory free, a phone needs about {:.1} GB",
            gb(free),
            gb(needs)
        );
        if let Some(small) = computer["small_needs_mb"].as_u64() {
            line += &format!(", with --small {:.1} GB", gb(small));
        }
        if let Some(lite) = computer["lite_needs_mb"].as_u64() {
            line += &format!(", a lite one {:.1} GB", gb(lite));
        }
        lines.push(line);
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_what_is_on_and_what_fits() {
        let text = list(
            &json!({"phones": [{"name": "Pixel_A", "state": "on"}], "free_mb": 2048, "needs_mb": 3072}),
        );
        assert!(text.contains("Pixel_A                  on"), "{text}");
        assert!(text.ends_with("2.0 GB of memory free, a phone needs about 3.0 GB"));
        assert!(list(&json!({"phones": []})).contains("surface phone start"));
        let text = list(&json!({
            "phones": [{"name": "Lite_A", "state": "off", "lite": true}],
            "free_mb": 2048, "needs_mb": 3072, "small_needs_mb": 2048, "lite_needs_mb": 1536,
        }));
        assert!(
            text.starts_with("Lite_A                   off  lite\n"),
            "{text}"
        );
        assert!(
            text.ends_with("needs about 3.0 GB, with --small 2.0 GB, a lite one 1.5 GB"),
            "{text}"
        );
    }
}
