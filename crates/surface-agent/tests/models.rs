//! A pretend Claude Code is a shell script, so its tests need Unix.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]
mod common;

use common::{png, serve, Asked, Folder};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::Path,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};
use surface_agent::{
    model::{shrunk, Model, Question, Settings},
    step::Usage,
    stop::Stop,
    surface::Picture,
    Fail,
};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

type Answered = (u16, &'static str, Value);
type Got = Arc<Mutex<Vec<Asked>>>;

/// Answers in turn, the last one again and again. The middle part is the headers,
/// which start with the content type.
fn service<const N: usize>(answers: [Answered; N]) -> (Got, String) {
    let got = Got::default();
    let mine = Arc::clone(&got);
    let answers = Mutex::new(VecDeque::from(answers));
    let url = serve(move |asked| {
        mine.lock().unwrap().push(asked);
        let mut answers = answers.lock().unwrap();
        let answer = match answers.len() {
            1 => answers.front().cloned(),
            _ => answers.pop_front(),
        };
        let (status, headers, body) = answer.expect("an answer");
        let body = body
            .as_str()
            .map_or_else(|| body.to_string(), str::to_owned);
        (status, headers, body.into_bytes())
    });
    (got, url)
}

fn ok(body: Value) -> Answered {
    (200, "application/json", body)
}

fn header(asked: &Asked, name: &str) -> Option<String> {
    let mut headers = asked.head.lines().filter_map(|line| line.split_once(": "));
    let found = headers.find(|(is, _)| is.eq_ignore_ascii_case(name));
    found.map(|(_, value)| value.to_owned())
}

fn make(settings: Value, eyes: bool, env: &[(&str, &str)]) -> Result<Box<dyn Model>, Fail> {
    let env = |name: &str| {
        let found = env.iter().find(|(is, _)| *is == name);
        found.map(|(_, value)| value.to_string())
    };
    Settings::read(&settings)
        .map_err(Fail::fatal)?
        .make(eyes, &env)
}

fn model(settings: Value, env: &[(&str, &str)]) -> Box<dyn Model> {
    make(settings, false, env).unwrap_or_else(|why| panic!("no model: {why}"))
}

fn image() -> Picture {
    Picture {
        png: png(1080, 2400),
        width: 1080,
        height: 2400,
    }
}

const SCHEMA: &str = r#"{"type":"object","properties":{"ok":{"type":"boolean"}},"required":["ok"],"additionalProperties":false}"#;

fn schema() -> Value {
    serde_json::from_str(SCHEMA).expect("a schema")
}

/// The usual question: rules, a picture and a schema.
fn ask(model: &dyn Model) -> Result<(Value, Usage), Fail> {
    let (image, stop) = (image(), Stop::default());
    model.ask(Question {
        system: "rules",
        prompt: "what now",
        image: Some(&image),
        schema: SCHEMA,
        stop: &stop,
        early: None,
    })
}

#[test]
fn claude_is_asked_in_the_form_its_newest_models_accept() {
    let content =
        json!([{"type": "thinking", "thinking": ""}, {"type": "text", "text": "{\"ok\":true}"}]);
    let usage = json!({"input_tokens": 7, "output_tokens": 3});
    let reply = json!({"stop_reason": "end_turn", "content": content, "usage": usage});
    let (got, url) = service([ok(reply)]);
    let model = model(
        json!({"kind": "anthropic", "url": url}),
        &[("ANTHROPIC_API_KEY", "k")],
    );
    let answer = (
        json!({"ok": true}),
        Usage {
            input: 7,
            output: 3,
        },
    );
    assert_eq!(ask(&*model), Ok(answer));
    let got = got.lock().unwrap();
    let body = &got[0].body;
    assert_eq!(got[0].path, "/v1/messages");
    assert_eq!(header(&got[0], "x-api-key").as_deref(), Some("k"));
    assert_eq!(body["model"], "claude-opus-5-5");
    let format = json!({"type": "json_schema", "schema": schema()});
    assert_eq!(
        body["output_config"],
        json!({"effort": "medium", "format": format})
    );
    assert_eq!(body["fallbacks"], "default");
    let parts = body["messages"][0]["content"].as_array().expect("content");
    let kinds: Vec<_> = parts.iter().map(|part| part["type"].as_str()).collect();
    assert_eq!(kinds, [Some("image"), Some("text")]);
    for gone in ["temperature", "thinking", "tool_choice"] {
        assert_eq!(body.get(gone), None, "{gone}");
    }
}

#[test]
fn a_refusal_is_final_and_a_cut_answer_is_not_taken_for_a_whole_one() {
    let text = json!([{"type": "text", "text": "{\"ok\":true}"}]);
    let (_, url) = service([
        ok(json!({"stop_reason": "refusal", "content": []})),
        ok(json!({"stop_reason": "max_tokens", "content": text})),
    ]);
    let model = model(
        json!({"kind": "anthropic", "url": url}),
        &[("ANTHROPIC_API_KEY", "k")],
    );
    let refused = ask(&*model).expect_err("a refusal");
    assert!(
        matches!(refused, Fail::Service { fatal: true, .. }),
        "{refused:?}"
    );
    assert!(refused.shown().contains("declined"), "{}", refused.shown());
    let cut = ask(&*model).expect_err("a cut answer");
    assert!(matches!(cut, Fail::Service { fatal: false, .. }), "{cut:?}");
}

#[test]
fn llama_server_and_hosted_models_get_the_picture_and_the_schema() {
    let choice = json!({"finish_reason": "stop", "message": {"content": "{\"ok\":false}"}});
    let usage = json!({"prompt_tokens": 5, "completion_tokens": 1});
    let (got, url) = service([ok(json!({"choices": [choice], "usage": usage}))]);
    let url = format!("{url}/v1/");
    let settings = json!({"kind": "openai", "model": "some-vl", "url": url, "keyEnv": "THEIRS"});
    let model = model(settings, &[("THEIRS", "secret")]);
    assert_eq!(ask(&*model).expect("an answer").0, json!({"ok": false}));
    let got = got.lock().unwrap();
    assert_eq!(got[0].path, "/v1/chat/completions");
    assert_eq!(
        header(&got[0], "authorization").as_deref(),
        Some("Bearer secret")
    );
    let content = &got[0].body["messages"][1]["content"];
    let picture = content[0]["image_url"]["url"].as_str().expect("a picture");
    assert!(
        picture.starts_with("data:image/png;base64,iVBO"),
        "{picture}"
    );
    assert_eq!(
        got[0].body["response_format"]["json_schema"]["schema"],
        schema()
    );
}

#[test]
fn ollama_gets_the_picture_and_the_schema() {
    let message = json!({"content": "{\"ok\":true}"});
    let reply = json!({"message": message, "prompt_eval_count": 4, "eval_count": 2});
    let (got, url) = service([ok(reply)]);
    let model = model(
        json!({"kind": "ollama", "model": "qwen3-vl", "url": url}),
        &[],
    );
    let answer = (
        json!({"ok": true}),
        Usage {
            input: 4,
            output: 2,
        },
    );
    assert_eq!(ask(&*model), Ok(answer));
    let got = got.lock().unwrap();
    let images = got[0].body["messages"][1]["images"].as_array();
    assert_eq!(images.map(Vec::len), Some(1));
    assert_eq!(got[0].body["format"], schema());
}

#[test]
fn a_busy_service_is_asked_again_a_wrong_key_is_not() {
    let ollama = |url: String| model(json!({"kind": "ollama", "model": "m", "url": url}), &[]);
    let fine = ok(json!({"message": {"content": "{\"ok\":true}"}}));
    let slow = (429, "text/plain\r\nretry-after: 0.01", json!("slow down"));
    let (busy, url) = service([slow, fine]);
    ask(&*ollama(url)).expect("an answer");
    assert_eq!(busy.lock().unwrap().len(), 2);
    let (shut, url) = service([(401, "text/plain", json!("bad key"))]);
    let refused = ask(&*ollama(url)).expect_err("a wrong key");
    assert!(
        matches!(refused, Fail::Service { fatal: true, .. }),
        "{refused:?}"
    );
    assert!(!refused.shown().contains("bad key"), "{}", refused.shown());
    assert_eq!(shut.lock().unwrap().len(), 1);
}

#[test]
fn a_place_on_the_shrunk_picture_lands_on_the_right_place_of_the_phone() {
    // The sizes the documentation gives for the smaller limits.
    assert_eq!(shrunk(1920, 1080, 1568, 1568), (1456, 819));
    assert_eq!(shrunk(1075, 1520, 1568, 1568), (924, 1307));
    let big = Picture {
        png: vec![],
        width: 1440,
        height: 3120,
    };
    let claude = model(json!({"kind": "anthropic"}), &[("ANTHROPIC_API_KEY", "k")]);
    let (w, h) = claude.points(&big);
    assert!(w < 1440 && h < 3120);
    assert_eq!(claude.place(&big, w, h), (1439, 3119));
    assert_eq!(claude.points(&image()), (1080, 2400));
    let thousand = model(json!({"kind": "ollama", "model": "m", "points": 1000}), &[]);
    assert_eq!(thousand.place(&big, 500, 5000), (720, 3119));
}

#[test]
fn a_model_s_settings_are_checked_before_they_are_saved() {
    for bad in [
        json!({}),
        json!({"kind": "other"}),
        json!({"kind": "ollama"}),
        json!({"kind": "openai", "model": "m"}),
        json!({"kind": "ollama", "model": "m", "url": "file:///etc"}),
        json!({"kind": "ollama", "model": "m", "points": 5}),
    ] {
        assert!(Settings::read(&bad).is_err(), "{bad}");
    }
    let settings = json!({"kind": "anthropic", "keyEnv": "NOT_SET"});
    let unset = make(settings, false, &[("ANTHROPIC_API_KEY", "ours")]);
    let why = unset.err().expect("its key is not set").to_string();
    assert!(why.contains("NOT_SET"), "{why}");
}

#[test]
fn the_deciding_model_gets_no_picture_once_another_model_is_the_eyes() {
    let settings = json!({"kind": "ollama", "model": "m"});
    let vision = |settings: &Value, eyes| {
        let model = make(settings.clone(), eyes, &[]).expect("a model");
        model.vision()
    };
    assert!(vision(&settings, false));
    assert!(!vision(&settings, true));
    let seeing = json!({"kind": "ollama", "model": "m", "vision": true});
    assert!(vision(&seeing, true));
}

/// A shell script that stands in for Claude Code.
#[cfg(unix)]
fn program(path: &Path, script: &str) {
    let mut new = fs::OpenOptions::new();
    let mut file = new
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(path)
        .expect("a new file");
    write!(file, "#!/bin/sh\n{script}\n").expect("the script");
}

#[cfg(unix)]
fn claude_code(path: &Path) -> Box<dyn Model> {
    make(json!({"kind": "claude-code", "program": path}), true, &[]).expect("a model")
}

/// Asks for text, and gives up after 5 seconds.
fn ask_text(
    model: &dyn Model,
    prompt: &str,
    image: Option<&Picture>,
    schema: &str,
) -> Result<(Value, Usage), Fail> {
    let stop = Stop::default();
    let (done, waited) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let stop = &stop;
        scope.spawn(move || {
            if waited.recv_timeout(Duration::from_secs(5)) == Err(mpsc::RecvTimeoutError::Timeout) {
                stop.stop();
            }
        });
        let out = model.ask(Question {
            system: "S",
            prompt,
            image,
            schema,
            stop,
            early: None,
        });
        drop(done);
        out
    })
}

