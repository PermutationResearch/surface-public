//! A subset of Kotlin Compose, read into the element tree.
//!
//! The screen is the first composable that no other in the file calls. Those it
//! calls without values are put in their place. What only a running program
//! knows is left out: of an `if` the `else` branch is shown. A composable that
//! Surface does not know becomes a named stub, so that nothing goes missing
//! unseen.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::spec::{NodeSpec, PressSpec};
use crate::syntax::{strip_comments, MAX_DEPTH};

type Funs = BTreeMap<String, String>;

pub fn parse_compose(source: &str) -> Result<NodeSpec, String> {
    let (text, _) = strip_comments(source, false)?;
    let (funs, order) = functions(&text)?;
    let called = |name: &String| {
        let call = format!("{name}(");
        funs.iter()
            .any(|(other, body)| other != name && body.contains(&call))
    };
    let is_screen = |name: &&String| name.starts_with(|c: char| c.is_ascii_uppercase());
    let entry = order
        .iter()
        .filter(is_screen)
        .find(|name| !called(name))
        .or_else(|| order.iter().find(is_screen))
        .ok_or("expected a @Composable function")?;
    let mut nodes = Reader::new(&funs[entry], &funs, "", 0)?.items()?;
    if nodes.is_empty() {
        return Err(format!("{entry} shows nothing that Surface can read"));
    }
    if nodes.len() == 1 {
        return Ok(nodes.remove(0));
    }
    Ok(group("Fragment", nodes)).map(|all| group("View", vec![all]))
}

/// Every `fun Name(...) { ... }`, and their names as they come.
fn functions(text: &str) -> Result<(Funs, Vec<String>), String> {
    let (mut funs, mut order) = (Funs::new(), Vec::new());
    let mut code = Code { text, i: 0 };
    while !code.rest().is_empty() {
        let before = code.i;
        if code.ident() == "fun" {
            code.space();
            let name = code.ident().to_string();
            code.space();
            if !name.is_empty() && code.rest().starts_with('(') {
                code.group()?;
                let end = code.rest().find(['{', '=']);
                if let Some(open) = end.filter(|&at| code.rest()[at..].starts_with('{')) {
                    code.i += open;
                    let body = code.group()?.to_string();
                    if !funs.contains_key(&name) {
                        order.push(name.clone());
                    }
                    funs.insert(name, body);
                }
            }
        }
        if code.i == before {
            // Classes hold functions too, so their braces are looked into.
            match code.rest().starts_with(['{', '}', '(', ')', '[', ']']) {
                true => code.i += 1,
                false => code.one()?,
            }
        }
    }
    Ok((funs, order))
}

fn group(kind: &str, children: Vec<NodeSpec>) -> NodeSpec {
    NodeSpec {
        kind: kind.into(),
        children,
        ..NodeSpec::default()
    }
}

/// Walks over Kotlin without splitting strings or brackets.
#[derive(Clone, Copy)]
struct Code<'a> {
    text: &'a str,
    i: usize,
}

impl<'a> Code<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.i..]
    }

    fn space(&mut self) {
        self.i = self.text.len() - self.rest().trim_start().len();
    }

    /// A name, or nothing when there is none here.
    fn ident(&mut self) -> &'a str {
        let rest = self.rest();
        if rest.starts_with(|c: char| c.is_ascii_digit()) {
            return "";
        }
        let end = rest
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        self.i += end;
        &rest[..end]
    }

    /// Pass one character, or a whole string.
    fn one(&mut self) -> Result<(), String> {
        let rest = self.rest();
        let mut chars = rest.chars();
        let Some(first) = chars.next() else {
            return Ok(());
        };
        if let Some(raw) = rest.strip_prefix("\"\"\"") {
            let end = raw.find("\"\"\"").ok_or("unclosed string")?;
            self.i += end + 6;
            return Ok(());
        }
        if !matches!(first, '"' | '\'') {
            self.i += first.len_utf8();
            return Ok(());
        }
        let mut escaped = false;
        for (at, c) in rest.char_indices().skip(1) {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                _ if c == first => {
                    self.i += at + 1;
                    return Ok(());
                }
                _ => {}
            }
        }
        Err("unclosed string".into())
    }

    /// Pass the brackets that open here, and give what is between them.
    fn group(&mut self) -> Result<&'a str, String> {
        let start = self.i + 1;
        let mut depth = 0usize;
        loop {
            match self.rest().chars().next() {
                Some('(' | '[' | '{') => depth += 1,
                Some(')' | ']' | '}') => depth = depth.saturating_sub(1),
                None => return Err("unclosed bracket".into()),
                _ => {}
            }
            self.one()?;
            if depth == 0 {
                return Ok(&self.text[start..self.i - 1]);
            }
        }
    }

    /// Pass up to one of `ends`, or all of it, brackets whole.
    fn until(&mut self, ends: &[char]) -> Result<&'a str, String> {
        let start = self.i;
        while let Some(c) = self.rest().chars().next() {
            if ends.contains(&c) {
                break;
            }
            match c {
                '(' | '[' | '{' => drop(self.group()?),
                _ => self.one()?,
            }
        }
        Ok(self.text[start..self.i].trim())
    }
}

