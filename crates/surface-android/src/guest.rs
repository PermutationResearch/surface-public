//! The way to an iPhone that QEMU runs, on Windows (vphone-windows) or Linux
//! (vphone-linux). Its control program, vphoned, is the one of our own iPhone
//! VM, but no program of the host stands between: QEMU passes a connection on
//! once it is told the port in the phone, and vphoned then speaks HTTP on it.
//!
//! Whoever reaches that connection owns the phone, as nothing asks for a
//! password. So Surface takes addresses of this computer only.

use serde_json::{json, Value};
use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader, Error, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

/// Where vphoned listens inside the phone.
const PORT: u32 = 1339;
/// A picture of the whole screen, in base64, is the longest reply.
const LONGEST: u64 = 64 << 20;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Guest {
    /// QEMU on Windows: `127.0.0.1:4456` unless it was started with another.
    Tcp(SocketAddr),
    /// QEMU on Linux: `/tmp/vphone-vsock/3.sock`, named after the machine's number.
    #[cfg(unix)]
    Unix(std::path::PathBuf),
}

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

impl fmt::Display for Guest {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tcp(at) => at.fmt(out),
            #[cfg(unix)]
            Self::Unix(at) => at.display().fmt(out),
        }
    }
}

/// The phones that `SURFACE_IPHONES` names, as `Shop=127.0.0.1:4456, Try=4457`.
pub(crate) fn named(setting: &str) -> Result<Vec<(String, Guest)>, String> {
    let mut phones: Vec<(String, Guest)> = Vec::new();
    for part in setting.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let wrong = |why: &str| format!("SURFACE_IPHONES: {part}: {why}");
        let (name, at) = part
            .split_once('=')
            .ok_or_else(|| wrong("write it as Name=127.0.0.1:4456"))?;
        let (name, at) = (name.trim(), at.trim());
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"_-.".contains(&b);
        if name.is_empty() || !name.bytes().all(plain) {
            return Err(wrong("use letters, numbers, dots, _ or - in the name"));
        }
        let guest = Guest::parse(at).map_err(|why| wrong(&why))?;
        if phones.iter().any(|(n, g)| n == name || *g == guest) {
            return Err(wrong("this name or address is there twice"));
        }
        phones.push((name.into(), guest));
    }
    Ok(phones)
}

impl Guest {
    fn parse(at: &str) -> Result<Self, String> {
        #[cfg(unix)]
        if at.starts_with('/') {
            return Ok(Self::Unix(at.into()));
        }
        let at = match at.parse::<u16>() {
            Ok(port) => SocketAddr::from(([127, 0, 0, 1], port)),
            Err(_) => at.parse().map_err(|_| "this is no address")?,
        };
        if !at.ip().is_loopback() {
            return Err("only a phone of this computer, as its control has no password".into());
        }
        Ok(Self::Tcp(at))
    }

    /// A connection to vphoned itself.
    fn open(&self, limit: Duration) -> std::io::Result<BufReader<Box<dyn Stream>>> {
        let limit = Some(limit);
        let stream: Box<dyn Stream> = match self {
            Self::Tcp(at) => {
                let stream = TcpStream::connect_timeout(at, Duration::from_secs(2))?;
                stream.set_nodelay(true)?;
                stream.set_read_timeout(limit)?;
                stream.set_write_timeout(limit)?;
                Box::new(stream)
            }
            #[cfg(unix)]
            Self::Unix(at) => {
                let stream = std::os::unix::net::UnixStream::connect(at)?;
                stream.set_read_timeout(limit)?;
                stream.set_write_timeout(limit)?;
                Box::new(stream)
            }
        };
        let mut stream = BufReader::new(stream);
        stream
            .get_mut()
            .write_all(format!("CONNECT {PORT}\n").as_bytes())?;
        if !line(&mut stream)?.starts_with("OK") {
            return Err(Error::other("iOS has not started yet"));
        }
        Ok(stream)
    }

    /// Whether iOS runs and its control program listens.
    pub fn running(&self) -> bool {
        self.open(Duration::from_secs(2)).is_ok()
    }

    /// Ask vphoned for one thing. The outer error is of the connection, the
    /// inner one is what the phone said.
    pub fn rpc(
        &self,
        method: &str,
        params: &Value,
        limit: Duration,
    ) -> std::io::Result<Result<Value, String>> {
        let body = json!({"id": 1, "method": method, "params": params}).to_string();
        let mut stream = self.open(limit)?;
        let head = head("POST", "/v1/rpc", "application/json", body.len() as u64);
        stream
            .get_mut()
            .write_all(&[head.as_bytes(), body.as_bytes()].concat())?;
        reply(&mut stream)
    }

