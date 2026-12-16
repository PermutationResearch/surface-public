//! Incremental binary summaries shared by both OptChat views.
//! Leaves retain a bounded preview. Disk-backed zoom seeks to the authoritative JSONL record.
use crate::{
    render_summary,
    store::{self, Body, Record},
    Facts,
};
use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_MESSAGES: usize = 65_536;
pub const MAX_ITEMS: usize = 256;
pub const MAX_MESSAGE_BYTES: usize = 1_048_576;
const MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;

struct Leaf {
    role: String,
    preview: String,
    body: Body,
}

pub struct EndlessLog {
    messages: Vec<Leaf>,
    // levels[k][i] summarizes [i*2^k, (i+1)*2^k).
    levels: Vec<Vec<Facts>>,
    dir: Option<PathBuf>,
    mirror: Option<String>,
    memory_bytes: usize,
    pub(crate) line_limit: usize,
}

impl Default for EndlessLog {
    fn default() -> Self {
        Self::new()
    }
}

impl EndlessLog {
    pub fn new() -> Self {
        Self {
            messages: Vec::new(),
            levels: Vec::new(),
            dir: None,
            memory_bytes: 0,
            mirror: std::env::var("SURFACE_OPTCHAT_URL")
                .ok()
                .filter(|url| !url.is_empty()),
            line_limit: MAX_ITEMS,
        }
    }

