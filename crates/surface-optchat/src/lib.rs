//! OptChat-shaped control plane for agents that drive the local simulator.
//!
//! This is the memory and coordination layer, not the renderer. Messages are
//! append-only. A binary summary tree keeps a bounded view: zoom out and the
//! same budget covers more history as summaries, zoom in and one range opens
//! into finer nodes. Subagents report back by appending messages. The
//! simulator is a tool those messages call. It is not hosted inside this log.

use serde_json::{json, Value};

pub mod log;
mod store;
mod tools;
pub use tools::{diff_against, invoke, run_subagent};

use log::EndlessLog;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Facts {
    pub nav: String,
    pub claims_ok: u32,
    pub claims_bad: u32,
    pub tools: Vec<String>,
    pub missing: Vec<String>,
    pub excerpt: String,
}

impl Facts {
    pub fn empty() -> Self {
        Self {
            nav: String::new(),
            claims_ok: 0,
            claims_bad: 0,
            tools: Vec::new(),
            missing: Vec::new(),
            excerpt: String::new(),
        }
    }

    pub fn excerpt(text: &str) -> Self {
        Self {
            excerpt: log::cap(text, 80).to_string(),
            ..Self::empty()
        }
    }

    fn bound(&mut self) {
        self.nav.truncate(self.nav.floor_char_boundary(80));
        self.nav.shrink_to_fit();
        self.excerpt.truncate(self.excerpt.floor_char_boundary(80));
        self.excerpt.shrink_to_fit();
        for items in [&mut self.tools, &mut self.missing] {
            items.truncate(6);
            for item in items.iter_mut() {
                item.truncate(item.floor_char_boundary(64));
                item.shrink_to_fit();
            }
        }
    }

    fn merge(&mut self, other: &Facts) {
        if !other.nav.is_empty() {
            self.nav = other.nav.clone();
        }
        self.claims_ok = self.claims_ok.saturating_add(other.claims_ok);
        self.claims_bad = self.claims_bad.saturating_add(other.claims_bad);
        for tool in &other.tools {
            if !self.tools.iter().any(|have| have == tool) && self.tools.len() < 6 {
                self.tools.push(tool.clone());
            }
        }
        for api in &other.missing {
            if !self.missing.iter().any(|have| have == api) && self.missing.len() < 6 {
                self.missing.push(api.clone());
            }
        }
        if !other.excerpt.is_empty() {
            self.excerpt = other.excerpt.clone();
        }
    }
}

#[derive(Clone, Debug)]
pub struct ViewItem {
    pub kind: String,
    pub lo: usize,
    pub hi: usize,
    pub role: String,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct ChatView {
    pub items: Vec<ViewItem>,
    pub span: usize,
    pub focus_lo: usize,
    pub focus_hi: usize,
    pub messages: usize,
    pub budget: usize,
}

pub struct Chat {
    pub id: String,
    pub focus_lo: usize,
    pub focus_hi: usize,
    pub follow_end: bool,
    pub budget: usize,
    pub session_id: String,
    pub log: EndlessLog,
}

impl Chat {
    pub fn new(id: impl Into<String>, budget: usize) -> Self {
        let budget = budget.clamp(1, log::MAX_ITEMS);
        let mut log = EndlessLog::new();
        log.line_limit = budget;
        Self {
            id: id.into(),
            focus_lo: 0,
            focus_hi: 0,
            follow_end: true,
            budget,
            session_id: String::new(),
            log,
        }
    }

    pub fn attach_log_dir(&mut self, dir: impl Into<std::path::PathBuf>) -> Result<(), String> {
        self.log.attach_dir(dir.into())?;
        self.focus_hi = self.len();
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.log.len()
    }
    pub fn is_empty(&self) -> bool {
        self.log.is_empty()
    }

    pub fn append(
        &mut self,
        role: &str,
        text: impl Into<String>,
        facts: Facts,
    ) -> Result<usize, String> {
        let index = self.log.append_facts(role, &text.into(), facts)?;
        if self.follow_end {
            self.focus_lo = 0;
            self.focus_hi = self.len();
        }
        Ok(index)
    }