#[cfg(unix)]
#[test]
fn claude_code_answers_from_the_owner_s_sign_in_with_text_only_and_no_key() {
    let dir = Folder::new();
    let path = dir.0.join("claude");
    // Streamed in pieces, as Claude Code does, with a key named like a field inside a string.
    let parts = [
        r#"{"action":"ba"#,
        r#"ck","text":"say \"weighty\": true","#,
        r#""weighty":fal"#,
        r#"se,"memory":"m"}"#,
    ];
    let piece = |part: &&str| {
        let delta = json!({"type": "input_json_delta", "partial_json": part});
        let event = json!({"type": "content_block_delta", "delta": delta});
        json!({"type": "stream_event", "event": event}).to_string()
    };
    let mut lines: Vec<String> = parts.iter().map(piece).collect();
    let answer =
        json!({"action": "back", "text": "say \"weighty\": true", "weighty": false, "memory": "m"});
    let usage = json!({"input_tokens": 3, "cache_read_input_tokens": 4, "output_tokens": 5});
    let result = json!({"type": "result", "is_error": false, "result": "", "structured_output": answer, "usage": usage});
    lines.push(result.to_string());
    let refused =
        json!({"type": "result", "is_error": true, "result": "Not logged in. Please run /login"});
    let script = format!(
        r#"d='{}'
printf '%s\n' "$@" > "$d/args"
cat > "$d/input"
printf '%s' "${{ANTHROPIC_API_KEY-null}}" > "$d/key"
if grep -q fail "$d/input"; then
  printf '%s\n' '{refused}'
  exit 0
fi
cat <<'END'
{}
END"#,
        dir.0.display(),
        lines.join("\n")
    );
    program(&path, &script);
    std::env::set_var("ANTHROPIC_API_KEY", "should-not-pass");
    let model = claude_code(&path);
    assert!(!model.vision());
    let schema = r#"{"type":"object"}"#;
    let mut firsts = Vec::new();
    let stop = Stop::default();
    let out = model.ask(Question {
        system: "S",
        prompt: "the screen",
        image: None,
        schema,
        stop: &stop,
        early: Some(("weighty", &mut |value: &Value| firsts.push(value.clone()))),
    });
    assert_eq!(
        out,
        Ok((
            answer,
            Usage {
                input: 7,
                output: 5
            }
        ))
    );
    let first = json!({"action": "back", "text": "say \"weighty\": true", "weighty": false});
    assert_eq!(
        firsts,
        [first],
        "the first fields came once, before the rest"
    );
    let seen = |name: &str| fs::read_to_string(dir.0.join(name)).expect("what it saw");
    assert_eq!(seen("input"), "the screen");
    assert_eq!(seen("key"), "null");
    let args = seen("args");
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(args[..4], ["-p", "--model", "claude-opus-5-5", "--effort"]);
    let tools = args
        .iter()
        .position(|arg| *arg == "--tools")
        .expect("--tools");
    assert_eq!(args[tools + 1], "");
    let failed = ask_text(&*model, "fail", None, schema).expect_err("not signed in");
    assert!(
        matches!(failed, Fail::Service { fatal: true, .. }),
        "{failed:?}"
    );
    assert!(failed.to_string().contains("logged in"), "{failed}");
    let empty = Picture {
        png: vec![],
        width: 0,
        height: 0,
    };
    let refused = ask_text(&*model, "x", Some(&empty), schema).expect_err("a picture");
    assert!(refused.to_string().contains("text only"), "{refused}");
    let seeing = json!({"kind": "claude-code", "vision": true});
    let seeing = Settings::read(&seeing).expect_err("it cannot see");
    assert!(seeing.contains("text only"), "{seeing}");
    std::env::remove_var("ANTHROPIC_API_KEY");
}