/// The values of a call, some with their names.
struct Args<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Args<'a> {
    fn read(text: &'a str) -> Result<Self, String> {
        let mut code = Code { text, i: 0 };
        let mut all = Vec::new();
        while !code.rest().is_empty() {
            let part = code.until(&[','])?;
            code.i = (code.i + 1).min(text.len());
            let mut named = Code { text: part, i: 0 };
            let name = named.ident();
            named.space();
            let value = named.rest().strip_prefix('=');
            match value.filter(|value| !name.is_empty() && !value.starts_with('=')) {
                Some(value) => all.push((name, value.trim())),
                None if !part.is_empty() => all.push(("", part)),
                None => {}
            }
        }
        Ok(Self(all))
    }

    fn get(&self, name: &str) -> Option<&'a str> {
        let found = self.0.iter().find(|(given, _)| *given == name);
        found.map(|(_, value)| *value)
    }

    /// The value with this name, or the first without any.
    fn first(&self, name: &str) -> Option<&'a str> {
        self.get(name).or_else(|| {
            let (given, value) = self.0.first()?;
            given.is_empty().then_some(*value)
        })
    }

    fn modifier(&self) -> &'a str {
        let is = |value: &&str| value.starts_with("Modifier") || value.starts_with("modifier");
        self.get("modifier")
            .or_else(|| self.0.iter().map(|(_, value)| *value).find(is))
            .unwrap_or("")
    }
}

