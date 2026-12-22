//! Small source front-ends. They cover the component subset and report any
//! other tag or call as that API's name, which the builder turns into a stub.
//!
//! JSX also accepts `StyleSheet.create`, fragments (`<>` and `Fragment`),
//! style arrays, and a `Pressable` callback of the form
//! `({ pressed }) => ({ prop: pressed ? on : off })`. The resting branch is
//! the style that gets painted. The pressed branch stays on the node for a
//! later press-down frame. Any other condition is only known at run time and
//! counts as not met, as most state is when a screen opens.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::spec::{NodeSpec, PressSpec, StyleSpec};

/// How deep elements, blocks and style values may nest. Each level uses the stack.
const MAX_DEPTH: usize = 64;

pub fn parse_jsx(source: &str) -> Result<NodeSpec, String> {
    let cleaned = strip_comments(source, true)?;
    let styles = extract_stylesheets(&cleaned)?;
    let start = first_element(&cleaned).ok_or("jsx has no element")?;
    let mut parser = Parser {
        text: &cleaned,
        i: start,
        styles: &styles,
    };
    let node = parser.element(0)?;
    if parser.rest().trim_start().starts_with('<') {
        return Err("unexpected tag after JSX root".into());
    }
    Ok(node)
}

pub fn parse_swiftui(source: &str) -> Result<NodeSpec, String> {
    let cleaned = strip_comments(source, false)?;
    let styles = BTreeMap::new();
    let mut parser = Parser {
        text: &cleaned,
        i: 0,
        styles: &styles,
    };
    let mut wrappers = 0;
    for keyword in ["struct ", "var "] {
        parser.skip();
        if parser.rest().starts_with(keyword) {
            parser.i += parser
                .rest()
                .find('{')
                .ok_or("expected a SwiftUI declaration body")?
                + 1;
            wrappers += 1;
        }
    }
    let nodes = parser.swift_block_items(wrappers)?;
    if wrappers == 2 && !parser.eat("}") {
        return Err("unclosed SwiftUI struct".into());
    }
    parser.skip();
    if !parser.rest().is_empty() || nodes.is_empty() {
        return Err("expected a complete SwiftUI view".into());
    }
    if nodes.len() == 1 {
        return Ok(nodes.into_iter().next().unwrap());
    }
    Ok(stack("VStack", nodes))
}

struct Parser<'a> {
    text: &'a str,
    i: usize,
    styles: &'a BTreeMap<String, StyleSpec>,
}

/// Where the first element starts. The `<` of a type, as in `useState<string>`,
/// and of a comparison comes right after a name, a number or a bracket. The one of
/// an arrow function's own types, `<T,>`, is followed by a comma or `extends`.
fn first_element(source: &str) -> Option<usize> {
    let opens = |&(at, _): &(usize, &str)| {
        let before = source[..at].trim_end();
        let word = before
            .rsplit(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
            .next()
            .unwrap_or_default();
        let value = !word.is_empty() || before.ends_with([')', ']', '"', '\'', '`']);
        let after = &source[at + 1..];
        let name = after
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.')))
            .unwrap_or(after.len());
        let next = after[name..].trim_start();
        let types = next.starts_with(',') || next.starts_with("extends ");
        let tag = after.starts_with(|c: char| c == '>' || c == '_' || c.is_alphabetic());
        tag && !types && (!value || matches!(word, "return" | "default"))
    };
    let all = || source.match_indices('<');
    all().find(opens).or_else(|| all().next()).map(|(at, _)| at)
}

/// The characters that JSX text and plain attributes write by name or number.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest.find(';').and_then(|end| {
            let name = &rest[1..end];
            let ch = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "copy" => '\u{a9}',
                "hellip" => '\u{2026}',
                "ndash" => '\u{2013}',
                "mdash" => '\u{2014}',
                "lsquo" => '\u{2018}',
                "rsquo" => '\u{2019}',
                "ldquo" => '\u{201c}',
                "rdquo" => '\u{201d}',
                "bull" => '\u{2022}',
                "middot" => '\u{b7}',
                "times" => '\u{d7}',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => number.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((ch, end + 1))
        });
        let (ch, len) = named.unwrap_or(('&', 1));
        out.push(ch);
        rest = &rest[len..];
    }
    out + rest
}

