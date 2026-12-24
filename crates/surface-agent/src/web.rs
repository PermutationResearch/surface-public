//! One HTTP request per connection, which a `Stop` cuts off at once. A model
//! that nobody waits for any more must not go on writing at somebody's cost.
use crate::{stop::Stop, Fail};
use rustls::{pki_types::ServerName, ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::Value;
use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

const CONNECT: Duration = Duration::from_secs(10);
const MOST: usize = 64 * 1024 * 1024;

pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, String)],
    pub body: Option<&'a [u8]>,
    pub timeout: Duration,
    pub stop: &'a Stop,
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    /// In seconds.
    pub retry_after: Option<f64>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn start(&self, most: usize) -> String {
        String::from_utf8_lossy(&self.body)
            .chars()
            .take(most)
            .collect()
    }
}

struct Url<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    path: &'a str,
}

fn split(url: &str) -> Option<Url<'_>> {
    let (secure, rest) = match url.split_once("://")? {
        ("http", rest) => (false, rest),
        ("https", rest) => (true, rest),
        _ => return None,
    };
    let (place, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => (host, port.parse().ok()?),
        _ => (place, if secure { 443 } else { 80 }),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (!host.is_empty() && !host.contains('@')).then_some(Url {
        secure,
        host,
        port,
        path: if path.is_empty() { "/" } else { path },
    })
}

pub fn is_url(url: &str) -> bool {
    split(url).is_some()
}

/// A stream that gives up at a set time, however slowly the bytes come.
struct Timed(TcpStream, Instant);

impl Timed {
    fn left(&self) -> io::Result<Option<Duration>> {
        let left = self.1.saturating_duration_since(Instant::now());
        match left.is_zero() {
            true => Err(io::ErrorKind::TimedOut.into()),
            false => Ok(Some(left)),
        }
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.set_read_timeout(self.left()?)?;
        self.0.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(self.left()?)?;
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

trait Both: Read + Write {}
impl<T: Read + Write> Both for T {}

pub fn tls() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            // Deprecated for having no key exchange that withstands a quantum
            // computer. The other library needs a C compiler and CMake to build.
            #[allow(deprecated)]
            let ring = Arc::new(rustls::crypto::ring::default_provider());
            let config =
                ClientConfig::builder_with_provider(ring).with_safe_default_protocol_versions();
            // Fails only for a provider that knows none of the usual ciphers.
            let config = config.expect("ring speaks TLS 1.2 and 1.3");
            Arc::new(config.with_root_certificates(roots).with_no_client_auth())
        })
        .clone()
}

fn connect(url: &Url, until: Instant) -> io::Result<TcpStream> {
    let mut why = io::Error::from(io::ErrorKind::AddrNotAvailable);
    for place in (url.host, url.port).to_socket_addrs()? {
        let left = until.saturating_duration_since(Instant::now()).min(CONNECT);
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match TcpStream::connect_timeout(&place, left) {
            Ok(stream) => return Ok(stream),
            Err(error) => why = error,
        }
    }
    Err(why)
}

/// Each request leaves a port behind that rests for a while after it. With many
/// phones at work a new connection can be given one of those and fail, on
/// Windows above all. Nothing was sent then, so it is safe to try once more.
fn with_a_free_port<T>(
    until: Instant,
    stop: &Stop,
    mut connect: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let until = until.min(Instant::now() + CONNECT);
    let mut pause = Duration::from_millis(20);
    loop {
        let error = match connect() {
            Err(error) if no_port(&error) => error,
            other => return other,
        };
        let wait = pause.mul_f64(apart());
        if Instant::now() + wait >= until || stop.sleep(wait).is_err() {
            return Err(error);
        }
        pause = (pause * 2).min(Duration::from_millis(500));
    }
}

fn no_port(error: &io::Error) -> bool {
    use io::ErrorKind::{AddrInUse, AddrNotAvailable};
    // Without a code it is our own, for a name that has no address.
    error.raw_os_error().is_some() && matches!(error.kind(), AddrInUse | AddrNotAvailable)
}

/// `Err(None)` when it was stopped, else what went wrong.
pub fn send(request: &Request) -> Result<Reply, Option<String>> {
    let reply = exchange(request);
    if request.stop.stopped() {
        return Err(None);
    }
    reply.map_err(|error| {
        Some(match error.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "it took too long".into(),
            io::ErrorKind::ConnectionRefused => "nothing listens there".into(),
            _ => error.to_string(),
        })
    })
}