    /// Copy a file of this computer to the phone.
    pub fn put(
        &self,
        file: &Path,
        there: &str,
        limit: Duration,
    ) -> std::io::Result<Result<Value, String>> {
        let mut file = File::open(file)?;
        let size = file.metadata()?.len();
        let mut stream = self.open(limit)?;
        let path = format!("/v1/files/content?path={}", escaped(there));
        let head = head("PUT", &path, "application/octet-stream", size);
        stream.get_mut().write_all(head.as_bytes())?;
        if std::io::copy(&mut Read::by_ref(&mut file).take(size), stream.get_mut())? != size {
            return Err(Error::other("the file became shorter while it was read"));
        }
        reply(&mut stream)
    }
}

/// vphoned wants its own name or this one, and drops a connection whose sending
/// side is closed, so that is left open until the reply is there.
fn head(verb: &str, path: &str, kind: &str, size: u64) -> String {
    format!("{verb} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: {kind}\r\nContent-Length: {size}\r\n\r\n")
}

fn escaped(path: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~/".contains(&b);
    path.bytes()
        .map(|b| {
            if plain(b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn line(from: &mut impl BufRead) -> std::io::Result<String> {
    let mut line = String::new();
    from.take(8 << 10).read_line(&mut line)?;
    if !line.ends_with('\n') {
        return Err(Error::other("the phone closed the connection"));
    }
    Ok(line)
}

fn reply(from: &mut impl BufRead) -> std::io::Result<Result<Value, String>> {
    let status = line(from)?;
    let ok = status
        .split(' ')
        .nth(1)
        .is_some_and(|code| code.starts_with('2'));
    let mut size = None;
    for _ in 0..100 {
        let field = line(from)?;
        if field.trim_end().is_empty() {
            break;
        }
        if let Some((name, value)) = field.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                size = value.trim().parse::<u64>().ok();
            }
        }
    }
    let size = size
        .filter(|size| *size <= LONGEST)
        .ok_or_else(|| Error::other("the phone sent no length, or one that is too long"))?;
    let mut body = Vec::new();
    if from.take(size).read_to_end(&mut body)? as u64 != size {
        return Err(Error::other("the phone sent half a reply"));
    }
    let mut said: Value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).map_err(|_| Error::other("the phone sent no JSON"))?
    };
    let error = &said["error"];
    if ok && error.is_null() {
        return Ok(Ok(said["result"].take()));
    }
    let why = error["message"]
        .as_str()
        .or(error.as_str())
        .unwrap_or("no reason given");
    Ok(Err(why.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_phones_of_this_computer_are_named() {
        let two = named("Shop=4456, Try = 127.0.0.1:4457,").unwrap();
        let said: Vec<String> = two.iter().map(|(n, g)| format!("{n} {g}")).collect();
        assert_eq!(said, ["Shop 127.0.0.1:4456", "Try 127.0.0.1:4457"]);
        assert_eq!(named(" ").unwrap(), []);
        #[cfg(unix)]
        assert_eq!(
            named("A=/tmp/v/3.sock").unwrap()[0].1.to_string(),
            "/tmp/v/3.sock"
        );
        for (wrong, why) in [
            ("4456", "write it as"),
            ("A=192.168.1.9:4456", "only a phone of this computer"),
            ("A=0.0.0.0:4456", "only a phone of this computer"),
            ("A=there", "no address"),
            ("../A=4456", "in the name"),
            ("A=4456,A=4457", "twice"),
            ("A=4456,B=127.0.0.1:4456", "twice"),
        ] {
            let said = named(wrong).unwrap_err();
            assert!(said.contains(why), "{wrong}: {said}");
        }
    }

    #[test]
    fn replies_that_are_cut_or_wrong_are_refused() {
        let read = |text: &str| reply(&mut text.as_bytes());
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 14\r\n\r\n{\"result\": 7}\n";
        assert_eq!(read(ok).unwrap(), Ok(json!(7)));
        assert!(read(&ok[..ok.len() - 3]).is_err());
        assert!(read("HTTP/1.1 200 OK\r\n\r\n{}").is_err());
        assert!(read("HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n").is_err());
        assert!(read("").is_err());
        let no = "HTTP/1.1 415 No\r\nContent-Length: 14\r\n\r\n{\"error\":\"no\"}";
        assert_eq!(read(no).unwrap(), Err("no".into()));
        assert_eq!(escaped("/a b/é?.ipa"), "/a%20b/%C3%A9%3F.ipa");
    }
}