/// What React Native passes on from a text to the texts in it.
fn text_style(style: &StyleSpec) -> StyleSpec {
    StyleSpec {
        color: style.color.clone(),
        font_size: style.font_size,
        ..StyleSpec::default()
    }
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.i..]
    }

    fn skip(&mut self) {
        let bytes = self.text.as_bytes();
        while self.i < bytes.len() && bytes[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        if self.rest().starts_with(token) {
            self.i += token.len();
            true
        } else {
            false
        }
    }

    fn ident(&mut self) -> Result<String, String> {
        self.skip();
        let start = self.i;
        let bytes = self.text.as_bytes();
        if start >= bytes.len() || !is_ident(bytes[start]) {
            return Err(format!("expected a name at {}", snippet(self.rest())));
        }
        self.i += 1;
        while self.i < bytes.len() && (is_ident(bytes[self.i]) || bytes[self.i].is_ascii_digit()) {
            self.i += 1;
        }
        Ok(self.text[start..self.i].to_string())
    }

    // Advance on Unicode scalar boundaries. Byte increments elsewhere only consume ASCII tokens.
    fn advance(&mut self) -> Result<char, String> {
        let c = self
            .rest()
            .chars()
            .next()
            .ok_or("unexpected end of input")?;
        self.i += c.len_utf8();
        Ok(c)
    }

    fn string(&mut self) -> Result<String, String> {
        self.skip();
        let quote = self.advance()?;
        if !matches!(quote, '"' | '\'') {
            return Err("expected a string".into());
        }
        let start = self.i;
        loop {
            match self.advance()? {
                c if c == quote => return Ok(self.text[start..self.i - 1].into()),
                '\\' => {
                    self.advance()?;
                }
                _ => {}
            }
        }
    }

    fn tag(&mut self) -> Result<String, String> {
        let mut name = self.ident()?;
        while self.eat(".") {
            name.push('.');
            name.push_str(&self.ident()?);
        }
        Ok(name)
    }

    fn element(&mut self, depth: usize) -> Result<NodeSpec, String> {
        if depth >= MAX_DEPTH {
            return Err("JSX nesting limit exceeded".into());
        }
        self.eat("<");
        let opened = self.eat(">");
        let name = if opened { String::new() } else { self.tag()? };
        let kind = match name.as_str() {
            "" | "React.Fragment" => "Fragment".to_string(),
            _ => name.clone(),
        };
        let mut node = NodeSpec {
            kind,
            ..NodeSpec::default()
        };
        if !opened {
            loop {
                self.skip();
                if self.eat("/>") {
                    return Ok(node);
                }
                if self.eat(">") {
                    break;
                }
                let attr = self.ident()?;
                // One without a value is only `true`, which none that is read here can be.
                if !self.eat("=") {
                    if is_read(&attr) {
                        return Err(format!("missing value for {attr}"));
                    }
                    continue;
                }
                self.skip();
                if self.rest().starts_with('{') {
                    let body = self.delimited('{', '}')?;
                    apply_attr(&mut node, &attr, &body, self.styles)?;
                } else {
                    let value = unescape(&self.string()?);
                    apply_attr(&mut node, &attr, &value, self.styles)?;
                }
            }
        }
        let named = !node.label.is_empty();
        loop {
            self.skip();
            if self.eat("</") {
                let close = if opened { String::new() } else { self.tag()? };
                if close != name || !self.eat(">") {
                    return Err(format!("expected </{name}>"));
                }
                break;
            }
            if self.rest().starts_with('<') {
                node.children.push(self.element(depth + 1)?);
            } else if self.i >= self.text.len() {
                return Err("unclosed jsx element".into());
            } else {
                let start = self.i;
                self.i += self.rest().find('<').unwrap_or(self.rest().len());
                let text = unescape(self.text[start..self.i].trim());
                if text.is_empty() {
                    continue;
                }
                if node.kind == "Text" && !node.children.is_empty() {
                    // It comes after the texts that are inside this one.
                    node.children.push(NodeSpec {
                        kind: "Text".into(),
                        label: text.clone(),
                        text,
                        style: text_style(&node.style),
                        ..NodeSpec::default()
                    });
                    continue;
                }
                let add = |all: &mut String| {
                    if !all.is_empty() {
                        all.push(' ');
                    }
                    all.push_str(&text);
                };
                add(&mut node.text);
                if !named {
                    add(&mut node.label);
                }
            }
        }
        Ok(node)
    }

    fn delimited(&mut self, open: char, close: char) -> Result<String, String> {
        self.skip();
        if self.advance()? != open {
            return Err(format!("expected {open}"));
        }
        let start = self.i;
        let mut depth = 1;
        loop {
            match self.rest().chars().next() {
                Some('"' | '\'') => {
                    self.string()?;
                }
                Some(ch) => {
                    self.advance()?;
                    if ch == open {
                        depth += 1;
                    }
                    if ch == close {
                        depth -= 1;
                        if depth == 0 {
                            return Ok(self.text[start..self.i - 1].trim().into());
                        }
                    }
                }
                None => return Err(format!("expected {close}")),
            }
        }
    }

    fn swift_block_items(&mut self, depth: usize) -> Result<Vec<NodeSpec>, String> {
        if depth >= MAX_DEPTH {
            return Err("SwiftUI nesting limit exceeded".into());
        }
        let mut items = Vec::new();
        loop {
            self.skip();
            if self.rest().is_empty() {
                if depth > 0 {
                    return Err("unclosed SwiftUI block".into());
                }
                break;
            }
            if depth > 0 && self.eat("}") {
                break;
            }
            items.push(self.swift_call(depth)?);
        }
        Ok(items)
    }

    fn modifier(&mut self) -> Result<(), String> {
        self.eat(".");
        self.ident()?;
        self.delimited('(', ')')?;
        Ok(())
    }

    fn swift_call(&mut self, depth: usize) -> Result<NodeSpec, String> {
        let kind = self.ident()?;
        let mut node = NodeSpec {
            kind: kind.clone(),
            ..NodeSpec::default()
        };
        if self.rest().trim_start().starts_with('(') {
            let args = self.delimited('(', ')')?;
            apply_swift_args(&mut node, &args);
        }
        self.skip();
        if self.eat("{") {
            let children = self.swift_block_items(depth + 1)?;
            if node.label.is_empty() {
                if let Some(label) = children.iter().find_map(|child| {
                    if child.kind == "Text" && !child.text.is_empty() {
                        Some(child.text.clone())
                    } else {
                        None
                    }
                }) {
                    node.label = label;
                }
            }
            if is_container(&node.kind) {
                node.children = children;
            } else if node.on_press.is_none() {
                if let Some(press) = children.iter().find_map(|child| child.on_press.clone()) {
                    node.on_press = Some(press);
                }
            }
        }
        self.skip();
        while self.rest().starts_with('.') {
            self.modifier()?;
            self.skip();
        }
        if node.kind == "go" && node.on_press.is_none() {
            node.on_press = Some(PressSpec {
                go: node.label.clone(),
                ..PressSpec::default()
            });
        }
        Ok(node)
    }
}

