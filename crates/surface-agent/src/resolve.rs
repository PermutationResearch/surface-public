//! Turns what a model wants into an action for the phone, or into the reason why
//! not. The reason is a plain sentence, which the model reads as the outcome.
use crate::{
    screen::{
        self, called, is_search, is_weighty, names_along, pattern, quoted, weighty_at, Layer, Line,
        Target,
    },
    surface::Look,
};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

/// The fields of a move, which come first in a model's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub action: String,
    pub line: i64,
    pub x: i64,
    pub y: i64,
    pub text: String,
    pub weighty: bool,
}

impl Plan {
    /// The name of the first field that is missing or of the wrong kind.
    pub fn read(value: &Value) -> Result<Plan, &'static str> {
        let text = |name| value[name].as_str().map(str::to_owned).ok_or(name);
        let whole = |name| {
            let float = || {
                value[name]
                    .as_f64()
                    .filter(|n| n.fract() == 0.0)
                    .map(|n| n as i64)
            };
            value[name].as_i64().or_else(float).ok_or(name)
        };
        Ok(Plan {
            action: text("action")?,
            line: whole("line")?,
            x: whole("x")?,
            y: whole("y")?,
            text: text("text")?,
            weighty: value["weighty"].as_bool().ok_or("weighty")?,
        })
    }

    /// Only these can commit to something. A model that is careful about waiting
    /// or scrolling must not wake the owner for it.
    pub fn commits(&self) -> bool {
        matches!(
            self.action.as_str(),
            "tap" | "long_press" | "enter" | "swipe" | "drag" | "hold_drag" | "open"
        )
    }
}

/// An action, with a name for people to read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Move {
    pub act: Value,
    pub name: String,
    pub typed: Option<String>,
    /// Its name says that it commits to something.
    pub weighty: bool,
    pub target: Option<Target>,
}

type Point = (i64, i64);

/// The screen a move is made on.
pub struct On<'a> {
    pub lines: &'a [Line],
    pub look: &'a Look,
    pub layers: &'a [Layer],
    /// What the owner asked for, in their own words.
    pub goal: &'a str,
    /// A place on the picture as one on the phone.
    pub place: &'a dyn Fn(i64, i64) -> Result<Point, String>,
    /// What is at a place on the phone.
    pub at: &'a dyn Fn(i64, i64) -> Target,
}

static PACKAGE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z0-9_]+)+$"));
static NAME: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[\p{L}\p{N}][\p{L}\p{N}\p{M} .&+'’!()\-]{0,59}$"));
/// The front page of a site, which says little more than its name. Any other
/// address can carry what the phone shows to somebody else, or do something by
/// being opened.
static SITE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^https?://[a-z0-9.-]+/?$"));
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| pattern(r"^https?://\S+$"));

fn target(line: &Line) -> Target {
    Target {
        name: line.name.clone(),
        role: line.role.clone(),
    }
}