struct Reader<'a> {
    code: Code<'a>,
    funs: &'a Funs,
    /// What the list that this is in calls its item.
    item: &'a str,
    depth: usize,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str, funs: &'a Funs, item: &'a str, depth: usize) -> Result<Self, String> {
        if depth >= MAX_DEPTH {
            return Err("Compose nesting limit exceeded".into());
        }
        let code = Code { text, i: 0 };
        Ok(Self {
            code,
            funs,
            item,
            depth,
        })
    }

    fn inside(&self, text: &'a str) -> Result<Vec<NodeSpec>, String> {
        self.inside_of(text, self.item)
    }

    fn inside_of(&self, text: &'a str, item: &'a str) -> Result<Vec<NodeSpec>, String> {
        Reader::new(text, self.funs, item, self.depth + 1)?.items()
    }

    /// What the block given as this value shows.
    fn slot(&self, value: Option<&'a str>) -> Result<Vec<NodeSpec>, String> {
        let block = value.and_then(|value| value.strip_prefix('{')?.strip_suffix('}'));
        block.map_or(Ok(Vec::new()), |block| self.inside(block))
    }

    fn items(&mut self) -> Result<Vec<NodeSpec>, String> {
        let mut out = Vec::new();
        loop {
            self.code.space();
            if self.code.rest().is_empty() {
                return Ok(out);
            }
            let mut ahead = self.code;
            let mut name = ahead.ident();
            let start = self.code.i;
            while !name.is_empty() && ahead.rest().starts_with('.') {
                ahead.i += 1;
                if ahead.ident().is_empty() {
                    break;
                }
                name = &self.code.text[start..ahead.i];
            }
            ahead.space();
            let opens = ahead.rest().starts_with(['(', '{']);
            if name.is_empty() || !opens || matches!(name, "val" | "var" | "return") {
                // It shows nothing: a value, an assignment, or the start of a
                // block that names what it is given.
                if self.code.until(&['\n', ';'])?.is_empty() {
                    self.code.one()?;
                }
                continue;
            }
            self.code = ahead;
            let args = match self.code.rest().starts_with('(') {
                true => self.code.group()?,
                false => "",
            };
            let after = self.code;
            self.code.space();
            let block = if self.code.rest().starts_with('{') {
                Some(self.code.group()?)
            } else {
                self.code = after;
                None
            };
            if name == "if" {
                self.branches(block, &mut out)?;
                continue;
            }
            // What is asked of a call's outcome changes nothing here.
            while self.code.rest().starts_with('.') {
                self.code.i += 1;
                self.code.ident();
                if self.code.rest().starts_with('(') {
                    self.code.group()?;
                }
            }
            self.call(name, &Args::read(args)?, block, &mut out)?;
        }
    }

    /// The rest of an `if`. Its condition counts as not met.
    fn branches(&mut self, block: Option<&'a str>, out: &mut Vec<NodeSpec>) -> Result<(), String> {
        if block.is_none() {
            // One thing without braces.
            self.code.until(&['\n', ';'])?;
        }
        let mut ahead = self.code;
        ahead.space();
        if ahead.ident() != "else" {
            return Ok(());
        }
        ahead.space();
        self.code = ahead;
        if self.code.rest().starts_with('{') {
            let shown = self.code.group()?;
            out.extend(self.inside(shown)?);
        }
        Ok(())
    }

    fn call(
        &self,
        name: &str,
        args: &Args<'a>,
        block: Option<&'a str>,
        out: &mut Vec<NodeSpec>,
    ) -> Result<(), String> {
        let block = block.unwrap_or("");
        let list = match name.strip_suffix(".forEach") {
            Some(list) => Some(list),
            None if name == "items" => Some(args.first("items").unwrap_or("")),
            None => None,
        };
        if let Some(list) = list {
            let item = block.split_once("->").map_or("it", |(item, _)| item.trim());
            for mut node in self.inside_of(block, item)? {
                node.repeat_from = list.rsplit('.').next().unwrap_or(list).into();
                out.push(node);
            }
            return Ok(());
        }
        let mut node = NodeSpec::default();
        let mut style = Map::new();
        match name {
            "Column" | "LazyColumn" | "Row" | "LazyRow" => {
                let row = name.ends_with("Row");
                node.kind = if name.starts_with("Lazy") {
                    "ScrollView".into()
                } else {
                    "View".into()
                };
                style.insert(
                    "flexDirection".into(),
                    if row { "row" } else { "column" }.into(),
                );
                let (along, across) = match row {
                    true => ("horizontalArrangement", "verticalAlignment"),
                    false => ("verticalArrangement", "horizontalAlignment"),
                };
                arrange(args.get(along).unwrap_or(""), &mut style);
                style.insert(
                    "alignItems".into(),
                    aligned(args.get(across).unwrap_or("")).into(),
                );
                node.children = self.inside(block)?;
            }
            "Box" | "Card" | "ElevatedCard" | "OutlinedCard" | "Surface" => {
                node.kind = "View".into();
                let place = args.get("contentAlignment").unwrap_or("");
                if place.ends_with(".Center") {
                    style.insert("justifyContent".into(), "center".into());
                    style.insert("alignItems".into(), "center".into());
                } else {
                    style.insert("alignItems".into(), "flex-start".into());
                }
                if let Some(color) = args.get("color").and_then(color) {
                    style.insert("backgroundColor".into(), color.into());
                }
                node.children = self.inside(block)?;
            }
            "Scaffold" => {
                node.kind = "Fragment".into();
                node.children = self.slot(args.get("topBar"))?;
                node.children.extend(self.inside(block)?);
                node.children.extend(self.slot(args.get("bottomBar"))?);
            }
            "TopAppBar" | "CenterAlignedTopAppBar" => {
                node.kind = "View".into();
                style.insert("flexDirection".into(), "row".into());
                style.insert("padding".into(), 16.into());
                node.children = self.slot(args.get("navigationIcon"))?;
                node.children.extend(self.slot(args.first("title"))?);
            }
            "Text" => {
                node.kind = "Text".into();
                node.text = self.words(args.first("text").unwrap_or(""));
                node.label = node.text.clone();
                words_look(args, &mut style);
            }
            "Button"
            | "TextButton"
            | "OutlinedButton"
            | "FilledTonalButton"
            | "IconButton"
            | "FloatingActionButton" => {
                node.kind = "Button".into();
                node.on_press = args.first("onClick").and_then(|what| self.press(what));
                let inside = self.inside(block)?;
                node.label = first_words(&inside).unwrap_or_default();
                node.text = node.label.clone();
                if name != "Button" && name != "FloatingActionButton" {
                    style.insert("backgroundColor".into(), "#00000000".into());
                    style.insert("color".into(), "#2563eb".into());
                }
            }
            "TextField" | "OutlinedTextField" | "BasicTextField" => {
                node.kind = "TextField".into();
                let value = args.first("value").unwrap_or("");
                node.name = Code { text: value, i: 0 }.ident().into();
                node.label = first_words(&self.slot(args.get("label"))?).unwrap_or_default();
                let hint = first_words(&self.slot(args.get("placeholder"))?);
                node.placeholder = hint.unwrap_or_else(|| node.label.clone());
            }
            "Image" | "AsyncImage" | "Icon" => {
                node.kind = "Image".into();
                let from = args.first("painter").or_else(|| args.get("model"));
                node.src = from.map(|from| self.source(from)).unwrap_or_default();
                node.label = self.words(args.get("contentDescription").unwrap_or(""));
                let fit = match args.get("contentScale").unwrap_or("") {
                    "ContentScale.Crop" => "cover",
                    "ContentScale.FillBounds" => "stretch",
                    "ContentScale.None" | "ContentScale.Inside" => "center",
                    _ => "contain",
                };
                style.insert("resizeMode".into(), fit.into());
            }
            "Spacer" => node.kind = "View".into(),
            "Divider" | "HorizontalDivider" => {
                node.kind = "View".into();
                style.insert("width".into(), "100%".into());
                style.insert("height".into(), 1.into());
                style.insert("backgroundColor".into(), "#d9dbe0".into());
            }
            // They show only what is in them.
            _ if name == "item" || name.ends_with("Theme") => {
                out.extend(self.inside(block)?);
                return Ok(());
            }
            _ if args.0.is_empty() && self.funs.contains_key(name) => {
                out.extend(self.inside(&self.funs[name])?);
                return Ok(());
            }
            // Composables have a capital, and other functions show nothing.
            _ if name.starts_with(|c: char| c.is_uppercase()) && !name.contains('.') => {
                node.kind = name.into();
            }
            _ => return Ok(()),
        }
        self.modify(args.modifier(), &mut node, &mut style)?;
        node.style = serde_json::from_value(Value::Object(style)).map_err(|err| err.to_string())?;
        out.push(node);
        Ok(())
    }

    /// `Modifier.padding(16.dp).fillMaxWidth()` and so on.
    fn modify(
        &self,
        chain: &'a str,
        node: &mut NodeSpec,
        style: &mut Map<String, Value>,
    ) -> Result<(), String> {
        let mut code = Code { text: chain, i: 0 };
        code.ident();
        let mut steps = Vec::new();
        loop {
            code.space();
            if !code.rest().starts_with('.') {
                break;
            }
            code.i += 1;
            let name = code.ident();
            let args = match code.rest().starts_with('(') {
                true => code.group()?,
                false => "",
            };
            code.space();
            let block = match code.rest().starts_with('{') {
                true => code.group()?,
                false => "",
            };
            steps.push((name, args, block));
        }
        // Room that is asked for before the background is outside of it.
        let look = |(name, ..): &(&str, &str, &str)| matches!(*name, "background" | "border");
        let ground = steps.iter().position(look).unwrap_or(0);
        let outside = steps[..ground].iter().any(|(name, ..)| *name == "padding");
        for (at, (name, args, block)) in steps.iter().enumerate() {
            let args = Args::read(args)?;
            let first = args.0.first().map_or("", |(_, value)| value);
            let size = number(first).map(Value::from);
            let mut set = |key: &str, value: Option<Value>| {
                if let Some(value) = value {
                    style.insert(key.into(), value);
                }
            };
            match *name {
                "padding" => {
                    let kind = if at < ground { "margin" } else { "padding" };
                    for (side, value) in &args.0 {
                        let side = match *side {
                            "horizontal" => "Horizontal",
                            "vertical" => "Vertical",
                            "start" | "left" => "Left",
                            "end" | "right" => "Right",
                            "top" => "Top",
                            "bottom" => "Bottom",
                            _ => "",
                        };
                        set(&format!("{kind}{side}"), number(value).map(Value::from));
                    }
                }
                "fillMaxWidth" if outside => set("alignSelf", Some("stretch".into())),
                "fillMaxWidth" => set("width", Some("100%".into())),
                "fillMaxHeight" => set("height", Some("100%".into())),
                "fillMaxSize" => {
                    set("width", Some("100%".into()));
                    set("flexGrow", Some(1.into()));
                }
                "weight" => set("flex", size),
                "width" => set("width", size),
                "height" => set("height", size),
                "size" => {
                    let tall = args.0.get(1).and_then(|(_, value)| number(value));
                    set("height", tall.map(Value::from).or_else(|| size.clone()));
                    set("width", size);
                }
                "background" => set("backgroundColor", color(first).map(Value::from)),
                "border" => {
                    set("borderWidth", size);
                    let line = args.0.get(1).and_then(|(_, value)| color(value));
                    set("borderColor", line.map(Value::from));
                }
                "clip" => {
                    let round = first.strip_prefix("RoundedCornerShape(");
                    set("borderRadius", round.and_then(number).map(Value::from));
                    set("overflow", Some("hidden".into()));
                }
                "alpha" => set("opacity", size),
                "verticalScroll" => node.kind = "ScrollView".into(),
                "testTag" => node.test_id = self.words(first),
                "clickable" => {
                    let what = args.get("onClick").unwrap_or(block);
                    node.on_press = self.press(what);
                    if node.kind == "View" {
                        node.kind = "Pressable".into();
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Where a press goes. What else it does belongs to the running program.
    fn press(&self, what: &'a str) -> Option<PressSpec> {
        let mut press = PressSpec::default();
        if ["popBackStack(", "navigateUp("]
            .iter()
            .any(|back| what.contains(back))
        {
            press.back = true;
            return Some(press);
        }
        let to = ["navigate(", "go("]
            .iter()
            .find_map(|call| what.split_once(call))?;
        let route = self.words(Code { text: to.1, i: 0 }.until(&[',', ')']).ok()?);
        let (go, param) = route.split_once('/').unwrap_or((&route, ""));
        (press.go, press.param) = (go.into(), param.into());
        (!press.go.is_empty()).then_some(press)
    }

    /// The file or address of a picture.
    fn source(&self, from: &'a str) -> String {
        match from.split_once("R.drawable.") {
            Some((_, name)) => format!("{}.png", Code { text: name, i: 0 }.ident()),
            None => self.words(from),
        }
    }

    /// The words that a value stands for, with the names in it looked up when
    /// the screen is drawn.
    fn words(&self, value: &str) -> String {
        let value = value.trim();
        if let Some(raw) = value.strip_prefix("\"\"\"") {
            return self.filled(raw.split("\"\"\"").next().unwrap_or(""), true);
        }
        if value.starts_with('"') {
            let mut code = Code { text: value, i: 0 };
            let whole = code.one().is_ok();
            return match whole && code.i >= 2 {
                true => self.filled(&value[1..code.i - 1], false),
                false => String::new(),
            };
        }
        self.looked_up(value).unwrap_or_default()
    }

    fn filled(&self, text: &str, raw: bool) -> String {
        let mut out = String::new();
        let mut code = Code { text, i: 0 };
        while let Some(c) = code.rest().chars().next() {
            code.i += c.len_utf8();
            if c == '\\' && !raw {
                let next = code.rest().chars().next().unwrap_or('\\');
                code.i += next.len_utf8().min(code.rest().len());
                match next {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'u' => {
                        let hex = code.rest().get(..4).unwrap_or("");
                        if let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                        {
                            out.push(c);
                            code.i += 4;
                        }
                    }
                    other => out.push(other),
                }
            } else if c == '$' && code.rest().starts_with('{') {
                let end = code.rest().find('}').unwrap_or(code.rest().len());
                let name = &code.rest()[1..end.max(1)];
                out.push_str(&self.looked_up(name).unwrap_or_default());
                code.i = (code.i + end + 1).min(text.len());
            } else if c == '$' && code.rest().starts_with(|c: char| c.is_alphabetic()) {
                let name = code.ident();
                out.push_str(&self.looked_up(name).unwrap_or_default());
            } else {
                out.push(c);
            }
        }
        out
    }

    /// `ticket.title` as Surface looks it up, if it is no more than a name.
    fn looked_up(&self, name: &str) -> Option<String> {
        let name = name.trim();
        let plain = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
        if !name.starts_with(char::is_alphabetic) || !name.chars().all(plain) {
            return None;
        }
        let own = name
            .strip_prefix(self.item)
            .filter(|_| !self.item.is_empty())
            .and_then(|field| field.strip_prefix('.'));
        Some(format!("{{{{{}}}}}", own.unwrap_or(name)))
    }
}

fn first_words(nodes: &[NodeSpec]) -> Option<String> {
    nodes.iter().find_map(|node| match node.label.is_empty() {
        false => Some(node.label.clone()),
        true => first_words(&node.children),
    })
}

fn words_look(args: &Args, style: &mut Map<String, Value>) {
    let kind = args.get("style").unwrap_or("");
    let size = match kind.rsplit('.').next().unwrap_or("") {
        "displayLarge" => Some(57.0),
        "displayMedium" => Some(45.0),
        "displaySmall" => Some(36.0),
        "headlineLarge" => Some(32.0),
        "headlineMedium" => Some(28.0),
        "headlineSmall" => Some(24.0),
        "titleLarge" => Some(22.0),
        "titleMedium" | "bodyLarge" => Some(16.0),
        "titleSmall" | "bodyMedium" | "labelLarge" => Some(14.0),
        "bodySmall" | "labelMedium" => Some(12.0),
        "labelSmall" => Some(11.0),
        _ => None,
    };
    let own = args.get("fontSize").and_then(number).map(f64::from);
    let weight = match args.get("fontWeight").unwrap_or("") {
        "FontWeight.Black" => Some(900),
        "FontWeight.ExtraBold" => Some(800),
        "FontWeight.Bold" => Some(700),
        "FontWeight.SemiBold" => Some(600),
        "FontWeight.Medium" => Some(500),
        "FontWeight.Light" => Some(300),
        other => other
            .strip_prefix("FontWeight.W")
            .and_then(|weight| weight.parse().ok()),
    };
    let align = match args.get("textAlign").unwrap_or("") {
        "TextAlign.Center" => Some("center"),
        "TextAlign.End" | "TextAlign.Right" => Some("right"),
        _ => None,
    };
    let lines = args
        .get("maxLines")
        .and_then(|most| most.parse::<u32>().ok());
    for (key, value) in [
        ("fontSize", own.or(size).map(Value::from)),
        (
            "fontWeight",
            weight.map(|weight: u32| json!(weight.to_string())),
        ),
        ("color", args.get("color").and_then(color).map(Value::from)),
        ("textAlign", align.map(Value::from)),
        (
            "lineHeight",
            args.get("lineHeight").and_then(number).map(Value::from),
        ),
        ("maxLines", lines.map(Value::from)),
    ] {
        if let Some(value) = value {
            style.insert(key.into(), value);
        }
    }
}

/// `Arrangement.spacedBy(8.dp)`, `Arrangement.Center` and so on.
fn arrange(how: &str, style: &mut Map<String, Value>) {
    if let Some(gap) = how.strip_prefix("Arrangement.spacedBy(").and_then(number) {
        style.insert("gap".into(), gap.into());
    }
    let place = match how {
        "Arrangement.Center" => "center",
        "Arrangement.End" | "Arrangement.Bottom" => "flex-end",
        "Arrangement.SpaceBetween" => "space-between",
        "Arrangement.SpaceAround" => "space-around",
        "Arrangement.SpaceEvenly" => "space-evenly",
        _ => return,
    };
    style.insert("justifyContent".into(), place.into());
}

fn aligned(how: &str) -> &'static str {
    match how {
        "Alignment.CenterHorizontally" | "Alignment.CenterVertically" => "center",
        "Alignment.End" | "Alignment.Bottom" => "flex-end",
        _ => "flex-start",
    }
}

/// `16.dp`, `1.5.sp` or `0.5f`.
fn number(text: &str) -> Option<f32> {
    let text = text.trim();
    let digit = |c: char| !c.is_ascii_digit() && c != '.' && c != '-';
    let end = text.find(digit).unwrap_or(text.len());
    text[..end].trim_end_matches('.').parse().ok()
}

fn color(text: &str) -> Option<String> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("Color(0x") {
        let hex = hex.strip_suffix(')')?;
        let good = hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        return good.then(|| format!("#{}{}", &hex[2..], &hex[..2]));
    }
    let named = match text.strip_prefix("Color.")? {
        "Black" => "#000000",
        "White" => "#ffffff",
        "Red" => "#ff0000",
        "Green" => "#00ff00",
        "Blue" => "#0000ff",
        "Yellow" => "#ffff00",
        "Cyan" => "#00ffff",
        "Magenta" => "#ff00ff",
        "Gray" => "#888888",
        "LightGray" => "#cccccc",
        "DarkGray" => "#444444",
        "Transparent" => "#00000000",
        _ => return None,
    };
    Some(named.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r##"
        package org.tickets
        import androidx.compose.material3.*

        @Composable
        fun Header() {
            Text("Open tickets", style = MaterialTheme.typography.titleLarge, color = Color(0xFF112233))
        }

        /* The screen: { not a brace } */
        @Composable
        fun Home(nav: NavController, tickets: List<Ticket>) {
            var query by remember { mutableStateOf("") }
            AppTheme {
                Column(
                    modifier = Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Header()
                    OutlinedTextField(value = query, onValueChange = { query = it }, label = { Text("Search") })
                    if (tickets.isEmpty()) { Text("None") } else { Text("Some, \"quoted\"") }
                    LazyColumn(modifier = Modifier.weight(1f)) {
                        items(tickets) { ticket ->
                            Row(modifier = Modifier.clickable { nav.navigate("ticket/${ticket.id}") }.testTag("row")) {
                                Text("#$count ${ticket.title}")
                                Text(ticket.unit)
                            }
                        }
                    }
                    Chart(tickets)
                    Button(onClick = { nav.navigate("new") }) { Text("New ticket") }
                }
            }
        }
    "##;

    #[test]
    fn a_screen_is_read_with_its_parts_lists_and_presses() {
        let home = parse_compose(HOME).unwrap();
        assert_eq!(home.kind, "View");
        let kinds: Vec<&str> = home.children.iter().map(|one| one.kind.as_str()).collect();
        assert_eq!(
            kinds,
            ["Text", "TextField", "Text", "ScrollView", "Chart", "Button"]
        );
        assert_eq!(home.style.gap, Some(12.0));
        assert_eq!(home.style.padding_horizontal, Some(16.0));
        let head = &home.children[0];
        assert_eq!(head.text, "Open tickets");
        assert_eq!(head.style.font_size, Some(22.0));
        assert_eq!(head.style.color.as_deref(), Some("#112233FF"));
        assert_eq!(home.children[1].name, "query");
        assert_eq!(home.children[1].label, "Search");
        assert_eq!(home.children[2].text, "Some, \"quoted\"");
        let row = &home.children[3].children[0];
        assert_eq!(
            (row.repeat_from.as_str(), row.kind.as_str()),
            ("tickets", "Pressable")
        );
        assert_eq!(row.test_id, "row");
        let press = row.on_press.as_ref().unwrap();
        assert_eq!(
            (press.go.as_str(), press.param.as_str()),
            ("ticket", "{{id}}")
        );
        assert_eq!(row.children[0].text, "#{{count}} {{title}}");
        assert_eq!(row.children[1].text, "{{unit}}");
        let button = &home.children[5];
        assert_eq!(button.label, "New ticket");
        assert_eq!(button.on_press.as_ref().unwrap().go, "new");
    }

    #[test]
    fn room_asked_for_before_the_background_is_outside_it() {
        let read = |chain: &str| {
            parse_compose(&format!("fun A() {{ Box(Modifier{chain}) {{ }} }}"))
                .unwrap()
                .style
        };
        let style = read(".padding(4.dp).background(Color.Red).padding(8.dp)");
        assert_eq!(style.margin, Some(json!(4.0)));
        assert_eq!(style.padding, Some(8.0));
        assert_eq!(style.background_color.as_deref(), Some("#ff0000"));
        assert_eq!(read(".size(40.dp, 1.5.dp)").height, Some(json!(1.5)));
    }

    #[test]
    fn broken_or_endless_source_is_refused() {
        for source in [
            "",
            "val x = 1",
            "fun Home() { Column { Text(\"a\") }",
            "fun Home() { Text(\"a) }",
            "fun Home() { }",
            "fun A() { B() } fun B() { A() }",
        ] {
            assert!(parse_compose(source).is_err(), "{source}");
        }
        let deep = format!(
            "fun A() {{ {}{} }}",
            "Column {".repeat(500),
            "}".repeat(500)
        );
        assert!(parse_compose(&deep).is_err());
    }
}