/// The attributes that `apply_attr` takes something from.
fn is_read(name: &str) -> bool {
    matches!(
        name,
        "testID"
            | "testId"
            | "placeholder"
            | "name"
            | "src"
            | "label"
            | "repeatFrom"
            | "onPress"
            | "onClick"
            | "style"
    )
}

fn apply_attr(
    node: &mut NodeSpec,
    name: &str,
    value: &str,
    styles: &BTreeMap<String, StyleSpec>,
) -> Result<(), String> {
    let value = value
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .to_string();
    match name {
        "testID" | "testId" => node.test_id = value,
        "placeholder" => node.placeholder = value,
        "name" => node.name = value,
        "src" => node.src = value,
        "label" => node.label = value,
        "repeatFrom" => node.repeat_from = value,
        "onPress" | "onClick" => node.on_press = Some(press_from_shorthand(&value)),
        "style" => {
            let (style, pressed) = style_from_expr(&value, styles)?;
            node.style = style;
            node.pressed_style = pressed;
        }
        _ => {}
    }
    Ok(())
}

fn press_from_shorthand(value: &str) -> PressSpec {
    let mut press = PressSpec::default();
    if value == "back" {
        press.back = true;
        return press;
    }
    let mut parts = value.split(':');
    match parts.next().unwrap_or("") {
        "go" => {
            press.go = parts.next().unwrap_or("").into();
            press.param = parts.next().unwrap_or("").into();
        }
        "submit" => {
            press.submit = parts
                .next()
                .unwrap_or("")
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .collect();
            press.go = parts.next().unwrap_or("").into();
        }
        "send" => press.send = parts.next().unwrap_or("draft").into(),
        other => press.go = other.into(),
    }
    press
}

fn style_from_expr(
    expr: &str,
    sheets: &BTreeMap<String, StyleSpec>,
) -> Result<(StyleSpec, Option<StyleSpec>), String> {
    let body = arrow_rhs(expr.trim()).unwrap_or(expr.trim());
    let mut src = Src::new(body, 0);
    Ok(styles_from_lit(&src.value()?, sheets))
}

fn extract_stylesheets(source: &str) -> Result<BTreeMap<String, StyleSpec>, String> {
    let mut sheets = BTreeMap::new();
    let needle = "StyleSheet.create";
    let mut from = 0;
    while let Some(rel) = source[from..].find(needle) {
        let at = from + rel;
        let name = binding_name(&source[..at]);
        let mut src = Src::new(source, at + needle.len());
        src.skip();
        if !src.eat("(") {
            from = at + needle.len();
            continue;
        }
        if let Lit::Obj(entries) = src.value()? {
            for (rule, value) in entries {
                let (style, _) = styles_from_lit(&value, &sheets);
                sheets.insert(format!("{name}.{rule}"), style);
            }
        }
        from = src.i.max(at + needle.len());
    }
    Ok(sheets)
}

fn binding_name(before: &str) -> String {
    let trimmed = before.trim_end();
    let Some(head) = trimmed.strip_suffix('=') else {
        return "styles".into();
    };
    let head = head.trim_end();
    let bytes = head.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    if start == end {
        "styles".into()
    } else {
        head[start..end].to_string()
    }
}

fn arrow_rhs(expr: &str) -> Option<&str> {
    let bytes = expr.as_bytes();
    let mut i = 0;
    let mut quote = 0u8;
    while i + 1 < bytes.len() {
        let ch = bytes[i];
        if quote != 0 {
            if ch == quote {
                quote = 0;
            }
            i += 1;
            continue;
        }
        if ch == b'\'' || ch == b'"' {
            quote = ch;
            i += 1;
            continue;
        }
        if ch == b'=' && bytes[i + 1] == b'>' {
            return Some(expr[i + 2..].trim());
        }
        i += 1;
    }
    None
}

#[derive(Clone, Debug)]
enum Lit {
    Str(String),
    Num(f32),
    Name(String),
    Obj(Vec<(String, Lit)>),
    Arr(Vec<Lit>),
    Tern {
        cond: Box<Lit>,
        yes: Box<Lit>,
        no: Box<Lit>,
    },
    Not(Box<Lit>),
    /// Worked out from these when the app runs.
    Runtime(Vec<Lit>),
    Empty,
}

struct Src<'a> {
    text: &'a str,
    i: usize,
    depth: usize,
    too_deep: bool,
}

impl<'a> Src<'a> {
    fn new(text: &'a str, i: usize) -> Self {
        Src {
            text,
            i,
            depth: 0,
            too_deep: false,
        }
    }

    fn value(&mut self) -> Result<Lit, String> {
        let value = self.parse_value();
        if self.too_deep {
            return Err("style nesting limit exceeded".into());
        }
        Ok(value)
    }