fn drag_end(text: &str, line: Option<&Line>, on: &On) -> Result<(Point, String), String> {
    static ONTO: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^line ([0-9]+)$"));
    static POINT: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([0-9]{1,9}) ?, ?([0-9]{1,9})$"));
    static PART: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([0-9]{1,3}) ?%$"));
    if let Some(found) = ONTO.captures(text) {
        let onto = on.lines.iter().find(|line| found[1].parse() == Ok(line.n));
        let onto = onto.ok_or_else(|| format!("there is no line {} on the screen", &found[1]))?;
        return Ok(((onto.x, onto.y), called(&onto.name)));
    }
    let number = |text: &str| text.parse::<i64>().unwrap_or(i64::MAX);
    if let Some(found) = POINT.captures(text) {
        let to = (on.place)(number(&found[1]), number(&found[2]))?;
        return Ok((to, format!("{},{}", to.0, to.1)));
    }
    let part = PART
        .captures(text)
        .map(|found| number(&found[1]))
        .filter(|part| *part <= 100);
    let part = part.ok_or(r#"a drag needs its end in text: "line 7", "x,y" or "70%""#)?;
    let across = line.and_then(|line| Some((line, screen::width_of(on.layers, line)?)));
    let (line, (left, right)) =
        across.ok_or("only a line whose width is known can be dragged by percent")?;
    let x = (left + (right - left) * part as f64 / 100.0).min(right - 1.0);
    Ok(((x.round() as i64, line.y), format!("{part}%")))
}

pub fn resolve(plan: &Plan, on: &On) -> Result<Move, String> {
    let ios = on.look.platform == "ios";
    let line = on
        .lines
        .iter()
        .find(|line| plan.line > 0 && line.n == plan.line);
    if plan.line > 0 && line.is_none() {
        return Err(format!("there is no line {} on the screen", plan.line));
    }
    let nowhere = line.is_none() && plan.x <= 0 && plan.y <= 0;
    let text = plan.text.as_str();
    let simple = |act: Value, name: String| {
        Ok(Move {
            act,
            name,
            ..Move::default()
        })
    };
    match plan.action.as_str() {
        "tap" | "long_press" => {
            let verb = if plan.action == "tap" { "tap" } else { "hold" };
            if nowhere {
                return Err("a tap needs a line, or x and y".into());
            }
            let (act, mut name, mut target, (x, y)) = if let Some(line) = line {
                let act = json!({"type": plan.action, "n": line.n, "look": on.look.look});
                let name = format!("{verb} {}", called(&line.name));
                (act, name, target(line), (line.x, line.y))
            } else {
                let (x, y) = (on.place)(plan.x, plan.y)?;
                let under = (on.at)(x, y);
                let what = if under.name.is_empty() {
                    "the screen".into()
                } else {
                    called(&under.name)
                };
                (
                    json!({"type": plan.action, "x": x, "y": y}),
                    format!("{verb} {what} at {x},{y}"),
                    under,
                    (x, y),
                )
            };
            let field = target.role == "textbox";
            let mut weighty = !field && is_weighty(&target.name);
            if !field && !weighty {
                let size = (on.look.width, on.look.height);
                if let Some(presses) = weighty_at(on.layers, x, y, size) {
                    name = format!("{name}, which presses {}", called(&presses));
                    target.name = presses;
                    weighty = true;
                }
            }
            Ok(Move {
                act,
                name,
                typed: None,
                weighty,
                target: Some(target),
            })
        }
        "type" | "retype" => {
            if text.is_empty() {
                return Err("there was no text to type".into());
            }
            if text.chars().count() > 2000 {
                return Err("type at most 2000 characters in a step".into());
            }
            // Typed out, a new line is the Enter key and a tab leaves the field.
            if text.contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
                return Err("text cannot hold Enter, a new line or a tab: type one line, and use enter to press Enter".into());
            }
            let mut act = json!({"type": "type", "text": text});
            if let Some(line) = line {
                // Some fields, such as Android's own for addresses, pass for plain text.
                if !["textbox", "text"].contains(&line.role.as_str()) {
                    return Err(format!("line {} is not a field", line.n));
                }
                act["n"] = line.n.into();
                act["look"] = on.look.look.into();
            }
            if plan.action == "retype" {
                act["replace"] = true.into();
            }
            let name = format!("{} {}", plan.action, quoted(text));
            Ok(Move {
                act,
                name,
                typed: Some(text.into()),
                ..Move::default()
            })
        }
        "enter" => {
            let field = on.lines.iter().find(|line| line.focused);
            let place = field
                .map(|field| format!(" in {}", called(&field.name)))
                .unwrap_or_default();
            Ok(Move {
                act: json!({"type": "key", "key": "enter"}),
                name: format!("press Enter{place}"),
                typed: None,
                weighty: !field.is_some_and(|field| is_search(&field.name)),
                target: Some(field.map(target).unwrap_or_default()),
            })
        }
        "scroll" => {
            let part = match text {
                "down" => 0.5,
                "up" => -0.5,
                _ => return Err("scroll needs down or up".into()),
            };
            let dy = (on.look.height * part).round() as i64;
            simple(
                json!({"type": "scroll", "dy": dy}),
                format!("scroll {text}"),
            )
        }
        "swipe" => {
            let (from, to) = match text {
                "left" => (0.85, 0.15),
                "right" => (0.15, 0.85),
                _ => return Err("swipe needs left or right".into()),
            };
            let end = |part: f64| {
                (
                    (on.look.width * part).round() as i64,
                    (on.look.height * 0.5).round() as i64,
                )
            };
            let (from, to) = (end(from), end(to));
            // The words of a "slide to pay" can be anywhere on its way.
            let passed = names_along(on.layers, from, to);
            let weighty = passed.into_iter().find(|name| is_weighty(name));
            Ok(Move {
                act: json!({"type": "swipe", "from": from, "to": to, "ms": 250}),
                name: format!("swipe {text}"),
                typed: None,
                weighty: weighty.is_some(),
                target: weighty.map(|name| Target {
                    name,
                    role: String::new(),
                }),
            })
        }
        "drag" | "hold_drag" => {
            let hold = plan.action == "hold_drag";
            if hold && ios {
                return Err("an iPhone cannot be held before a drag here".into());
            }
            if nowhere {
                return Err("a drag needs a line, or x and y, to start from".into());
            }
            let from =
                line.map_or_else(|| (on.place)(plan.x, plan.y), |line| Ok((line.x, line.y)))?;
            let (to, place) = drag_end(text, line, on)?;
            let inside = |at: i64, size: f64| at >= 0 && (at as f64) < size;
            if !inside(to.0, on.look.width) || !inside(to.1, on.look.height) {
                return Err("the drag ends outside the screen".into());
            }
            let start = line.map_or_else(|| (on.at)(from.0, from.1), target);
            // The words of a "slide to pay" can be anywhere on its way. What is
            // picked up passes over the rest of its list, so only its two ends count.
            let mut names = vec![start.name.clone(), (on.at)(to.0, to.1).name];
            if hold {
                names.extend(names_along(on.layers, from, from));
                names.extend(names_along(on.layers, to, to));
            } else {
                names.extend(names_along(on.layers, from, to));
            }
            let weighty = names.into_iter().find(|name| is_weighty(name));
            let mut act = json!({"type": "swipe", "from": from, "to": to, "ms": 800});
            if hold {
                act["hold"] = true.into();
            }
            let verb = if hold { "hold and drag" } else { "drag" };
            let what = match start.name.as_str() {
                "" => format!("from {},{}", from.0, from.1),
                name => called(name),
            };
            Ok(Move {
                act,
                name: format!("{verb} {what} to {place}"),
                typed: None,
                weighty: weighty.is_some(),
                target: Some(Target {
                    name: weighty.unwrap_or(start.name),
                    role: start.role,
                }),
            })
        }
        "back" | "home" => simple(json!({"type": plan.action}), format!("go {}", plan.action)),
        "open" if ADDRESS.is_match(text) => Ok(Move {
            act: json!({"type": "open", "url": text}),
            name: format!("open {text}"),
            weighty: !SITE.is_match(text) && !on.goal.contains(text),
            ..Move::default()
        }),
        "open" if PACKAGE.is_match(text) || (!ios && NAME.is_match(text)) => {
            simple(json!({"type": "open", "app": text}), format!("open {text}"))
        }
        "open" if ios => Err("open needs an app's bundle id, or an https address".into()),
        "open" => Err("open needs an app's name or package name, or an https address".into()),
        "wait" => simple(json!({"type": "wait", "ms": 2000}), "wait".into()),
        action => Err(format!("there is no action {action}")),
    }
}