    pub fn attach_dir(&mut self, dir: PathBuf) -> Result<(), String> {
        if !self.is_empty() || self.dir.is_some() {
            return Err("log already initialized".into());
        }
        let mut restored = Self::new();
        restored.line_limit = self.line_limit;
        store::recover(&dir, |r, body| {
            if r.i != restored.len() || r.i >= MAX_MESSAGES {
                return Err(format!(
                    "invalid chat index {} (expected {})",
                    r.i,
                    restored.len()
                ));
            }
            let role = r.role.unwrap_or(match r.kind {
                "echo" => "tool",
                "work" => "subagent",
                "unii" => "agent",
                other => other,
            });
            let facts = r.facts.unwrap_or_else(|| Facts::excerpt(&r.text));
            let nodes = restored.new_nodes(facts, &r.text);
            restored.commit(role, &r.text, body, nodes);
            Ok(())
        })?;
        restored.dir = Some(dir);
        *self = restored;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    pub fn append(&mut self, role: &str, text: &str) -> Result<usize, String> {
        self.append_facts(role, text, Facts::excerpt(text))
    }

    pub(crate) fn append_facts(
        &mut self,
        role: &str,
        text: &str,
        facts: Facts,
    ) -> Result<usize, String> {
        let index = self.len();
        if index >= MAX_MESSAGES {
            return Err("chat has reached its message limit".into());
        }
        if text.len() > MAX_MESSAGE_BYTES || role.len() > 64 {
            return Err("message too large".into());
        }
        let nodes = self.new_nodes(facts, text);
        let date = utc_date();
        let kind = match role {
            "user" => "user",
            "tool" => "echo",
            "subagent" => "work",
            "note" => "note",
            _ => "unii",
        };
        let line = serde_json::to_string(&Record {
            i: index,
            kind,
            role: Some(role),
            text: text.to_string(),
            size: text.len(),
            date: &date,
            facts: Some(nodes[0].clone()),
        })
        .map_err(|e| e.to_string())?;
        let body = if let Some(dir) = &self.dir {
            let mut export = String::new();
            for (level, node) in nodes.iter().enumerate() {
                let n = 1 << level;
                let start = index + 1 - n;
                let text = if level == 0 {
                    cap(text, 512).to_string()
                } else {
                    render_summary(node, start, index + 1)
                };
                export.push_str(
                    &json!({"l":level,"i":start/n,"text":text,"size":text.len()}).to_string(),
                );
                export.push('\n');
            }
            store::append(dir, &date, &line, &export)?
        } else {
            if self.memory_bytes + text.len() > MAX_MEMORY_BYTES {
                return Err("in-memory chat is full".into());
            }
            self.memory_bytes += text.len();
            Body::Memory(text.into())
        };
        self.commit(role, text, body, nodes);
        if let Some(url) = &self.mirror {
            if let Err(err) = post_line(url, &line) {
                eprintln!("OptChat mirror failed: {err}")
            }
        }
        Ok(index)
    }

    fn new_nodes(&self, mut facts: Facts, text: &str) -> Vec<Facts> {
        if facts.excerpt.is_empty() {
            facts.excerpt = cap(text, 80).to_string()
        }
        facts.bound();
        let mut nodes = vec![facts];
        for (level, items) in self.levels.iter().enumerate() {
            if items.len().is_multiple_of(2) {
                break;
            }
            let mut parent = items[items.len() - 1].clone();
            parent.merge(&nodes[level]);
            nodes.push(parent);
        }
        nodes
    }

    fn commit(&mut self, role: &str, text: &str, body: Body, nodes: Vec<Facts>) {
        for (level, node) in nodes.into_iter().enumerate() {
            if level == self.levels.len() {
                self.levels.push(Vec::new())
            }
            self.levels[level].push(node);
        }
        self.messages.push(Leaf {
            role: role.into(),
            preview: cap(text, 512).to_string(),
            body,
        });
    }

    // Any range can be decomposed into at most two aligned nodes per level.
    pub(crate) fn facts(&self, mut start: usize, end: usize) -> Facts {
        let mut out = Facts::empty();
        while start < end {
            let level = start.trailing_zeros().min((end - start).ilog2()) as usize;
            out.merge(&self.levels[level][start >> level]);
            start += 1 << level;
        }
        out
    }

    pub(crate) fn leaf(&self, index: usize) -> (&str, &str) {
        let leaf = &self.messages[index];
        (&leaf.role, &leaf.preview)
    }

    fn summary(&self, start: usize, end: usize) -> String {
        let text = if start + 1 == end {
            self.messages[start].preview.clone()
        } else {
            render_summary(&self.facts(start, end), start, end)
        };
        text.replace(['\r', '\n'], " ")
    }

    pub(crate) fn span(&self, count: usize) -> usize {
        count.div_ceil(self.line_limit).next_power_of_two()
    }

    pub fn view_text(&self, budget: usize) -> String {
        const OPEN: &str = "<chat>\n";
        const CLOSE: &str = "</chat>";
        let available = budget.min(64 * 1024);
        if available < OPEN.len() + CLOSE.len() {
            return String::new();
        }
        let mut span = self.span(self.len());
        loop {
            let mut body = String::from(OPEN);
            let mut fits = true;
            for start in (0..self.len()).step_by(span) {
                let end = (start + span).min(self.len());
                let prefix = format!("{start}+{}|", end - start);
                let text = self.summary(start, end);
                let overhead = body.len() + prefix.len() + 1 + CLOSE.len();
                if overhead + text.len() > available && span < self.len() {
                    fits = false;
                    break;
                }
                if overhead <= available {
                    body.push_str(&prefix);
                    body.push_str(cap(&text, available - overhead));
                    body.push('\n');
                }
            }
            if fits {
                body.push_str(CLOSE);
                return body;
            }
            span *= 2;
        }
    }

    pub fn try_zoom(&self, id: usize, n: usize) -> Result<String, String> {
        if n == 0 || id >= self.len() || n > self.len() - id {
            return Err(format!("zoom {id}+{n} is outside the log"));
        }
        if n == 1 {
            return self.messages[id].body.text();
        }
        let left = n.next_power_of_two() / 2;
        let middle = id + left;
        let right = n - left;
        Ok(format!(
            "{id}+{left}|{}\n{middle}+{right}|{}",
            self.summary(id, middle),
            self.summary(middle, id + n)
        ))
    }

    pub fn zoom(&self, id: usize, n: usize) -> String {
        self.try_zoom(id, n).unwrap_or_else(|e| e)
    }
}

pub(crate) fn cap(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes)]
}
fn utc_date() -> String {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn post_line(url: &str, body: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or("optchat mirror expects http://host:port/path")?;
    let (hostport, path) = match rest.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (rest, "/".to_string()),
    };
    let addr = hostport
        .to_socket_addrs()
        .map_err(|err| err.to_string())?
        .next()
        .ok_or("no address")?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(400))
        .map_err(|err| err.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_millis(400)))
        .ok();
    stream
        .set_write_timeout(Some(Duration::from_millis(400)))
        .ok();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {hostport}\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut buf = [0u8; 32];
    let _ = stream.read(&mut buf);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn view_merges_and_zoom_opens_the_message() {
        let mut log = EndlessLog::new();
        let dir = std::env::temp_dir().join(format!("surface-optchat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        log.attach_dir(dir.clone()).unwrap();
        log.append("agent", "opened the desk").unwrap();
        log.append("tool", "nav=tickets claims=1/1 tapped ticket-t1")
            .unwrap();
        log.append("agent", "filed the heating request for unit 1204")
            .unwrap();
        log.append("subagent", "done: request sent").unwrap();
        let view = log.view_text(80);
        assert!(view.starts_with("<chat>\n"));
        assert!(view.contains("+"));
        assert!(view.ends_with("</chat>"));
        assert!(view.lines().filter(|line| line.contains('|')).count() < 4);
        assert_eq!(log.zoom(0, 1), "opened the desk");
        let opened = log.zoom(0, 2);
        assert!(opened.contains("0+1|"));
        assert!(opened.contains("1+1|"));
        let main = std::fs::read_dir(dir.join("main"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let first = std::io::BufReader::new(std::fs::File::open(main).unwrap())
            .lines()
            .next()
            .unwrap()
            .unwrap();
        assert!(first.contains("\"kind\":\"unii\""));
        assert!(first.contains("opened the desk"));
        let tree = std::fs::read_dir(dir.join("tree"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let node = std::io::BufReader::new(std::fs::File::open(tree).unwrap())
            .lines()
            .next()
            .unwrap()
            .unwrap();
        assert!(node.contains("\"size\":"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mirror_posts_the_message_line() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = sock.read(&mut buf).unwrap();
            String::from_utf8_lossy(&buf[..n]).to_string()
        });
        let body = r#"{"i":0,"kind":"unii","text":"hello"}"#;
        post_line(&format!("http://127.0.0.1:{port}/v1/log"), body).unwrap();
        let got = handle.join().unwrap();
        assert!(got.contains("POST /v1/log"));
        assert!(got.contains(body));
    }
}