#[cfg(unix)]
#[test]
fn claude_code_that_ends_badly_fails_the_question_not_the_service() {
    let dir = Folder::new();
    let endings = [
        (
            "leaves before it has read the question",
            "echo 'not signed in' >&2; exit 1",
            "stopped (1): not signed in",
        ),
        (
            "answers in words",
            r#"cat > /dev/null; echo '{"type":"result","result":"Sorry"}'"#,
            "no usable answer",
        ),
        (
            "writes a line that is no event",
            "cat > /dev/null; echo null; exit 3",
            "stopped (3)",
        ),
    ];
    // All of them are tried before any of them fails the test.
    let mut wrong = Vec::new();
    for (what, script, reason) in endings {
        let path = dir.0.join(what.replace(' ', "-"));
        program(&path, script);
        // More than a pipe holds, so that some of it is still to be written.
        let asked = ask_text(&*claude_code(&path), &"x".repeat(300_000), None, "{}");
        let right = matches!(&asked, Err(Fail::Service { fatal: false, message, .. }) if message.contains(reason));
        if !right {
            wrong.push(format!("{what}: wanted {reason:?}, got {asked:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Takes one request and answers it. Gives back the body as it came over the
/// wire, which parsing would put in another order.
fn raw_service(reply: Value) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("http://{}", listener.local_addr().expect("its address"));
    let taken = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("a request");
        let mut stream = BufReader::new(stream);
        let mut length = 0;
        let mut line = String::new();
        while line != "\r\n" {
            line.clear();
            assert!(
                stream.read_line(&mut line).expect("a header") > 0,
                "the head was cut off"
            );
            if let Some(size) = line.to_lowercase().strip_prefix("content-length:") {
                length = size.trim().parse().expect("a length");
            }
        }
        let mut body = vec![0; length];
        stream.read_exact(&mut body).expect("the body");
        let reply = reply.to_string();
        let head = format!("HTTP/1.1 200 x\r\nContent-Length: {}\r\n\r\n", reply.len());
        let out = stream.get_mut();
        out.write_all((head + &reply).as_bytes())
            .expect("the answer is taken");
        String::from_utf8(body).expect("text")
    });
    (url, taken)
}

/// Fields that sorting would put in another order.
const ORDERED: &str = r#"{"type":"object","properties":{"action":{"type":"string"},"line":{"type":"integer"},"x":{"type":"integer"},"y":{"type":"integer"},"text":{"type":"string"},"weighty":{"type":"boolean"}},"required":["action","line","x","y","text","weighty"],"additionalProperties":false}"#;

#[cfg(unix)]
#[test]
fn every_kind_of_model_gets_the_schema_with_its_fields_in_the_order_given() {
    let answer = json!({"content": "{}"});
    let services = [
        ("ollama", json!({"message": answer})),
        ("openai", json!({"choices": [{"message": answer}]})),
        (
            "anthropic",
            json!({"content": [{"type": "text", "text": "{}"}]}),
        ),
    ];
    for (kind, reply) in services {
        let (url, taken) = raw_service(reply);
        let settings = json!({"kind": kind, "model": "m", "url": url});
        let model = model(settings, &[("ANTHROPIC_API_KEY", "k")]);
        ask_text(&*model, "what now", None, ORDERED).expect("an answer");
        let body = taken.join().expect("the request");
        assert!(body.contains(ORDERED), "{kind}: {body}");
    }
    let dir = Folder::new();
    let path = dir.0.join("claude");
    let script = format!(
        r#"printf '%s\n' "$@" > '{}'
cat > /dev/null
echo '{{"type":"result","structured_output":{{}}}}'"#,
        dir.0.join("args").display()
    );
    program(&path, &script);
    ask_text(&*claude_code(&path), "what now", None, ORDERED).expect("an answer");
    let args = fs::read_to_string(dir.0.join("args")).expect("what it saw");
    let mut args = args.lines().skip_while(|arg| *arg != "--json-schema");
    assert_eq!(args.nth(1), Some(ORDERED), "claude-code");
}