    fn rest(&self) -> &'a str {
        &self.text[self.i..]
    }

    fn skip(&mut self) {
        let bytes = self.text.as_bytes();
        while self.i < bytes.len() && bytes[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        if self.rest().starts_with(token) {
            self.i += token.len();
            true
        } else {
            false
        }
    }

    fn parse_value(&mut self) -> Lit {
        if self.depth >= MAX_DEPTH {
            // With nothing left to read, every level above ends too.
            self.too_deep = true;
            self.i = self.text.len();
            return Lit::Empty;
        }
        self.depth += 1;
        let value = self.parse_expression();
        self.depth -= 1;
        value
    }

    fn parse_expression(&mut self) -> Lit {
        const SIGNS: [&str; 16] = [
            "===", "!==", "==", "!=", "<=", ">=", "&&", "||", "??", "<", ">", "+", "-", "*", "/",
            "%",
        ];
        let mut terms = vec![self.parse_term()];
        let mut last = "";
        while let Some(sign) = SIGNS.into_iter().find(|sign| self.eat(sign)) {
            last = sign;
            terms.push(self.parse_term());
        }
        let whole = |mut terms: Vec<Lit>| match terms.len() {
            1 => terms.remove(0),
            _ => Lit::Runtime(terms),
        };
        let choice = |cond: Lit, yes: Lit, no: Lit| {
            let (cond, yes, no) = match cond {
                Lit::Not(cond) => (cond, no, yes),
                cond => (Box::new(cond), yes, no),
            };
            Lit::Tern {
                cond,
                yes: Box::new(yes),
                no: Box::new(no),
            }
        };
        if self.eat("?") {
            let yes = self.parse_value();
            self.eat(":");
            let no = self.parse_value();
            return choice(whole(terms), yes, no);
        }
        if last == "&&" {
            let yes = terms.pop().unwrap_or(Lit::Empty);
            return choice(whole(terms), yes, Lit::Empty);
        }
        whole(terms)
    }

    fn parse_term(&mut self) -> Lit {
        let mut not = false;
        while self.eat("!") {
            not = !not;
        }
        let term = self.parse_primary();
        if not {
            Lit::Not(Box::new(term))
        } else {
            term
        }
    }

    fn parse_primary(&mut self) -> Lit {
        self.skip();
        if self.i >= self.text.len() {
            return Lit::Empty;
        }
        let ch = self.rest().chars().next().unwrap();
        if ch == '"' || ch == '\'' {
            return Lit::Str(self.string());
        }
        if ch == '{' {
            return self.parse_object();
        }
        if ch == '[' {
            return self.parse_array();
        }
        if ch == '(' {
            self.eat("(");
            let inner = self.parse_value();
            self.eat(")");
            return inner;
        }
        if ch == '-' || ch.is_ascii_digit() {
            return Lit::Num(self.number());
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            return Lit::Name(self.dotted());
        }
        self.i += ch.len_utf8();
        Lit::Empty
    }

    fn parse_object(&mut self) -> Lit {
        self.eat("{");
        let mut entries = Vec::new();
        loop {
            self.skip();
            if self.i >= self.text.len() || self.eat("}") {
                break;
            }
            let key = if self.rest().starts_with('"') || self.rest().starts_with('\'') {
                self.string()
            } else {
                self.ident()
            };
            self.eat(":");
            entries.push((key, self.parse_value()));
            self.eat(",");
        }
        Lit::Obj(entries)
    }

    fn parse_array(&mut self) -> Lit {
        self.eat("[");
        let mut items = Vec::new();
        loop {
            self.skip();
            if self.i >= self.text.len() || self.eat("]") {
                break;
            }
            items.push(self.parse_value());
            self.eat(",");
        }
        Lit::Arr(items)
    }

    fn string(&mut self) -> String {
        let quote = self.rest().chars().next().unwrap_or('"');
        self.i += quote.len_utf8();
        let start = self.i;
        while self.i < self.text.len() && !self.rest().starts_with(quote) {
            let ch = self.rest().chars().next().unwrap();
            self.i += ch.len_utf8();
        }
        let value = self.text[start..self.i].to_string();
        if self.rest().starts_with(quote) {
            self.i += quote.len_utf8();
        }
        value
    }

    fn ident(&mut self) -> String {
        let start = self.i;
        let bytes = self.text.as_bytes();
        if self.i < bytes.len() && is_ident(bytes[self.i]) {
            self.i += 1;
            while self.i < bytes.len()
                && (is_ident(bytes[self.i]) || bytes[self.i].is_ascii_digit())
            {
                self.i += 1;
            }
        }
        self.text[start..self.i].to_string()
    }

    fn dotted(&mut self) -> String {
        let mut name = self.ident();
        while self.eat("?.") || self.eat(".") {
            name.push('.');
            name.push_str(&self.ident());
        }
        name
    }

    fn number(&mut self) -> f32 {
        let start = self.i;
        if self.rest().starts_with('-') {
            self.i += 1;
        }
        let bytes = self.text.as_bytes();
        while self.i < bytes.len() && (bytes[self.i].is_ascii_digit() || bytes[self.i] == b'.') {
            self.i += 1;
        }
        self.text[start..self.i].parse().unwrap_or(0.0)
    }
}

