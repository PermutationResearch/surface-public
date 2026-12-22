//! One way to ask any model, whichever service it is behind.
use crate::{
    lock,
    screen::{cut, pattern},
    step::Usage,
    stop::Stop,
    surface::Picture,
    web, Fail,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub const DEFAULT_CLAUDE: &str = "claude-opus-5-5";
const TEN_MINUTES: Duration = Duration::from_secs(600);

pub type Tell<'a> = &'a mut dyn FnMut(&Value);

/// `early` is a field and what is called, once, with all fields up to that one as
/// soon as they are complete, before the rest of the answer has arrived. Not
/// every service can tell.
pub struct Question<'a> {
    pub system: &'a str,
    pub prompt: &'a str,
    pub image: Option<&'a Picture>,
    /// The answer follows it, and has its fields in the same order.
    pub schema: &'a str,
    pub stop: &'a Stop,
    pub early: Option<(&'a str, Tell<'a>)>,
}

pub trait Model: Send + Sync {
    /// Whether it is given the picture.
    fn vision(&self) -> bool;
    /// How far the numbers go that it should use for a place on the picture.
    fn points(&self, picture: &Picture) -> (i64, i64) {
        (picture.width.into(), picture.height.into())
    }
    fn ask(&self, question: Question) -> Result<(Value, Usage), Fail>;

    /// Its numbers as a place on the phone.
    fn place(&self, picture: &Picture, x: i64, y: i64) -> (i64, i64) {
        let (w, h) = self.points(picture);
        let on = |n: i64, size: i64, full: u32| {
            (n.clamp(0, size) as f64 * f64::from(full.saturating_sub(1)) / size as f64).round()
                as i64
        };
        (on(x, w, picture.width), on(y, h, picture.height))
    }
}

/// A key is named by its environment variable, so it is never written to the
/// database.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_env: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Ollama,
    OpenAi,
    Anthropic,
    ClaudeCode,
}

impl Settings {
    pub fn read(value: &Value) -> Result<Settings, String> {
        let settings: Settings = serde_json::from_value(value.clone())
            .map_err(|error| format!("The model's settings: {error}."))?;
        settings.check()?;
        Ok(settings)
    }

