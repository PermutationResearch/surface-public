//! `surface agent …`: the service, and the few things its operator sets up.
use crate::{
    model::{Model, Settings},
    monitor::Monitor,
    runner::{models, Options, Runner},
    server::Server,
    sight::{make_eyes, make_finder, make_reader},
    store::{lock_folder, make_folder, Customer, Refused, Store},
    surface::{Surface, Token},
    voice::Voice,
};
use serde_json::Value;
use std::{
    env,
    net::TcpListener,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

const USE: &str = r#"surface agent serve
surface agent customers
surface agent customer add <name> [model as JSON]
surface agent phone give <customer> <phone id> [more phone ids]
surface agent phone take <phone id>
surface agent account bind <customer> <alias> <phone id>
surface agent account list <customer>
surface agent account unbind <customer> <alias>
surface agent key add <customer> tasks|approve
surface agent key drop <customer> tasks|approve
surface agent language get <language, such as fr-CA>

A model is {"kind": "ollama"|"openai"|"anthropic"|"claude-code", "model": "...",
"url": "...", "keyEnv": "NAME_OF_VARIABLE", "vision": true,
"points": "pixels"|1000, "effort": "medium"}.
See crates/surface-agent/README.md for the settings in the environment."#;

fn var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

fn json(name: &str) -> Result<Option<Value>, String> {
    let read =
        |text: String| serde_json::from_str(&text).map_err(|_| format!("{name} is not JSON."));
    var(name).map(read).transpose()
}

fn number(name: &str, usual: u64, low: u64, high: u64) -> Result<u64, String> {
    let value = var(name).map_or(Ok(usual), |text| text.parse()).ok();
    let value = value.filter(|value| (low..=high).contains(value));
    value.ok_or_else(|| format!("{name} is a whole number from {low} to {high}."))
}

/// What `words` asks for. The text is for the one who asked. `tokens` is where
/// Surface keeps its access token.
pub fn run(words: &[String], tokens: &Path) -> Result<String, String> {
    let folder = PathBuf::from(var("PHONE_AGENT_DIR").unwrap_or_else(|| "var/phone-agent".into()));
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["serve"] => serve(&folder, tokens),
        ["language", "get", language] => {
            make_folder(&folder).map_err(|why| why.to_string())?;
            let voice = Voice::new(&folder, language).map_err(|why| why.message)?;
            voice
                .ok_or("Speech needs a Mac.")?
                .get_language()
                .map_err(|why| why.message)?;
            Ok(format!(
                "{language} is ready. Start with PHONE_AGENT_LANGUAGE={language} to use it."
            ))
        }
        words => manage(&folder, words).map_err(|why| why.message),
    }
}

fn manage(folder: &Path, words: &[&str]) -> Result<String, Refused> {
    let refused = |message: String| Refused {
        status: None,
        message,
    };
    // Checked first, so that a word that is not known leaves nothing behind.
    let known = ["customers", "customer", "phone", "account", "key"];
    if !words.first().is_some_and(|word| known.contains(word)) {
        return Err(refused(USE.into()));
    }
    let store = Store::open(folder)?;
    let or = |lines: Vec<String>, none: &str| {
        if lines.is_empty() {
            none.to_owned()
        } else {
            lines.join("\n")
        }
    };
    Ok(match words {
        ["customers"] => {
            let show = |(name, phones): (String, Option<String>)| {
                format!("{name}: {}", phones.as_deref().unwrap_or("no phones"))
            };
            or(
                store.customers()?.into_iter().map(show).collect(),
                "No customers yet.",
            )
        }
        ["customer", "add", name, model @ ..] if model.len() <= 1 => {
            let read = |text: &&str| -> Result<Value, Refused> {
                let settings = Settings::read(&serde_json::from_str(text)?).map_err(refused)?;
                Ok(serde_json::to_value(settings)?)
            };
            let model = model.first().map(read).transpose()?;
            let Customer { name, .. } = store.add_customer(name, model.as_ref())?;
            format!("{name} is added. Give them a phone and a key.")
        }
        ["phone", "give", name, serials @ ..] if !serials.is_empty() => {
            let customer = store.customer(name)?;
            for serial in serials {
                store.give_phone(&customer, serial)?;
            }
            format!(
                "{} {} {name}'s.",
                serials.join(", "),
                if serials.len() > 1 { "are" } else { "is" }
            )
        }
        ["phone", "take", serial] => {
            store.take_phone(serial)?;
            format!("{serial} is nobody's. It still holds the last customer's accounts and files: wipe it before you give it away.")
        }
        ["account", "bind", name, alias, serial] => {
            store.bind_account(&store.customer(name)?, alias, serial)?;
            format!("Bound {alias} to {serial} for {name}.")
        }
        ["account", "list", name] => {
            let bound = store.bindings(store.customer(name)?.id)?;
            or(
                bound
                    .into_iter()
                    .map(|(account, serial)| format!("{account}  {serial}"))
                    .collect(),
                "No bindings.",
            )
        }
        ["account", "unbind", name, alias] => {
            store.unbind_account(&store.customer(name)?, alias)?;
            format!("Unbound {alias} for {name}. The device still holds its local data.")
        }
        ["key", "add", name, role] => {
            format!(
                "{}\nThis is shown once.",
                store.add_key(&store.customer(name)?, role)?
            )
        }
        ["key", "drop", name, role] => format!(
            "{} dropped.",
            store.drop_keys(&store.customer(name)?, role)?
        ),
        _ => return Err(refused(USE.into())),
    })
}