fn styles_from_lit(
    lit: &Lit,
    sheets: &BTreeMap<String, StyleSpec>,
) -> (StyleSpec, Option<StyleSpec>) {
    match lit {
        Lit::Arr(items) => {
            let mut idle = StyleSpec::default();
            let mut pressed = None;
            for item in items {
                let (next, next_pressed) = styles_from_lit(item, sheets);
                merge_style(&mut idle, &next);
                if let Some(extra) = next_pressed {
                    let slot = pressed.get_or_insert_with(|| idle.clone());
                    merge_style(slot, &extra);
                } else if let Some(slot) = pressed.as_mut() {
                    merge_style(slot, &next);
                }
            }
            (idle, pressed)
        }
        Lit::Obj(entries) => {
            let mut idle = StyleSpec::default();
            let mut pressed = StyleSpec::default();
            let mut saw = false;
            for (key, value) in entries {
                if let Lit::Tern { cond, yes, no } = value {
                    if mentions_pressed(cond) {
                        saw = true;
                        apply_prop(&mut idle, key, no, sheets);
                        apply_prop(&mut pressed, key, yes, sheets);
                        continue;
                    }
                }
                apply_prop(&mut idle, key, value, sheets);
                apply_prop(&mut pressed, key, value, sheets);
            }
            (idle, if saw { Some(pressed) } else { None })
        }
        Lit::Tern { cond, yes, no } if mentions_pressed(cond) => {
            let (idle, _) = styles_from_lit(no, sheets);
            let (pressed, _) = styles_from_lit(yes, sheets);
            (idle, Some(pressed))
        }
        Lit::Tern { no, .. } => styles_from_lit(no, sheets),
        Lit::Name(name) => (sheets.get(name).cloned().unwrap_or_default(), None),
        _ => (StyleSpec::default(), None),
    }
}

fn mentions_pressed(lit: &Lit) -> bool {
    match lit {
        Lit::Name(name) => name == "pressed",
        Lit::Tern { cond, yes, no } => {
            mentions_pressed(cond) || mentions_pressed(yes) || mentions_pressed(no)
        }
        Lit::Not(term) => mentions_pressed(term),
        Lit::Runtime(terms) => terms.iter().any(mentions_pressed),
        _ => false,
    }
}

fn apply_prop(style: &mut StyleSpec, key: &str, value: &Lit, sheets: &BTreeMap<String, StyleSpec>) {
    if let Lit::Tern { no, .. } = value {
        return apply_prop(style, key, no, sheets);
    }
    if let Lit::Name(name) = value {
        if let Some(other) = sheets.get(name) {
            merge_style(style, other);
            return;
        }
    }
    match key {
        "flexDirection" => style.flex_direction = lit_str(value),
        "flex" => style.flex = lit_num(value),
        "padding" => style.padding = lit_num(value),
        "paddingHorizontal" => style.padding_horizontal = lit_num(value),
        "paddingVertical" => style.padding_vertical = lit_num(value),
        "paddingTop" => style.padding_top = lit_num(value),
        "paddingRight" => style.padding_right = lit_num(value),
        "paddingBottom" => style.padding_bottom = lit_num(value),
        "paddingLeft" => style.padding_left = lit_num(value),
        "gap" => style.gap = lit_num(value),
        "backgroundColor" => style.background_color = lit_str(value),
        "color" => style.color = lit_str(value),
        "fontSize" => style.font_size = lit_num(value),
        "alignItems" => style.align_items = lit_str(value),
        "alignSelf" => style.align_self = lit_str(value),
        "justifyContent" => style.justify_content = lit_str(value),
        "width" => style.width = lit_json(value),
        "height" => style.height = lit_json(value),
        _ => {}
    }
}

fn merge_style(base: &mut StyleSpec, extra: &StyleSpec) {
    if extra.flex_direction.is_some() {
        base.flex_direction = extra.flex_direction.clone();
    }
    if extra.flex.is_some() {
        base.flex = extra.flex;
    }
    if extra.padding.is_some() {
        base.padding = extra.padding;
    }
    if extra.padding_horizontal.is_some() {
        base.padding_horizontal = extra.padding_horizontal;
    }
    if extra.padding_vertical.is_some() {
        base.padding_vertical = extra.padding_vertical;
    }
    if extra.padding_top.is_some() {
        base.padding_top = extra.padding_top;
    }
    if extra.padding_right.is_some() {
        base.padding_right = extra.padding_right;
    }
    if extra.padding_bottom.is_some() {
        base.padding_bottom = extra.padding_bottom;
    }
    if extra.padding_left.is_some() {
        base.padding_left = extra.padding_left;
    }
    if extra.gap.is_some() {
        base.gap = extra.gap;
    }
    if extra.background_color.is_some() {
        base.background_color = extra.background_color.clone();
    }
    if extra.color.is_some() {
        base.color = extra.color.clone();
    }
    if extra.font_size.is_some() {
        base.font_size = extra.font_size;
    }
    if extra.width.is_some() {
        base.width = extra.width.clone();
    }
    if extra.height.is_some() {
        base.height = extra.height.clone();
    }
    if extra.align_items.is_some() {
        base.align_items = extra.align_items.clone();
    }
    if extra.align_self.is_some() {
        base.align_self = extra.align_self.clone();
    }
    if extra.justify_content.is_some() {
        base.justify_content = extra.justify_content.clone();
    }
}

fn lit_str(value: &Lit) -> Option<String> {
    match value {
        Lit::Str(text) | Lit::Name(text) => Some(text.clone()),
        Lit::Num(n) => Some(n.to_string()),
        _ => None,
    }
}

fn lit_num(value: &Lit) -> Option<f32> {
    match value {
        Lit::Num(n) => Some(*n),
        Lit::Str(text) => text.parse().ok(),
        _ => None,
    }
}