    fn check(&self) -> Result<Kind, String> {
        let kind = match self.kind.as_str() {
            "ollama" => Kind::Ollama,
            "openai" => Kind::OpenAi,
            "anthropic" => Kind::Anthropic,
            "claude-code" => Kind::ClaudeCode,
            _ => {
                return Err("The model's kind is ollama, openai, anthropic or claude-code.".into())
            }
        };
        let claude = matches!(kind, Kind::Anthropic | Kind::ClaudeCode);
        let empty = |text: &Option<String>| text.as_ref().is_none_or(String::is_empty);
        if self.vision == Some(true) && kind == Kind::ClaudeCode {
            return Err("claude-code is given text only; use eyes to see.".into());
        }
        if empty(&self.model) && !claude {
            return Err(format!("Name the model for {}.", self.kind));
        }
        if empty(&self.url) && kind == Kind::OpenAi {
            return Err("An openai model needs its url, such as http://127.0.0.1:8080/v1.".into());
        }
        if self
            .url
            .as_ref()
            .is_some_and(|url| !url.is_empty() && !web::is_url(url))
        {
            return Err("The model's url starts with http or https.".into());
        }
        if self
            .points
            .as_ref()
            .is_some_and(|points| *points != 1000 && *points != "pixels")
        {
            return Err(r#"points is "pixels" or 1000."#.into());
        }
        Ok(kind)
    }

    /// With `eyes`, another model looks at the pictures and this one gets only
    /// what they tell, unless its own settings say that it sees.
    pub fn make(
        &self,
        eyes: bool,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Box<dyn Model>, Fail> {
        let kind = self.check().map_err(Fail::fatal)?;
        let model = self
            .model
            .clone()
            .filter(|model| !model.is_empty())
            .unwrap_or_else(|| DEFAULT_CLAUDE.into());
        let effort = self.effort.clone().unwrap_or_else(|| "medium".into());
        if kind == Kind::ClaudeCode {
            let program = self.program.clone().unwrap_or_else(|| "claude".into());
            return Ok(Box::new(ClaudeCode {
                program,
                model,
                effort,
            }));
        }
        let env = |name: &str| env(name).filter(|value| !value.is_empty());
        let key = match &self.key_env {
            Some(name) => Some(env(name).ok_or_else(|| Fail::fatal(format!("{name} is not set")))?),
            None if kind == Kind::Anthropic => env("ANTHROPIC_API_KEY"),
            None => None,
        };
        let auth = match (kind, key) {
            (Kind::Anthropic, Some(key)) => Some(("x-api-key", key)),
            (Kind::Anthropic, None) => {
                let token = env("ANTHROPIC_AUTH_TOKEN");
                let token = token.ok_or_else(|| {
                    Fail::fatal("Set ANTHROPIC_API_KEY, or name another variable in keyEnv")
                })?;
                Some(("Authorization", format!("Bearer {token}")))
            }
            (_, key) => key.map(|key| ("Authorization", format!("Bearer {key}"))),
        };
        let (who, url) = match kind {
            Kind::Ollama => ("Ollama", "http://127.0.0.1:11434"),
            Kind::Anthropic => ("Claude", "https://api.anthropic.com"),
            _ => ("The model", ""),
        };
        let url = self
            .url
            .as_deref()
            .filter(|url| !url.is_empty())
            .unwrap_or(url);
        Ok(Box::new(Remote {
            kind,
            who,
            url: url.trim_end_matches('/').into(),
            model,
            effort,
            auth,
            vision: self.vision.unwrap_or(!eyes),
            thousandths: self.points.as_ref().is_some_and(|points| *points == 1000),
        }))
    }
}

/// One that is asked over HTTP.
struct Remote {
    kind: Kind,
    who: &'static str,
    url: String,
    model: String,
    effort: String,
    auth: Option<(&'static str, String)>,
    vision: bool,
    thousandths: bool,
}

fn parse(text: Option<&str>, who: &str) -> Result<Value, Fail> {
    let value = text.and_then(|text| serde_json::from_str(text).ok());
    value.ok_or_else(|| Fail::service(format!("{who} gave no usable answer")))
}

/// Stands where the schema goes.
const SCHEMA: &str = "@schema@";

/// Put in as text, to keep the order of its fields. A quote in a goal or on a
/// screen is written as `\\"`, so those cannot hold the mark with its quotes.
fn with_schema(body: &Value, schema: &str) -> String {
    let (mark, body) = (format!("{SCHEMA:?}"), body.to_string());
    let (before, after) = body.split_once(&mark).unwrap_or((&body, ""));
    format!("{before}{schema}{after}")
}

fn full(who: &str) -> Fail {
    Fail::service(format!("{who} ran out of room for its answer"))
}

fn is_one_of(model: &str, names: &str) -> bool {
    pattern(names).is_match(model)
}

impl Model for Remote {
    fn vision(&self) -> bool {
        self.vision
    }

    fn points(&self, picture: &Picture) -> (i64, i64) {
        let (width, height) = (picture.width, picture.height);
        if self.thousandths {
            return (1000, 1000);
        }
        if self.kind != Kind::Anthropic {
            return (width.into(), height.into());
        }
        let older = is_one_of(
            &self.model,
            r"^claude-(?:(?:opus|sonnet)-4-[0-6]\b|haiku-4)",
        );
        let (edge, tokens) = if older { (1568, 1568) } else { (2576, 4784) };
        let (width, height) = shrunk(width, height, edge, tokens);
        (width.into(), height.into())
    }

    fn ask(&self, question: Question) -> Result<(Value, Usage), Fail> {
        let Question {
            system,
            prompt,
            image,
            schema,
            stop,
            ..
        } = question;
        let image = image.map(|image| STANDARD.encode(&image.png));
        let mut headers: Vec<(&str, String)> = self.auth.iter().cloned().collect();
        let mut content = Vec::new();
        let words = json!({"type": "text", "text": prompt});
        let (path, body) = match self.kind {
            Kind::Ollama => {
                let mut user = json!({"role": "user", "content": prompt});
                if let Some(image) = image {
                    user["images"] = json!([image]);
                }
                let body = json!({
                    "model": self.model, "messages": [{"role": "system", "content": system}, user],
                    "format": SCHEMA, "stream": false, "think": false,
                    "options": {"temperature": 0, "num_ctx": 8192, "num_predict": 1000},
                });
                ("/api/chat", body)
            }
            Kind::Anthropic => {
                if let Some(image) = image {
                    let source =
                        json!({"type": "base64", "media_type": "image/png", "data": image});
                    content.push(json!({"type": "image", "source": source}));
                }
                content.push(words);
                let mut output = json!({"format": {"type": "json_schema", "schema": SCHEMA}});
                if !self.effort.is_empty() {
                    output["effort"] = self.effort.as_str().into();
                }
                let mut body = json!({
                    "model": self.model, "max_tokens": 16000, "system": system, "output_config": output,
                    "messages": [{"role": "user", "content": content}],
                });
                headers.push(("anthropic-version", "2026-10-21".into()));
                // When these decline, the service can try another model in the same call.
                if is_one_of(
                    &self.model,
                    r"^claude-(?:fable-5-[12]|opus-5(?:-5)?|sonnet-5-5)$",
                ) {
                    body["fallbacks"] = "default".into();
                    headers.push(("anthropic-beta", "server-side-fallback-2026-07-01".into()));
                }
                ("/v1/messages", body)
            }
            // llama-server, vLLM and the hosted services that speak the same language.
            Kind::OpenAi | Kind::ClaudeCode => {
                if let Some(image) = image {
                    let url = format!("data:image/png;base64,{image}");
                    content.push(json!({"type": "image_url", "image_url": {"url": url}}));
                }
                content.push(words);
                let body = json!({
                    "model": self.model,
                    "messages": [{"role": "system", "content": system}, {"role": "user", "content": content}],
                    "response_format": {"type": "json_schema", "json_schema": {"name": "answer", "strict": true, "schema": SCHEMA}},
                });
                ("/chat/completions", body)
            }
        };
        let reply = web::post_json(web::Post {
            url: format!("{}{path}", self.url),
            headers,
            body: with_schema(&body, schema),
            // Long enough for a model that thinks before it answers.
            timeout: if self.kind == Kind::Anthropic {
                TEN_MINUTES
            } else {
                Duration::from_secs(180)
            },
            who: self.who,
            stop,
        })?;
        self.read(&reply)
    }
}

impl Remote {
    fn read(&self, reply: &Value) -> Result<(Value, Usage), Fail> {
        let count = |value: &Value| value.as_i64().unwrap_or(0);
        let usage = |input: &Value, output: &Value| Usage {
            input: count(input),
            output: count(output),
        };
        let used = &reply["usage"];
        match self.kind {
            Kind::Ollama if reply["done_reason"] == "length" => Err(full(self.who)),
            Kind::Ollama => {
                let value = parse(reply["message"]["content"].as_str(), self.who)?;
                Ok((
                    value,
                    usage(&reply["prompt_eval_count"], &reply["eval_count"]),
                ))
            }
            Kind::Anthropic if reply["stop_reason"] == "refusal" => Err(Fail::declined(self.who)),
            Kind::Anthropic if reply["stop_reason"] == "max_tokens" => Err(full(self.who)),
            Kind::Anthropic => {
                let parts = reply["content"].as_array().map_or(&[][..], Vec::as_slice);
                let texts = parts.iter().filter(|part| part["type"] == "text");
                let text: String = texts.filter_map(|part| part["text"].as_str()).collect();
                Ok((
                    parse(Some(&text), self.who)?,
                    usage(&used["input_tokens"], &used["output_tokens"]),
                ))
            }
            Kind::OpenAi | Kind::ClaudeCode => {
                let choice = &reply["choices"][0];
                if choice["message"]["refusal"]
                    .as_str()
                    .is_some_and(|why| !why.is_empty())
                {
                    return Err(Fail::declined(self.who));
                }
                if choice["finish_reason"] == "length" {
                    return Err(full(self.who));
                }
                let value = parse(choice["message"]["content"].as_str(), self.who)?;
                Ok((
                    value,
                    usage(&used["prompt_tokens"], &used["completion_tokens"]),
                ))
            }
        }
    }
}

/// Claude shrinks a picture over its limits and then counts pixels on the small
/// one. This is the size it ends up with, as documented for these models.
pub fn shrunk(width: u32, height: u32, most_edge: u32, most_tokens: u32) -> (u32, u32) {
    let cells = |n: u32| n.div_ceil(28);
    let fits = |w: u32, h: u32| {
        cells(w) * 28 <= most_edge
            && cells(h) * 28 <= most_edge
            && cells(w) * cells(h) <= most_tokens
    };
    if fits(width, height) {
        return (width, height);
    }
    if height > width {
        let (height, width) = shrunk(height, width, most_edge, most_tokens);
        return (width, height);
    }
    // Halves go to the even neighbour there.
    let short = |long: u32| {
        let exact = f64::from(long) * f64::from(height) / f64::from(width);
        (exact.round_ties_even() as u32).max(1)
    };
    let (mut low, mut high) = (1, width);
    while low + 1 < high {
        let middle = (low + high) / 2;
        if fits(middle, short(middle)) {
            low = middle;
        } else {
            high = middle;
        }
    }
    (low, short(low))
}

/// Claude through the Claude Code program and its owner's sign-in, so a Claude
/// subscription pays. It gets text only: no tools, no settings, no memory.
struct ClaudeCode {
    program: String,
    model: String,
    effort: String,
}

/// Collects an answer that streams in, and tells when its first fields are whole.
struct Early<'a> {
    written: String,
    end: regex::Regex,
    tell: Option<Tell<'a>>,
}

impl<'a> Early<'a> {
    fn new(field: &str, tell: Tell<'a>) -> Self {
        let end = pattern(&format!(
            r#""{}"\s*:\s*(?:true|false)"#,
            regex::escape(field)
        ));
        Early {
            written: String::new(),
            end,
            tell: Some(tell),
        }
    }

    fn add(&mut self, part: &str) {
        if self.tell.is_none() {
            return;
        }
        self.written += part;
        // The field's name can also stand inside a text that is still being
        // written. What comes before it is then no whole object.
        let whole = self.end.find_iter(&self.written).find_map(|found| {
            serde_json::from_str::<Value>(&format!("{}}}", &self.written[..found.end()])).ok()
        });
        if let Some(value) = whole {
            if let Some(tell) = self.tell.take() {
                tell(&value);
            }
        }
    }
}

impl Model for ClaudeCode {
    fn vision(&self) -> bool {
        false
    }

    fn ask(&self, question: Question) -> Result<(Value, Usage), Fail> {
        let Question {
            system,
            prompt,
            image,
            schema,
            stop,
            early,
        } = question;
        if image.is_some() {
            return Err(Fail::fatal("Claude Code is given text only here"));
        }
        let mut child = Command::new(&self.program)
            .args(["-p", "--model", &self.model, "--effort", &self.effort])
            .args([
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
            ])
            .args([
                "--json-schema",
                schema,
                "--system-prompt",
                system,
                "--tools",
                "",
                "--strict-mcp-config",
            ])
            .args(["--setting-sources", "", "--no-session-persistence"])
            // A key in the environment would make it bill the key, not the subscription.
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("ANTHROPIC_AUTH_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Fail::Service {
                message: format!("Claude Code did not start: {error}"),
                fatal: error.kind() == std::io::ErrorKind::NotFound,
                shown: None,
            })?;
        let (stdin, stdout, stderr) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let child = Arc::new(Mutex::new(child));
        let (tell, told) = mpsc::channel();
        // It can leave before it has read the question, and says why elsewhere.
        let prompt = prompt.to_owned();
        thread::spawn(move || stdin.map(|mut stdin| stdin.write_all(prompt.as_bytes())));
        let errors = thread::spawn(move || {
            let mut text = Vec::new();
            let _ = stderr.map(|stderr| stderr.take(64 * 1024).read_to_end(&mut text));
            String::from_utf8_lossy(&text).trim().to_owned()
        });
        let lines = tell.clone();
        thread::spawn(move || {
            for line in stdout
                .into_iter()
                .flat_map(|stdout| BufReader::new(stdout).lines())
            {
                let Ok(line) = line else { break };
                let _ = lines.send(Some(line));
            }
            let _ = lines.send(None);
        });
        let (mine, end) = (Arc::clone(&child), tell);
        let _hook = stop.then(move || {
            let _ = lock(&mine).kill();
            let _ = end.send(None);
        });

        let mut early = early.map(|(field, tell)| Early::new(field, tell));
        let mut reply = None;
        let until = Instant::now() + TEN_MINUTES;
        let late = || {
            let _ = lock(&child).kill();
            Fail::service("Claude Code took too long")
        };
        while let Some(line) = told
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .map_err(|_| late())?
        {
            let Ok(mut event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if event["type"] == "result" {
                reply = Some(event.take());
                continue;
            }
            let delta = &event["event"]["delta"];
            let part = delta["partial_json"]
                .as_str()
                .or_else(|| delta["text"].as_str());
            if let (Some(part), Some(early)) = (part, &mut early) {
                early.add(part);
            }
        }
        // Waited for in turns, so that a stop can still end it.
        let code = loop {
            if let Some(status) = lock(&child)
                .try_wait()
                .map_err(|error| Fail::service(error.to_string()))?
            {
                break status;
            }
            if Instant::now() > until {
                return Err(late());
            }
            thread::sleep(Duration::from_millis(5));
        };
        stop.check()?;
        let Some(reply) = reply else {
            let why = errors.join().unwrap_or_default();
            let code = code
                .code()
                .map_or_else(|| "by a signal".into(), |code| code.to_string());
            return Err(Fail::service(format!(
                "Claude Code stopped ({code}): {}",
                cut(&why, 300)
            )));
        };
        let result = reply["result"]
            .as_str()
            .or_else(|| reply["subtype"].as_str())
            .unwrap_or_default();
        if reply["is_error"] == true {
            return Err(Fail::Service {
                message: format!("Claude Code: {}", cut(result, 300)),
                fatal: is_one_of(result, "(?i)log ?in|auth|sign"),
                shown: None,
            });
        }
        let value = match &reply["structured_output"] {
            Value::Null => parse(Some(result), "Claude")?,
            value => value.clone(),
        };
        let count = |name: &str| reply["usage"][name].as_i64().unwrap_or(0);
        let input = count("input_tokens")
            + count("cache_read_input_tokens")
            + count("cache_creation_input_tokens");
        Ok((
            value,
            Usage {
                input,
                output: count("output_tokens"),
            },
        ))
    }
}

/// Stands in for a model that cannot be used, as when its key is missing. A plain
/// command needs no model, so that is a problem only for a step that asks it.
pub struct Broken(pub Fail);

impl Model for Broken {
    fn vision(&self) -> bool {
        false
    }
    fn ask(&self, _: Question) -> Result<(Value, Usage), Fail> {
        Err(self.0.clone())
    }
}