    pub fn note_tool(&mut self, name: &str, input: &Value, output: &Value) -> Result<(), String> {
        // Leave binary payloads and large session snapshots out of the audit trail.
        let mut call = Facts::empty();
        if name != "surface.diff" {
            call.excerpt = truncate(&input.to_string(), 80)
        }
        call.tools.push(name.to_string());
        self.append("agent", format!("tool {name}"), call)?;
        let ok = output["ok"].as_bool() == Some(true);
        let detail = match output["detail"].as_str() {
            Some(detail) if !detail.is_empty() => truncate(detail, 160),
            _ if ok && name == "surface.screenshot" => format!(
                "PNG {}×{}, {} bytes",
                output["width"], output["height"], output["bytes"]
            ),
            _ if ok && name == "surface.inspect" => {
                format!("inspected revision {}", output["revision"])
            }
            _ if ok => "completed".to_string(),
            _ => output["code"].as_str().unwrap_or("tool error").to_string(),
        };
        let mut facts = facts_from_output(name, output);
        facts.excerpt = if ok {
            detail
        } else {
            format!("failed: {detail}")
        };
        self.append("tool", facts.excerpt.clone(), facts)?;
        Ok(())
    }

    pub fn view(&self) -> ChatView {
        let len = self.len();
        let lo = self.focus_lo.min(len);
        let hi = if self.follow_end {
            len
        } else {
            self.focus_hi.min(len).max(lo)
        };
        let count = hi.saturating_sub(lo);
        let span = self.log.span(count);
        let mut items = Vec::new();
        let mut cursor = lo;
        while cursor < hi && items.len() < self.budget {
            let end = (cursor + span).min(hi);
            if end <= cursor + 1 {
                let (role, text) = self.log.leaf(cursor);
                let facts = self.log.facts(cursor, end);
                items.push(ViewItem {
                    kind: "message".into(),
                    lo: cursor,
                    hi: cursor + 1,
                    role: role.to_string(),
                    text: truncate(&format!("{role}: {}", message_line(&facts, text)), 240),
                });
            } else {
                items.push(ViewItem {
                    kind: "summary".into(),
                    lo: cursor,
                    hi: end,
                    role: "summary".into(),
                    text: render_summary(&self.log.facts(cursor, end), cursor, end),
                });
            }
            cursor = end;
        }
        ChatView {
            items,
            span,
            focus_lo: lo,
            focus_hi: hi,
            messages: len,
            budget: self.budget,
        }
    }

    pub fn zoom_in(&mut self, lo: usize, hi: usize) {
        let len = self.len();
        if hi <= lo || lo >= len {
            return;
        }
        let end = hi.min(len);
        self.focus_hi = if self.budget == 1 && (lo, end) == (self.focus_lo, self.focus_hi) {
            lo + (end - lo).div_ceil(2)
        } else {
            end
        };
        self.focus_lo = lo;
        self.follow_end = false;
    }

    pub fn zoom_out(&mut self) {
        let len = self.len();
        if len == 0 {
            return;
        }
        let (lo, hi) = parent_range(
            self.focus_lo,
            self.focus_hi.max(self.focus_lo + 1).min(len),
            len,
        );
        self.focus_lo = lo;
        self.focus_hi = hi;
        self.follow_end = lo == 0 && hi == len;
    }
}

fn facts_from_output(tool: &str, output: &Value) -> Facts {
    let mut facts = Facts::empty();
    facts.tools.push(tool.to_string());
    if let Some(nav) = output
        .get("nav")
        .or_else(|| output["screen"].get("nav"))
        .and_then(|v| v.as_array())
    {
        if let Some(last) = nav.last().and_then(|v| v.as_str()) {
            facts.nav = last.to_string();
        }
    }
    if let Some(claims) = output.get("claims").and_then(|v| v.as_array()) {
        for claim in claims {
            if claim.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                facts.claims_ok += 1;
            } else {
                facts.claims_bad += 1;
            }
        }
    }
    if let Some(missing) = output
        .get("screen")
        .and_then(|s| s.get("missing_apis"))
        .and_then(|v| v.as_array())
    {
        facts.missing = missing
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .take(6)
            .collect();
    }
    facts
}

fn message_line(facts: &Facts, text: &str) -> String {
    let mut parts = Vec::new();
    if !facts.nav.is_empty() {
        parts.push(format!("nav={}", facts.nav));
    }
    let claims = facts.claims_ok.saturating_add(facts.claims_bad);
    if claims > 0 {
        parts.push(format!("claims={}/{}", facts.claims_ok, claims));
    }
    parts.push(text.to_string());
    parts.join(" ")
}

