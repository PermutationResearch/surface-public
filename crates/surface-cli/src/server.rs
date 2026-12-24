//! Application routes. Transport authentication and body limits live in http.rs.
use crate::accounts;
use crate::world::{Instance, World};
use serde_json::{json, Value};
use surface_core::font;
use surface_optchat::{invoke, run_subagent, view_json, Facts};
use surface_runtime::{condo_script, report_json, AppSpec, Session};

pub type Response = (u16, &'static str, Vec<u8>);
pub type Result<T> = std::result::Result<T, ApiError>;
#[derive(Debug)]
pub struct ApiError(pub u16, pub String);
impl ApiError {
    pub fn bad(reason: impl ToString) -> Self {
        Self(400, reason.to_string())
    }
    pub fn missing() -> Self {
        Self(404, "not found".into())
    }
    pub fn internal(reason: impl ToString) -> Self {
        Self(500, reason.to_string())
    }
    pub fn storage(reason: impl ToString) -> Self {
        eprintln!("storage: {}", reason.to_string());
        Self::internal("persistence failed")
    }
    pub fn response(self) -> Response {
        let mut response = ok(json!({"ok":false,"status":self.0,"detail":self.1}));
        response.0 = self.0;
        response
    }
}
pub fn ok(value: Value) -> Response {
    (200, "application/json", value.to_string().into_bytes())
}
fn object(body: &[u8]) -> Result<Value> {
    let value: Value = serde_json::from_slice(body).map_err(ApiError::bad)?;
    if !value.is_object() {
        return Err(ApiError::bad("expected JSON object"));
    }
    Ok(value)
}
pub fn dashboard(key: &str) -> Response {
    // The only nonempty value is a fresh hexadecimal ID for this server process.
    let html = include_str!("home.html").replacen("__SURFACE_DASHBOARD_KEY__", key, 1);
    (200, "text/html; charset=utf-8", html.into_bytes())
}

pub fn dispatch(
    world: &World,
    method: &str,
    path: &str,
    body: &[u8],
    content_type: &str,
) -> Result<Response> {
    let (path, args) = path.split_once('?').unwrap_or((path, ""));
    let parts = path.trim_start_matches('/').split('/').collect::<Vec<_>>();
    match (method, parts.as_slice()) {
        ("GET", ["health"]) => Ok(ok(json!({"ok":true}))),
        ("GET", ["" | "canvas"]) => Ok(dashboard("")),
        ("GET", ["inter-regular.otf"]) => Ok((200, "font/otf", font::REGULAR.to_vec())),
        ("GET", ["inter-semibold.otf"]) => Ok((200, "font/otf", font::SEMIBOLD.to_vec())),
        ("GET", ["favicon.ico"]) => Ok((204, "image/x-icon", vec![])),
        ("GET", ["paint.wasm"]) => Ok((
            200,
            "application/wasm",
            include_bytes!("../paint.wasm").to_vec(),
        )),
        ("GET", ["v1", "capabilities"]) => Ok(ok(capabilities())),
        ("GET", ["v1", "health"]) => Ok(ok(accounts::health())),
        ("GET", ["v1", "apps"]) => Ok(ok(apps(world))),
        ("GET", ["v1", "sessions"]) => Ok(ok(json!({"sessions":world.summaries()}))),
        ("GET", ["v1", "chats"]) => Ok(ok(json!({"chats":chats(world.summaries())}))),
        ("POST", ["v1", kind @ ("sessions" | "chats")]) => {
            let value = object(body)?;
            Ok(ok(world.open(&value, *kind == "chats")?))
        }
        (_, ["v1", "sessions", key, rest @ ..]) if world.builds.has(key) => {
            let value = if method == "POST" {
                object(body)?
            } else {
                Value::Null
            };
            world.builds.route(key, method, rest, &value)
        }
        (_, ["v1", kind @ ("sessions" | "chats"), key, rest @ ..])
            if rest.len() <= 1 || rest.len() == 2 && matches!(rest[0], "notes" | "frames") =>
        {
            let is_chat = *kind == "chats";
            let suffix = key
                .strip_prefix(if is_chat { 'c' } else { 's' })
                .ok_or_else(ApiError::missing)?;
            let id = format!("s{suffix}");
            let entry = world.entry(&id)?;
            let mut state = entry.lock()?;
            if is_chat && state.chat.is_none() {
                return Err(ApiError::missing());
            }
            let action = rest.first().copied().unwrap_or("");
            let raw = method == "POST" && action == "diff" && content_type == "image/png";
            let value = if method == "POST" && !raw {
                object(body)?
            } else {
                Value::Null
            };
            if (method == "DELETE" && rest.is_empty())
                || (is_chat
                    && method == "POST"
                    && action == "messages"
                    && value["tool"] == "surface.close")
            {
                world.close(&id, &mut state);
                return Ok(ok(json!({"ok":true,"output":{"ok":true,"closed":true}})));
            }
            let response = if let ("log" | "notes", false) = (action, is_chat) {
                record_route(&mut state, method, rest, &value)
            } else if let ("GET", false, ["frames", name]) = (method, is_chat, rest) {
                frame(&state.session, name)
            } else if is_chat {
                chat_route(&mut state, method, action, &value)
            } else {
                session_route(
                    &mut state,
                    &id,
                    method,
                    action,
                    &value,
                    raw.then_some(body),
                    args,
                )
            };
            if method == "POST" {
                entry.refresh(&id, &state);
                if matches!(action, "actions" | "subagents")
                    || (action == "messages" && value.get("tool").is_some())
                {
                    world.checkpoint(&state)?;
                }
            }
            response
        }
        _ => Err(ApiError::missing()),
    }
}

pub fn chats(summaries: Vec<Value>) -> Vec<Value> {
    summaries
        .into_iter()
        .filter_map(|mut s| s["chat"].is_object().then(|| s["chat"].take()))
        .collect()
}

/// A screen that was shown, or its picture when the name ends in `.png`.
fn frame(session: &Session, name: &str) -> Result<Response> {
    let number = name.strip_suffix(".png").unwrap_or(name);
    let revision = number.parse().map_err(|_| ApiError::missing())?;
    if name.ends_with(".png") {
        let png = session.frame_png(revision).ok_or_else(ApiError::missing)?;
        return Ok((200, "image/png", png));
    }
    let frame = session.frame_json(revision);
    Ok(ok(frame.ok_or_else(ApiError::missing)?))
}

fn session_route(
    state: &mut Instance,
    id: &str,
    method: &str,
    action: &str,
    value: &Value,
    raw: Option<&[u8]>,
    args: &str,
) -> Result<Response> {
    if (method, action) == ("POST", "actions") {
        let mut input = value.clone();
        if let Some(fields) = input.as_object_mut() {
            fields.retain(|name, _| !matches!(name.as_str(), "agent" | "by" | "name"));
        }
        let kind = if input.get("actions").is_some() {
            "script"
        } else {
            input["type"].as_str().unwrap_or_default()
        };
        let mut out = record(state, kind, &input, value, |s| {
            report_json(&if kind == "script" {
                s.run_script(&input)
            } else {
                let settle = input.get("settle").and_then(Value::as_bool);
                s.act_json(&input, settle.unwrap_or(true))
            })
        });
        out["open_notes"] = json!(state.notes.waiting());
        return Ok(ok(out));
    }
    let s = &mut state.session;
    let response = match (method, action) {
        ("GET", "") => json!({"id":id,"screen":s.screen()}),
        ("GET", "screen") => s.screen(),
        ("GET", "tree") => s.tree_json(),
        ("GET", "observe") => s.observation(),
        ("GET", "recording") => s.recording(),
        ("GET", "screenshot.png") => {
            return Ok((200, "image/png", surface_core::encode_png(&s.screenshot())))
        }
        ("GET", "stamps") => {
            let stamps = surface_core::collect_stamps(&s.surface, s.clock.opacity);
            let bytes = surface_core::encode_stamps(
                s.surface.width as u32,
                s.surface.height as u32,
                &stamps,
            );
            return Ok((200, "application/octet-stream", bytes));
        }
        ("POST", "diff") => {
            if let Some(bytes) = raw {
                let tolerance = if args.is_empty() {
                    0
                } else {
                    args.strip_prefix("tolerance=")
                        .and_then(|v| v.parse::<u8>().ok())
                        .ok_or_else(|| ApiError::bad("tolerance must be 0..255"))?
                };
                surface_optchat::diff_against(s, bytes, tolerance)
            } else {
                invoke(s, "surface.diff", value)
            }
        }
        _ => return Err(ApiError::missing()),
    };
    Ok(ok(response))
}
/// Run something on the screen and write down who did it, where and how it went.
fn record(
    state: &mut Instance,
    kind: &str,
    input: &Value,
    names: &Value,
    run: impl FnOnce(&mut Session) -> Value,
) -> Value {
    let out = run(&mut state.session);
    let touched = state.session.touched.as_ref();
    let Some(doing) = doing(kind, input, touched.map(|touch| touch.name.as_str())) else {
        return out;
    };
    let activity = &mut state.activity;
    activity.begin(names);
    activity.doing = doing;
    if let Some(touch) = &state.session.touched {
        activity.cursor = Some(touch.at);
    }
    let detail = out["detail"].as_str().unwrap_or_default();
    activity.end(out["ok"] == true, detail);
    out
}

/// None for what only reads the screen. `touched` is the name of what was touched.
pub fn doing(kind: &str, input: &Value, touched: Option<&str>) -> Option<String> {
    let on = |verb: &str| match touched {
        None | Some("") => format!("{verb} the screen"),
        Some(name) => format!("{verb} {name}"),
    };
    Some(match kind {
        "tap" => on("Tapping"),
        "long_press" => on("Holding"),
        "type" => on("Typing in"),
        "swipe" => "Swiping".into(),
        "scroll" if input["dy"].as_f64() < Some(0.0) => "Scrolling up".into(),
        "scroll" => "Scrolling down".into(),
        "back" => "Going back".into(),
        "return" | "enter" => "Pressing return".into(),
        "backspace" => "Deleting a letter".into(),
        "reload" => "Loading the app again".into(),
        "open" => format!("Opening {}", input["url"].as_str().unwrap_or("a link")),
        "assert" => "Checking the screen".into(),
        "wait" => "Waiting".into(),
        "memory" => "Writing something down".into(),
        "script" => "Running a script".into(),
        "subagent" => "Running a task".into(),
        _ => return None,
    })
}

/// What was done on a screen, and the notes left on it.
fn record_route(
    state: &mut Instance,
    method: &str,
    rest: &[&str],
    value: &Value,
) -> Result<Response> {
    Ok(ok(match (method, rest) {
        ("GET", ["log"]) => state.activity.log_json(),
        ("GET", ["notes"]) => state.notes.json(),
        ("POST", ["notes"]) => {
            let app = state.session.app.name.clone();
            state.notes.add(value, &app).map_err(ApiError::bad)?
        }
        ("POST", ["notes", id]) => {
            let id = id.parse().map_err(|_| ApiError::missing())?;
            state.notes.update(id, value).map_err(ApiError::bad)?
        }
        _ => return Err(ApiError::missing()),
    }))
}

/// The apps a simulated screen can open. `example` is a check an agent can run.
fn apps(world: &World) -> Value {
    let app = |(id, app): (&String, &std::sync::Arc<AppSpec>)| {
        let example = (id == "condo").then(condo_script);
        json!({"id": id, "name": app.name, "entry": app.entry, "example": example})
    };
    json!({"apps": world.apps.iter().map(app).collect::<Vec<_>>()})
}

fn chat_route(state: &mut Instance, method: &str, action: &str, value: &Value) -> Result<Response> {
    let c = state.chat.as_mut().ok_or_else(ApiError::missing)?;
    if method == "POST" && matches!(action, "messages" | "subagents") {
        let needed = if action == "subagents" || value.get("tool").is_some() {
            2
        } else {
            1
        };
        if c.len() + needed > surface_optchat::log::MAX_MESSAGES {
            return Err(ApiError(409, "chat is full".into()));
        }
    }
    let index = |field: &str| {
        value[field]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| ApiError::bad(format!("invalid {field}")))
    };
    let out = match (method, action) {
        ("GET", "") => json!({"id":c.id,"session_id":c.session_id,"messages":c.len()}),
        ("GET", "view") => view_json(&c.view()),
        ("GET", "log") => json!({"view":c.log.view_text(65536),"messages":c.len()}),
        ("POST", "zoom") if value.get("n").is_some() => {
            let (id, n) = (index("id")?, index("n")?);
            let text = c.log.try_zoom(id, n).map_err(ApiError::bad)?;
            json!({"text":text,"view":c.log.view_text(65536)})
        }
        ("POST", "zoom") => {
            match value["direction"].as_str() {
                Some("out") => c.zoom_out(),
                Some("in") | None => {
                    let (lo, hi) = (index("lo")?, index("hi")?);
                    if lo >= hi || hi > c.len() {
                        return Err(ApiError::bad("invalid zoom range"));
                    }
                    c.zoom_in(lo, hi);
                }
                _ => return Err(ApiError::bad("invalid zoom direction")),
            }
            view_json(&c.view())
        }
        ("POST", "messages") if value.get("tool").is_some() => {
            let name = value["tool"]
                .as_str()
                .filter(|s| s.len() <= 80)
                .ok_or_else(|| ApiError::bad("invalid tool"))?;
            let input = value.get("input").cloned().unwrap_or(json!({}));
            if !input.is_object() {
                return Err(ApiError::bad("expected tool input object"));
            }
            let kind = name.trim_start_matches("surface.");
            let output = record(state, kind, &input, value, |s| invoke(s, name, &input));
            let waiting = state.notes.waiting();
            let c = state.chat.as_mut().ok_or_else(ApiError::missing)?;
            c.note_tool(name, &input, &output)
                .map_err(ApiError::storage)?;
            json!({"output":output,"view":view_json(&c.view()),"open_notes":waiting})
        }
        ("POST", "messages") => {
            let text = value["text"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| ApiError::bad("expected message text"))?;
            if text.len() > surface_optchat::log::MAX_MESSAGE_BYTES {
                return Err(ApiError(413, "message exceeds 1 MiB".into()));
            }
            c.append("agent", text, Facts::excerpt(text))
                .map_err(ApiError::storage)?;
            json!({"view":view_json(&c.view())})
        }
        ("POST", "subagents") => {
            let task = value["task"]
                .as_str()
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| ApiError::bad("expected task"))?;
            if task.len() > surface_optchat::log::MAX_MESSAGE_BYTES - "started: ".len() {
                return Err(ApiError(413, "task too large".into()));
            }
            let mut chat = state.chat.take().ok_or_else(ApiError::missing)?;
            let mut result = Err(String::new());
            record(state, "subagent", &Value::Null, value, |session| {
                result = run_subagent(&mut chat, session, task);
                result.as_ref().map_or(Value::Null, report_json)
            });
            let view = view_json(&chat.view());
            state.chat = Some(chat);
            let report = result.map_err(ApiError::storage)?;
            json!({"report":report_json(&report),"view":view})
        }
        _ => return Err(ApiError::missing()),
    };
    Ok(ok(out))
}
fn capabilities() -> Value {
    json!({
        "runtime": "local-process",
        "agent_layer": "optchat",
        "components": ["View", "Text", "Button", "ScrollView", "Image", "TextInput", "Pressable", "FlatList", "VStack", "HStack", "List", "TextField", "UIView", "UILabel", "UIButton", "UIScrollView", "UIImageView", "UITextField"],
        "aliases_note": "Unknown component names render as stubs and are logged by name.",
        "tools": ["surface.inspect", "surface.tap", "surface.type", "surface.swipe", "surface.scroll", "surface.back", "surface.open", "surface.assert", "surface.screenshot", "surface.diff", "surface.recording", "surface.memory", "surface.script", "surface.wait", "surface.close"],
        "devices": {"phone": [390, 844, 60], "phone120": [390, 844, 120], "narrow": [320, 568, 60], "tablet": [768, 1024, 60]},
        "host": "local-process",
        "painter": "wasm",
        "optchat_log": "uniichat-jsonl",
        "real_phones": {
            "list": "GET /v1/devices",
            "act": "POST /v1/devices/:id/actions {agent, type, ...}",
            "actions": ["tap", "long_press", "type", "swipe", "scroll", "back", "home", "key", "open", "wait", "assert"],
            "look": "GET /v1/devices/:id/look, then {type: tap, n: line, look: number}",
            "several": "POST /v1/devices/:id/actions {agent, actions: [...], then: look}",
            "together": "POST /v1/devices/actions {agent, phones: [...] or \"all\", type or actions, screen: [width, height] for places}",
            "claim": "POST /v1/devices/claim {agent, seconds}",
            "procedures": "POST /v1/procedures {name, actions: [...], screen}, then POST /v1/procedures/:name/run {agent, phones, from}; each phone goes on where it stopped",
            "copy": "POST /v1/phones {copy: name of a phone that is off, name of the new one}",
            "start": "POST /v1/phones {name, slim, small, lite, force}; the reply has `waiting` when the start is held until memory is free, and {name, cancel: true} takes it out",
            "cloud": "GET /v1/cloud lists the phones on E2B; POST {name, action: start | stop | remove}, where remove deletes all that is on it",
            "slim": "POST /v1/devices/:id/slim {keep: [...]} or {on: false}",
            "numbers": "GET /v1/metrics"
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempWorld(World);
    impl Drop for TempWorld {
        fn drop(&mut self) {
            if self.0.root.exists() {
                std::fs::remove_dir_all(&self.0.root).unwrap();
            }
        }
    }
    fn test_world() -> TempWorld {
        let name = format!("surface-cli-{}", crate::world::random_id().unwrap());
        TempWorld(World::new(std::env::temp_dir().join(name)))
    }
    #[test]
    fn favicon_is_no_content() {
        let world = &test_world().0;
        let (status, _, body) = dispatch(world, "GET", "/favicon.ico", b"", "").unwrap();
        assert_eq!(status, 204);
        assert!(body.is_empty());
    }

    #[test]
    fn chat_tool_drives_the_condo_session() {
        let world = &test_world().0;
        let (status, _, body) = dispatch(
            world,
            "POST",
            "/v1/chats",
            br#"{"app":"condo","budget":6}"#,
            "application/json",
        )
        .unwrap();
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        let created: Value = serde_json::from_slice(&body).unwrap();
        let chat = created["chat"]["id"].as_str().unwrap();
        let path = format!("/v1/chats/{chat}/messages");
        let (status, _, body) = dispatch(
            world,
            "POST",
            &path,
            br#"{"tool":"surface.tap","input":{"query":{"testID":"ticket-t1"}}}"#,
            "application/json",
        )
        .unwrap();
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["output"]["nav"][1], "ticket");
        let (status, _, body) =
            dispatch(world, "GET", &format!("/v1/chats/{chat}/view"), b"", "").unwrap();
        assert_eq!(status, 200);
        let view: Value = serde_json::from_slice(&body).unwrap();
        assert!(view["items"].as_array().unwrap().len() <= 6);
    }

    #[test]
    fn subagent_posts_a_result_and_screenshot_is_png() {
        let world = &test_world().0;
        let (_, _, body) = dispatch(world, "POST", "/v1/chats", b"{}", "").unwrap();
        let created: Value = serde_json::from_slice(&body).unwrap();
        let chat = created["chat"]["id"].as_str().unwrap();
        let session = created["chat"]["session_id"].as_str().unwrap();
        let (status, _, body) = dispatch(
            world,
            "POST",
            &format!("/v1/chats/{chat}/subagents"),
            br#"{"task":"check the lobby ticket and file the heating request"}"#,
            "application/json",
        )
        .unwrap();
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        let (status, kind, png) = dispatch(
            world,
            "GET",
            &format!("/v1/sessions/{session}/screenshot.png"),
            b"",
            "",
        )
        .unwrap();
        assert_eq!(status, 200);
        assert_eq!(kind, "image/png");
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }
}