fn lit_json(value: &Lit) -> Option<Value> {
    match value {
        Lit::Num(n) => Some(json!(*n)),
        Lit::Str(text) | Lit::Name(text) => Some(Value::String(text.clone())),
        _ => None,
    }
}

/// Read only the first quoted literal, leaving any following named arguments alone.
fn first_literal(args: &str) -> Option<String> {
    let from = args.find('"')?;
    serde_json::Deserializer::from_str(&args[from..])
        .into_iter::<String>()
        .next()?
        .ok()
}

fn apply_swift_args(node: &mut NodeSpec, args: &str) {
    if let Some(literal) = first_literal(args) {
        match node.kind.as_str() {
            "Text" | "Button" => {
                node.text = literal.clone();
                node.label = literal;
            }
            "TextField" => node.placeholder = literal,
            "Image" => node.src = literal,
            _ => node.label = literal,
        }
    }
    if let Some(name) = args
        .split_once("text:")
        .and_then(|(_, tail)| first_literal(tail))
    {
        node.name = name;
    }
    if let Some(go) = args
        .split_once("go(")
        .and_then(|(_, tail)| first_literal(tail))
    {
        node.on_press = Some(PressSpec {
            go,
            ..PressSpec::default()
        });
    }
}

fn is_container(kind: &str) -> bool {
    matches!(
        kind,
        "VStack" | "HStack" | "ScrollView" | "List" | "View" | "ZStack"
    )
}

fn stack(kind: &str, children: Vec<NodeSpec>) -> NodeSpec {
    NodeSpec {
        kind: kind.into(),
        children,
        ..NodeSpec::default()
    }
}

/// What the source is at one point. In JSX, quotes and slashes mean nothing in
/// the text between two tags, so comments can only be found by keeping track.
enum Place {
    /// Code, how many of its braces are open, and where it began in the output
    /// if it is an expression between two tags.
    Code { braces: usize, from: Option<usize> },
    /// Inside `<...>`.
    Tag { closing: bool },
    /// Between an opening tag and its closing tag.
    Text,
}