fn render_summary(facts: &Facts, lo: usize, hi: usize) -> String {
    let mut text = format!("[{lo}..{hi}) {} msgs", hi - lo);
    if !facts.nav.is_empty() {
        text.push_str(&format!(" nav={}", facts.nav));
    }
    if facts.claims_ok.saturating_add(facts.claims_bad) > 0 {
        text.push_str(&format!(
            " claims={}/{}",
            facts.claims_ok,
            facts.claims_ok.saturating_add(facts.claims_bad)
        ));
    }
    if facts.claims_bad > 0 {
        text.push_str(" failed");
    }
    if !facts.tools.is_empty() {
        text.push_str(&format!(" tools={}", facts.tools.join(",")));
    }
    if !facts.missing.is_empty() {
        text.push_str(&format!(" missing={}", facts.missing.join(",")));
    }
    if !facts.excerpt.is_empty() {
        text.push(' ');
        text.push_str(&truncate(&facts.excerpt, 80));
    }
    log::cap(&truncate(&text, 240), 512).into()
}

fn parent_range(lo: usize, hi: usize, len: usize) -> (usize, usize) {
    if lo == 0 && hi >= len {
        return (0, len);
    }
    let span = hi.saturating_sub(lo).max(1);
    let mut parent = span.next_power_of_two();
    if parent == span {
        parent = parent.saturating_mul(2).max(2);
    }
    let aligned = lo / parent * parent;
    let end = (aligned + parent).min(len).max(hi.min(len));
    if end.saturating_sub(aligned) <= hi.saturating_sub(lo) {
        return (0, len);
    }
    (aligned, end)
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().nth(max).is_none() {
        return text.to_string();
    }
    text.chars().take(max).collect::<String>() + "…"
}

pub fn view_json(view: &ChatView) -> Value {
    json!({
        "budget": view.budget,
        "span": view.span,
        "focus": [view.focus_lo, view.focus_hi],
        "messages": view.messages,
        "items": view.items.iter().map(|item| json!({
            "kind": item.kind,
            "lo": item.lo,
            "hi": item.hi,
            "role": item.role,
            "text": item.text,
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use surface_runtime::{condo_app, Session};

    #[test]
    fn view_stays_inside_the_budget_as_the_log_grows() {
        let mut chat = Chat::new("c1", 4);
        for index in 0..40 {
            chat.append(
                "agent",
                format!("note {index}"),
                Facts::excerpt(&format!("note {index}")),
            )
            .unwrap();
        }
        let view = chat.view();
        assert!(view.items.len() <= 4, "{}", view.items.len());
        assert!(view.span > 1);
        let summary = view
            .items
            .iter()
            .find(|item| item.kind == "summary")
            .unwrap();
        chat.zoom_in(summary.lo, summary.hi);
        let closer = chat.view();
        assert!(closer.focus_hi - closer.focus_lo < 40);
        assert!(closer
            .items
            .iter()
            .any(|item| item.kind == "message" || item.hi - item.lo < summary.hi - summary.lo));
        assert!(closer.items.len() <= 4);
    }

    #[test]
    fn subagent_report_is_a_message_and_the_summary_keeps_the_nav() {
        let mut session = Session::open(condo_app(), "phone").unwrap();
        let mut chat = Chat::new("desk", 6);
        let report = run_subagent(
            &mut chat,
            &mut session,
            "check the lobby ticket and file the heating request",
        )
        .unwrap();
        assert!(report.ok, "{}", report.detail);
        assert!(chat.len() >= 2);
        assert_eq!(chat.view().items.last().unwrap().role, "subagent");
        let view = chat.view();
        let blob = view
            .items
            .iter()
            .map(|item| item.text.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            blob.contains("nav=chat") || blob.contains("claims="),
            "{blob}"
        );
    }

    #[test]
    fn zoom_out_returns_to_the_whole_log() {
        let mut chat = Chat::new("c", 8);
        for index in 0..8 {
            chat.append("agent", format!("{index}"), Facts::empty())
                .unwrap();
        }
        chat.zoom_in(0, 2);
        assert!(!chat.follow_end);
        chat.zoom_out();
        chat.zoom_out();
        assert!(chat.follow_end);
        assert_eq!(chat.view().messages, 8);
    }
}