/// A goal that is one plain command needs no model: the step for it.
pub fn instant(goal: &str, platform: &str) -> Option<Plan> {
    static SPACE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s+"));
    static OPEN: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i)^open (the )?(\S+(?: \S+){0,3}?)( app)?$"));
    static MORE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(?i)\b(and|then|to|with|in|on|from|for|about|et|puis|avec|dans|sur|pour)\b")
    });
    let said = goal.trim().trim_end_matches(['.', '!']);
    let said = SPACE.replace_all(said, " ");
    let make = |action: &str, text: &str| {
        Some(Plan {
            action: action.into(),
            text: text.into(),
            ..Plan::default()
        })
    };
    match said.to_lowercase().as_str() {
        "home" | "go home" => return make("home", ""),
        "back" | "go back" => return make("back", ""),
        "scroll down" => return make("scroll", "down"),
        "scroll up" => return make("scroll", "up"),
        _ => {}
    }
    let open = OPEN.captures(&said)?;
    let name = &open[2];
    let ios = platform == "ios";
    // Apps that go by another name than the phone's own. Android opens any other
    // by the name it shows. iOS opens only these.
    let app = match (ios, name.to_lowercase().as_str()) {
        (false, "settings") => "com.android.settings",
        (true, "settings") => "com.apple.Preferences",
        (true, "safari") => "com.apple.mobilesafari",
        (true, "messages") => "com.apple.MobileSMS",
        (true, "camera") => "com.apple.camera",
        (true, "photos") => "com.apple.mobileslideshow",
        _ => name,
    };
    if ADDRESS.is_match(app) || PACKAGE.is_match(app) {
        return make("open", app);
    }
    // "The chat" is something on the screen, and "chat with Ana" is more than a
    // name. Both are for the model.
    let on_screen = open.get(1).is_some() && open.get(3).is_none();
    let is_app = !ios && !on_screen && NAME.is_match(app) && !MORE.is_match(app);
    is_app.then(|| make("open", app)).flatten()
}