fn strip_comments(source: &str, jsx: bool) -> Result<String, String> {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    let mut seen_root = false;
    let mut places = vec![Place::Code {
        braces: 0,
        from: None,
    }];
    while let Some(ch) = chars.next() {
        let next = chars.peek().copied();
        let in_text = matches!(places.last(), Some(Place::Text));
        match (ch, next) {
            ('/', Some('/')) if !in_text => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push(c);
                        break;
                    }
                }
                continue;
            }
            ('/', Some('*')) if !in_text => {
                chars.next();
                loop {
                    let c = chars.next().ok_or("unclosed block comment")?;
                    if c == '*' && chars.next_if_eq(&'/').is_some() {
                        break;
                    }
                }
                out.push(' ');
                continue;
            }
            ('"' | '\'' | '`', _) if !in_text => {
                // A quoted string in JavaScript ends with its line. A lone quote,
                // as in `/'/`, then hides no more than the rest of that line.
                let one_line =
                    jsx && ch != '`' && matches!(places.last(), Some(Place::Code { .. }));
                out.push(ch);
                while let Some(c) = chars.next() {
                    out.push(c);
                    if c == ch || (one_line && c == '\n') {
                        break;
                    }
                    if c == '\\' {
                        out.push(chars.next().ok_or("unfinished escape")?);
                    }
                }
                continue;
            }
            _ => {}
        }
        if jsx {
            match (ch, places.last_mut()) {
                ('<', Some(Place::Text)) => places.push(Place::Tag {
                    closing: next == Some('/'),
                }),
                // The parser takes the first `<` as the root.
                ('<', Some(Place::Code { .. })) if !seen_root || starts_element(&out, next) => {
                    seen_root = true;
                    places.push(Place::Tag { closing: false });
                }
                ('>', Some(Place::Tag { closing })) => {
                    let closing = *closing;
                    places.pop();
                    if closing {
                        places.pop();
                    } else if !out.trim_end().ends_with('/') {
                        places.push(Place::Text);
                    }
                }
                ('{', Some(Place::Code { braces, .. })) => *braces += 1,
                ('{', Some(Place::Text)) => places.push(Place::Code {
                    braces: 1,
                    from: Some(out.len()),
                }),
                ('{', Some(Place::Tag { .. })) => places.push(Place::Code {
                    braces: 1,
                    from: None,
                }),
                ('}', Some(Place::Code { braces, from })) => {
                    *braces = braces.saturating_sub(1);
                    let from = *from;
                    if *braces == 0 && places.len() > 1 {
                        places.pop();
                        // `{/* a comment */}` puts nothing on the screen.
                        if let Some(from) = from {
                            if out[from + 1..].trim().is_empty() {
                                out.truncate(from);
                                continue;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        out.push(ch);
    }
    Ok(out)
}

/// Whether a `<` in code opens an element. After a value it compares or names a type.
fn starts_element(before: &str, next: Option<char>) -> bool {
    let before = before.trim_end();
    let after_value = before.ends_with(|c: char| c.is_alphanumeric() || "_$)]}'\"`".contains(c));
    next.is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '>'))
        && (!after_value || before.ends_with("return"))
}

fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn snippet(text: &str) -> String {
    text.chars().take(24).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsx_button_and_unknown_tag() {
        let tree = parse_jsx(
            r#"
            export function Row() {
              return (
                <View testID="row">
                  <Text>Lobby leak</Text>
                  <Button testID="open" onPress="go:ticket:t1">Open</Button>
                  <MapView />
                </View>
              );
            }
        "#,
        )
        .unwrap();
        assert_eq!(tree.kind, "View");
        assert_eq!(tree.children[1].test_id, "open");
        assert_eq!(tree.children[1].on_press.as_ref().unwrap().go, "ticket");
        assert_eq!(tree.children[2].kind, "MapView");
    }

    #[test]
    fn stylesheet_fragment_and_pressable_callback() {
        let tree = parse_jsx(include_str!("../../../examples/condo/Row.jsx")).unwrap();
        assert_eq!(tree.kind, "Fragment");
        let row = &tree.children[0];
        assert_eq!(row.style.flex_direction.as_deref(), Some("row"));
        assert_eq!(row.style.padding, Some(4.0));
        assert_eq!(row.style.gap, Some(8.0));
        assert_eq!(row.children[0].style.font_size, Some(14.0));
        assert_eq!(row.children[0].style.color.as_deref(), Some("#1c1915"));
        let press = &tree.children[1];
        assert_eq!(press.kind, "Pressable");
        assert_eq!(press.style.background_color.as_deref(), Some("#c45c26"));
        assert_eq!(press.style.padding, Some(12.0));
        assert_eq!(
            press
                .pressed_style
                .as_ref()
                .unwrap()
                .background_color
                .as_deref(),
            Some("#1f3a34")
        );
        assert_eq!(press.pressed_style.as_ref().unwrap().padding, Some(12.0));
        assert_eq!(tree.children[2].kind, "MapView");
    }

    #[test]
    fn swiftui_vstack_button_and_map() {
        let tree = parse_swiftui(
            r#"
            VStack {
              Text("Tickets")
              Map("building")
              Button("Open") { go("ticket") }
            }
        "#,
        )
        .unwrap();
        assert_eq!(tree.kind, "VStack");
        assert_eq!(tree.children[0].text, "Tickets");
        assert_eq!(tree.children[1].kind, "Map");
        assert_eq!(tree.children[2].label, "Open");
        assert_eq!(tree.children[2].on_press.as_ref().unwrap().go, "ticket");
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;

    #[test]
    fn jsx_preserves_multibyte_text_attributes_and_expressions() {
        let node = parse_jsx(r#"<Text testID="Québec" label={"🌐"}>Café 中文</Text>"#).unwrap();
        assert_eq!(node.test_id, "Québec");
        assert_eq!(node.label, "🌐");
        assert_eq!(node.text, "Café 中文");
    }

    #[test]
    fn quoted_comments_and_parentheses_are_content() {
        let node = parse_swiftui(r#"Text("Café ) https://site/*ok*/").padding(4)"#).unwrap();
        assert_eq!(node.text, "Café ) https://site/*ok*/");
        let image = parse_jsx(r#"<Image src="https://example.org/image" />"#).unwrap();
        assert_eq!(image.src, "https://example.org/image");
    }

    #[test]
    fn an_apostrophe_in_text_does_not_bring_back_commented_out_elements() {
        for comment in [
            r#"{/* <Button testID="gone">Delete</Button> */}"#,
            "{\n// <Button testID=\"gone\">Delete</Button>\n}",
            r#"{ /* it's */ /* <Button testID="gone">Delete</Button> */ }"#,
        ] {
            for (before, after) in [("Don't", "Keep"), ("Don't", "Can't"), ("5\" tall", "Keep")] {
                let source = format!(
                    r#"<View><Text>{before}</Text>{comment}<Text testID="last">{after}</Text></View>"#
                );
                let tree = parse_jsx(&source).unwrap_or_else(|e| panic!("{source}: {e}"));
                let texts: Vec<_> = tree.children.iter().map(|c| c.text.as_str()).collect();
                assert_eq!(texts, [before, after], "{source}");
                assert_eq!(tree.label, "", "a comment is not a label: {source}");
            }
        }
    }

    #[test]
    fn an_apostrophe_in_text_leaves_comments_elsewhere_removed() {
        let tree = parse_jsx(
            r#"
            const quotes = /'/g;
            // <Old>
            export const Row = () => (
              <View style={styles.row} /* <Old> */>
                {open && <Text>Don't</Text>}
                <Text // it's the last one
                  testID="last">Keep</Text>
              </View>
            );
            const styles = StyleSheet.create({
              row: { gap: 8, /* gap: 99, */ padding: 4 },
              // row: { gap: 77 },
            });
        "#,
        )
        .unwrap();
        assert_eq!(tree.style.gap, Some(8.0));
        assert_eq!(tree.style.padding, Some(4.0));
        assert_eq!(tree.children.len(), 2);
        assert_eq!(tree.children[1].test_id, "last");
    }

    #[test]
    fn types_and_comparisons_are_not_elements() {
        for before in [
            "const [name, setName] = useState<string>(''); return ",
            "const all: Map<string, Array<number>> = new Map<string, Array<number>>(); return (",
            "const same = <T,>(x: T) => x; const App: FC<Props> = () => ",
            "const same = <T extends object>(x: T) => x; export default ",
            "if (count < limit || 3 < count) { return null } const a = \"<b>\"; return ",
        ] {
            let node = parse_jsx(&format!("{before}<View><Text>Hi</Text></View>")).unwrap();
            assert_eq!(node.kind, "View", "{before}");
            assert_eq!(node.children[0].text, "Hi", "{before}");
        }
    }

    #[test]
    fn an_attribute_needs_no_value() {
        let node = parse_jsx("<TextInput multiline testID=\"note\" autoFocus/>").unwrap();
        assert_eq!(node.test_id, "note");
    }

    #[test]
    fn a_condition_known_only_at_run_time_counts_as_not_met() {
        const SHEET: &str = "const s = StyleSheet.create({ base: { gap: 1, padding: 1 }, on: { gap: 2 }, off: { gap: 3 } });";
        let node = |style: &str| parse_jsx(&format!("{SHEET} <View style={{{style}}}/>")).unwrap();
        for (style, gap) in [
            ("[s.base, selected && s.on]", 1.0),
            ("[s.base, a && b > 2 && s.on]", 1.0),
            ("[s.base, !selected && s.off]", 3.0),
            ("[s.base, selected ? s.on : s.off]", 3.0),
            ("[s.base, tab === 'home' ? s.on : s.off]", 3.0),
            ("selected ? s.on : s.off", 3.0),
            ("!selected ? s.on : s.off", 2.0),
            ("{ gap: tab?.name === 'home' ? 2 : 3, padding: 4 }", 3.0),
        ] {
            let node = node(style);
            assert_eq!(node.style.gap, Some(gap), "{style}");
            assert!(node.pressed_style.is_none(), "{style}");
        }
        let after = node("{ gap: tab === 'home' ? 2 : 3, padding: 4 }").style;
        assert_eq!(after.padding, Some(4.0), "the next style is still read");
        let press = node("({ pressed }) => [s.base, pressed && s.on]");
        assert_eq!(press.style.gap, Some(1.0));
        assert_eq!(press.pressed_style.unwrap().gap, Some(2.0));
    }

    #[test]
    fn text_after_a_nested_text_is_kept() {
        let node = parse_jsx(
            "<Text style={{ fontSize: 20 }}>By <Text>Ana</Text> and <Text>Bo</Text> today</Text>",
        )
        .unwrap();
        assert_eq!(node.text, "By");
        let inside: Vec<_> = node.children.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(inside, ["Ana", "and", "Bo", "today"]);
        assert_eq!(node.children[1].style.font_size, Some(20.0));
        let button = parse_jsx("<Button>Save <Image src=\"a\"/> now</Button>").unwrap();
        assert_eq!(button.label, "Save now");
    }

    #[test]
    fn named_characters_are_read_as_the_characters() {
        let node = parse_jsx(
            "<Text testID=\"a&amp;b\">Q&amp;A &lt;3 &#233;&#xe9; &amp;lt; AT&T &nope; &#xffffffff;</Text>",
        )
        .unwrap();
        assert_eq!(node.test_id, "a&b");
        assert_eq!(
            node.text,
            "Q&A <3 \u{e9}\u{e9} &lt; AT&T &nope; &#xffffffff;"
        );
    }

    #[test]
    fn slashes_in_text_are_not_comments() {
        let tree = parse_jsx("<View><Text>https://site/*ok*/ it's</Text><Text>B</Text></View>");
        let tree = tree.unwrap();
        assert_eq!(tree.children[0].text, "https://site/*ok*/ it's");
        assert_eq!(tree.children[1].text, "B");
    }

    #[test]
    fn swift_body_and_escaped_quotes_preserve_the_label() {
        let tree =
            parse_swiftui(r#"struct Home: View { var body: some View { Text("Le \"café\"") } }"#)
                .unwrap();
        assert_eq!(tree.text, "Le \"café\"");
    }

    #[test]
    fn jsx_requires_matching_tags() {
        for source in [
            "<Text>ok</View>",
            "<><Text/></View>",
            "<View></View",
            "<Text label />",
            "<Text/></View>",
            "<Text/><Text/>",
        ] {
            assert!(parse_jsx(source).is_err(), "{source}");
        }
    }

    #[test]
    fn deeply_nested_values_are_refused() {
        for open in ["[", "(", "{a:", "p?", "p?1:"] {
            let deep = open.repeat(100_000);
            for source in [
                format!("<View style={{{deep}}}/>"),
                format!("const s = StyleSheet.create({deep}); <View/>"),
            ] {
                // An object that is never closed is refused before its value is read.
                let error = parse_jsx(&source).unwrap_err();
                assert!(
                    error.contains("nesting limit") || error == "expected }",
                    "{open}: {error}"
                );
            }
        }
        let closed = format!(
            "<View style={{{}{}}}/>",
            "{a:".repeat(9999),
            "}".repeat(9999)
        );
        assert!(parse_jsx(&closed).unwrap_err().contains("nesting limit"));
    }

    #[test]
    fn values_nested_as_people_write_them_still_work() {
        let style = format!("{}{{ gap: 8 }}{}", "[".repeat(40), "]".repeat(40));
        let node = parse_jsx(&format!("<View style={{{style}}}/>")).unwrap();
        assert_eq!(node.style.gap, Some(8.0));
    }

    #[test]
    fn swift_rejects_unbalanced_calls_blocks_and_malformed_modifiers() {
        for source in [
            "VStack { Text(\"A\")",
            "Text(\"A\"",
            ".padding(4)",
            "Text(\"A\").padding(",
            "Text(\"A\") }",
        ] {
            assert!(parse_swiftui(source).is_err(), "{source}");
        }
    }
}