fn exchange(request: &Request) -> io::Result<Reply> {
    let until = Instant::now() + request.timeout;
    let url = split(request.url).ok_or_else(|| io::Error::other("that is no web address"))?;
    let stream = with_a_free_port(until, request.stop, || connect(&url, until))?;
    stream.set_nodelay(true)?;
    let mine = stream.try_clone()?;
    let _hook = request.stop.then(move || {
        let _ = mine.shutdown(Shutdown::Both);
    });
    let timed = Timed(stream, until);
    let mut stream: Box<dyn Both> = if url.secure {
        let name = ServerName::try_from(url.host.to_owned()).map_err(io::Error::other)?;
        let session = ClientConnection::new(tls(), name).map_err(io::Error::other)?;
        Box::new(StreamOwned::new(session, timed))
    } else {
        Box::new(timed)
    };

    let host = match url.host.contains(':') {
        true => format!("[{}]", url.host),
        false => url.host.to_owned(),
    };
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {host}:{}\r\nConnection: close\r\nAccept: */*\r\nUser-Agent: surface\r\n",
        request.method, url.path, url.port
    );
    for (name, value) in request.headers {
        // A new line in a key would start a header of its own.
        if value.contains(['\r', '\n']) {
            return Err(io::Error::other(format!("{name} holds a new line")));
        }
        head += &format!("{name}: {value}\r\n");
    }
    let body = request.body.unwrap_or_default();
    if request.body.is_some() {
        head += &format!("Content-Length: {}\r\n", body.len());
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    // One that answers before it has read everything says why in its answer.
    let written = stream.write_all(body).and_then(|()| stream.flush());
    match read_reply(&mut stream) {
        Err(error) => Err(written.err().unwrap_or(error)),
        reply => reply,
    }
}

enum Length {
    Known(usize),
    Chunks,
    ToTheEnd,
}

fn read_reply(stream: &mut dyn Both) -> io::Result<Reply> {
    let mut raw = Vec::new();
    let mut more = |raw: &mut Vec<u8>| -> io::Result<bool> {
        let mut part = [0; 16 * 1024];
        let n = match stream.read(&mut part) {
            // Many servers close a secure connection without saying so.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => 0,
            other => other?,
        };
        raw.extend_from_slice(&part[..n]);
        match raw.len() > MOST {
            true => Err(io::Error::other("the answer is too long")),
            false => Ok(n > 0),
        }
    };
    let cut = || io::Error::other("the answer was cut off");
    let (status, retry_after, length) = loop {
        let mut headers = [httparse::EMPTY_HEADER; 100];
        let mut reply = httparse::Response::new(&mut headers);
        if let httparse::Status::Complete(end) = reply.parse(&raw).map_err(io::Error::other)? {
            let status = reply.code.unwrap_or(0);
            let get = |name: &str| {
                let found = reply
                    .headers
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case(name));
                found
                    .and_then(|h| std::str::from_utf8(h.value).ok())
                    .map(str::trim)
            };
            let length =
                if get("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
                    Length::Chunks
                } else if let Some(length) = get("content-length") {
                    Length::Known(length.parse().map_err(io::Error::other)?)
                } else {
                    Length::ToTheEnd
                };
            let retry_after = get("retry-after").and_then(|v| v.parse().ok());
            raw.drain(..end);
            // "Continue" and the like come before the real answer.
            if status >= 200 {
                break (status, retry_after, length);
            }
        } else if !more(&mut raw)? {
            return Err(cut());
        }
    };
    let body = match length {
        _ if status == 204 || status == 304 => Vec::new(),
        Length::Known(length) => {
            while raw.len() < length {
                if !more(&mut raw)? {
                    return Err(cut());
                }
            }
            raw.truncate(length);
            raw
        }
        Length::Chunks => loop {
            if raw.ends_with(b"\r\n\r\n") || raw == b"0\r\n\r\n" {
                if let Some(body) = joined(&raw) {
                    break body;
                }
            }
            if !more(&mut raw)? {
                return Err(cut());
            }
        },
        Length::ToTheEnd => {
            while more(&mut raw)? {}
            raw
        }
    };
    Ok(Reply {
        status,
        retry_after,
        body,
    })
}

/// The chunks as one, or None while the last one is missing.
fn joined(mut raw: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let httparse::Status::Complete((start, size)) = httparse::parse_chunk_size(raw).ok()?
        else {
            return None;
        };
        if size == 0 {
            return Some(body);
        }
        let end = start.checked_add(usize::try_from(size).ok()?)?;
        body.extend_from_slice(raw.get(start..end)?);
        raw = raw.get(end + 2..)?;
    }
}

pub fn random() -> f64 {
    let mut bytes = [0; 4];
    // Without it nothing is spread out, and all else still works.
    let _ = getrandom::fill(&mut bytes);
    f64::from(u32::from_le_bytes(bytes)) / f64::from(u32::MAX)
}

/// Many phones that failed together must not all try again together.
pub fn apart() -> f64 {
    0.75 + random() / 2.0
}

pub struct Post<'a> {
    pub url: String,
    pub headers: Vec<(&'a str, String)>,
    pub body: String,
    pub timeout: Duration,
    pub who: &'a str,
    pub stop: &'a Stop,
}

const TRIES: u32 = 3;

/// One JSON request, tried again when trying again can help.
pub fn post_json(post: Post) -> Result<Value, Fail> {
    post_json_after(post, Duration::from_millis(500))
}

pub fn post_json_after(post: Post, pause: Duration) -> Result<Value, Fail> {
    let who = post.who;
    let mut headers = vec![("Content-Type", "application/json".to_owned())];
    headers.extend(post.headers);
    for turn in 1.. {
        let slower = pause * 2u32.pow(turn);
        let sent = send(&Request {
            method: "POST",
            url: &post.url,
            headers: &headers,
            body: Some(post.body.as_bytes()),
            timeout: post.timeout,
            stop: post.stop,
        });
        let reply = match sent {
            Ok(reply) => reply,
            Err(None) => return Err(Fail::Stopped),
            Err(Some(why)) if turn >= TRIES => {
                return Err(Fail::service(format!("{who} did not answer: {why}")))
            }
            Err(Some(_)) => {
                post.stop.sleep(slower.mul_f64(apart()))?;
                continue;
            }
        };
        if reply.ok() {
            return serde_json::from_slice(&reply.body)
                .map_err(|_| Fail::service(format!("{who} gave an answer that is not JSON")));
        }
        // A redirect could carry the key and the screen somewhere else, so it
        // is not followed.
        let again = matches!(reply.status, 408 | 409 | 429 | 500..);
        if !again || turn >= TRIES {
            let message = format!("{who} answered {}: {}", reply.status, reply.start(300));
            return Err(Fail::Service {
                message,
                fatal: !again,
                shown: None,
            });
        }
        // Never sooner than the service asked for.
        let asked = reply.retry_after.filter(|s| s.is_finite() && *s > 0.0);
        let wait = asked.map_or(slower, |s| Duration::from_secs_f64(s.min(30.0)));
        let wait = wait.min(Duration::from_secs(30));
        post.stop.sleep(wait.mul_f64(apart() + 0.25))?;
    }
    unreachable!("the last try returns")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As this system says it, with its own code.
    fn in_use() -> io::Error {
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        std::net::TcpListener::bind(held.local_addr().unwrap()).unwrap_err()
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_millis(200)
    }

    #[test]
    fn a_connection_without_a_free_port_is_tried_again() {
        let mut tries = 0;
        let far = Instant::now() + Duration::from_secs(30);
        let got = with_a_free_port(far, &Stop::default(), || {
            tries += 1;
            if tries < 4 {
                Err(in_use())
            } else {
                Ok(tries)
            }
        });
        assert_eq!(got.unwrap(), 4);

        let none = with_a_free_port(soon(), &Stop::default(), || Err::<(), _>(in_use()));
        assert_eq!(none.unwrap_err().kind(), io::ErrorKind::AddrInUse);
    }

    #[test]
    fn nothing_else_is_tried_again_and_a_stop_ends_it() {
        let mut tries = 0;
        let refused = with_a_free_port(soon(), &Stop::default(), || {
            tries += 1;
            Err::<(), _>(io::ErrorKind::ConnectionRefused.into())
        });
        assert!(refused.is_err());
        assert_eq!(tries, 1);

        let stop = Stop::default();
        stop.stop();
        tries = 0;
        let stopped = with_a_free_port(soon(), &stop, || {
            tries += 1;
            Err::<(), _>(in_use())
        });
        assert!(stopped.is_err());
        assert_eq!(tries, 1);
    }
}