fn serve(folder: &Path, tokens: &Path) -> Result<String, String> {
    // Before any other thread starts, as each takes after the one that starts it.
    let signals = Signals::hold();
    let from_env = |name: &str| env::var(name).ok();
    let make = |name: &str, eyes: bool| -> Result<Option<Box<dyn Model>>, String> {
        let settings = json(name)?
            .map(|value| Settings::read(&value))
            .transpose()?;
        settings
            .map(|settings| {
                settings
                    .make(eyes, &from_env)
                    .map_err(|why| why.to_string())
            })
            .transpose()
    };
    let model = match json("PHONE_AGENT_MODEL")? {
        Some(model) => Settings::read(&model)?,
        None => Settings {
            kind: "anthropic".into(),
            ..Settings::default()
        },
    };
    let reader = json("PHONE_AGENT_OCR")?
        .map(serde_json::from_value)
        .transpose();
    let reader = reader
        .map_err(|why| format!("PHONE_AGENT_OCR: {why}"))?
        .map(make_reader)
        .transpose()?;
    let eyes = make("PHONE_AGENT_EYES", false)?.map(make_eyes);
    let finder = json("PHONE_AGENT_FINDER")?
        .map(|value| {
            let settings = serde_json::from_value(value).map_err(|why| why.to_string())?;
            make_finder(settings, &from_env)
        })
        .transpose()
        .map_err(|why| format!("PHONE_AGENT_FINDER: {why}"))?;
    let fast = make("PHONE_AGENT_FAST", eyes.is_some())?.map(Arc::from);
    let port = number("PHONE_AGENT_PORT", 8792, 1, 65535)?;
    let parallel = number("PHONE_AGENT_PARALLEL", 4, 1, 100)?;
    let hold = number("PHONE_AGENT_HOLD_MINUTES", 15, 1, 55)?;
    let (asks, ask_every) = match var("PHONE_AGENT_ASK").as_deref() {
        None | Some("serious") => (true, false),
        Some("every" | "1") => (true, true),
        Some("never" | "0") => (false, false),
        Some(_) => return Err("PHONE_AGENT_ASK is serious, every or never".into()),
    };
    // Say at once that a key is missing, rather than at the first task.
    if let Err(why) = model.make(eyes.is_some(), &from_env) {
        eprintln!("{why}. Tasks of customers without a model of their own will wait for it.");
    }
    let url = var("SURFACE_URL").unwrap_or_else(|| "http://127.0.0.1:8787".into());
    let token =
        var("SURFACE_TOKEN").map_or_else(|| Token::File(tokens.join("access-token")), Token::Known);
    let surface = Arc::new(Surface::new(&url, token));
    let listener = TcpListener::bind(("127.0.0.1", port as u16))
        .map_err(|why| format!("port {port}: {why}"))?;

    let _only = lock_folder(folder).map_err(|why| why.message)?;
    let store = Arc::new(Store::open(folder).map_err(|why| why.message)?);
    let language = var("PHONE_AGENT_LANGUAGE").unwrap_or_else(|| "en-US".into());
    let voice = Voice::new(folder, &language).map_err(|why| why.message)?;
    let models = models(model, eyes.is_some());
    let runner = Arc::new(Runner::new(Options {
        fast,
        reader,
        eyes,
        finder,
        monitor: var("SURFACE_HEALTH_DB").map(Monitor::new),
        parallel: parallel as usize,
        hold: Duration::from_secs(hold * 60),
        asks,
        ask_every,
        ..Options::new(Arc::clone(&store), Arc::clone(&surface), models)
    })?);
    runner.start().map_err(|why| why.to_string())?;
    let log = Box::new(|line: &str| eprintln!("{line}"));
    let server = Arc::new(Server {
        store,
        runner: Arc::clone(&runner),
        surface,
        voice,
        log,
    });
    println!("Surface agent listens on http://127.0.0.1:{port}");
    thread::spawn(move || server.serve(&listener));
    signals.wait();
    runner.close();
    Ok("Surface agent stopped.".into())
}

/// Ctrl-C and a plain `kill`, kept until this program has put its phones back.
struct Signals {
    #[cfg(unix)]
    these: libc::sigset_t,
}

#[cfg(unix)]
impl Signals {
    fn hold() -> Self {
        // SAFETY: the set is filled by sigemptyset before anything reads it.
        unsafe {
            let mut these = std::mem::zeroed();
            libc::sigemptyset(&mut these);
            libc::sigaddset(&mut these, libc::SIGINT);
            libc::sigaddset(&mut these, libc::SIGTERM);
            libc::pthread_sigmask(libc::SIG_BLOCK, &these, std::ptr::null_mut());
            Signals { these }
        }
    }

    fn wait(&self) {
        let mut got = 0;
        // SAFETY: both are valid for as long as the call lasts.
        unsafe { libc::sigwait(&self.these, &mut got) };
    }
}

#[cfg(not(unix))]
impl Signals {
    fn hold() -> Self {
        Signals {}
    }

    /// Ctrl-C ends the program here.
    fn wait(&self) {
        loop {
            thread::park();
        }
    }
}
