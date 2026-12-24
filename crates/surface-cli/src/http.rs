//! One HTTP request per connection. WebSockets send coalesced snapshots and
//! never enqueue frames for a client that is behind.
use crate::{
    apps,
    cloud::{self, Cloud},
    media, phones,
    server::{self, ApiError, Response, Result},
    world::World,
};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use surface_android::Phones;
use tungstenite::{
    handshake::server::{create_response, write_response, Request},
    protocol::{Role, WebSocketConfig},
    Message, WebSocket,
};

const MAX_HEADER: usize = 16 * 1024;
const MAX_JSON: usize = 1024 * 1024;
const MAX_IMAGE: usize = 5 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

fn read_head(stream: &mut TcpStream, start: Instant) -> Result<(Request, Vec<u8>)> {
    let mut buf = [0; MAX_HEADER];
    let mut len = 0;
    loop {
        if len == MAX_HEADER {
            return Err(ApiError(431, "headers too large".into()));
        }
        let n = read_chunk(stream, start, &mut buf[len..])?;
        len += n;
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut parsed = httparse::Request::new(&mut headers);
        let httparse::Status::Complete(end) = parsed.parse(&buf[..len]).map_err(ApiError::bad)?
        else {
            continue;
        };
        let mut req = Request::builder()
            .method(parsed.method.unwrap_or(""))
            .uri(parsed.path.unwrap_or(""));
        if parsed.version != Some(1) || !parsed.path.is_some_and(|p| p.starts_with('/')) {
            return Err(ApiError::bad("expected HTTP/1.1 and a local path"));
        }
        for header in parsed.headers {
            if req
                .headers_ref()
                .is_some_and(|h| h.contains_key(header.name))
            {
                return Err(ApiError::bad("duplicate header"));
            }
            req = req.header(header.name, header.value);
        }
        return Ok((req.body(()).map_err(ApiError::bad)?, buf[end..len].to_vec()));
    }
}

fn read_chunk(stream: &mut TcpStream, start: Instant, buf: &mut [u8]) -> Result<usize> {
    let left = TIMEOUT.saturating_sub(start.elapsed());
    if left.is_zero() {
        return Err(ApiError(408, "request timeout".into()));
    }
    stream
        .set_read_timeout(Some(left))
        .map_err(ApiError::internal)?;
    match stream.read(buf) {
        Ok(0) => Err(ApiError::bad("incomplete request")),
        Ok(n) => Ok(n),
        Err(_) => Err(ApiError(408, "request read failed".into())),
    }
}

struct Access {
    token: String,
    // Opt-in for trusted local machines. Never put the permanent token in a page.
    dashboard_key: Option<String>,
}

fn authorize(req: &Request, addr: SocketAddr, access: &Access) -> Result<usize> {
    let h = req.headers();
    let host = h.get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
    if host != addr.to_string() && host != format!("localhost:{}", addr.port()) {
        return Err(ApiError(403, "invalid host".into()));
    }
    if h.get("origin")
        .is_some_and(|v| v != format!("http://{host}").as_str())
        || h.get("sec-fetch-site").is_some_and(|v| v == "cross-site")
    {
        return Err(ApiError(403, "invalid origin".into()));
    }
    let path = req.uri().path();
    let public = req.method() == "GET"
        && matches!(
            path,
            "/" | "/canvas"
                | "/health"
                | "/paint.wasm"
                | "/favicon.ico"
                | "/inter-regular.otf"
                | "/inter-semibold.otf"
        );
    if !public {
        let bearer = h
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "));
        let dashboard = access.dashboard_key.as_deref().is_some_and(|key| {
            bearer == Some(key)
                && h.get("sec-fetch-site").is_some_and(|v| v == "same-origin")
                && !h.contains_key("upgrade")
        });
        if bearer != Some(access.token.as_str()) && !dashboard {
            return Err(ApiError(401, "local access token required".into()));
        }
    }
    if h.contains_key("transfer-encoding") {
        return Err(ApiError::bad("only Content-Length is supported"));
    }
    let len = match h.get("content-length") {
        None => 0,
        Some(s) => s
            .to_str()
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or_else(|| ApiError::bad("invalid Content-Length"))?,
    };
    let media = media_type(req);
    let image = path.ends_with("/diff") && media == "image/png";
    let bytes = media == "application/octet-stream";
    let (package, app) = (path == "/v1/builds" && bytes, path == apps::PATH && bytes);
    let gallery = media::sent(path).is_some() && bytes;
    if req.method() == "POST"
        && !image
        && !package
        && !app
        && !gallery
        && media != "application/json"
    {
        return Err(ApiError(
            415,
            "expected application/json, PNG for diff or application/octet-stream for builds, android-apps and media".into(),
        ));
    }
    if req.method() != "POST" && len > 0 {
        return Err(ApiError::bad("unexpected body"));
    }
    let limit = if app {
        apps::MAX_APP
    } else if gallery {
        media::MAX_MEDIA
    } else if package {
        surface_webapp::MAX_PACKAGE
    } else if image || path.ends_with("/diff") || path.ends_with("/messages") {
        MAX_IMAGE
    } else {
        MAX_JSON
    };
    if len > limit {
        return Err(ApiError(413, "body exceeds limit".into()));
    }
    Ok(len)
}
fn media_type(req: &Request) -> &str {
    req.headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or("")
        .trim()
}
fn serve_request(
    stream: &mut TcpStream,
    world: &World,
    phones: &Phones,
    cloud: Option<&Arc<Cloud>>,
    access: &Access,
) -> Result<Option<Response>> {
    let start = Instant::now();
    let (req, mut body) = read_head(stream, start)?;
    let len = authorize(
        &req,
        stream.local_addr().map_err(ApiError::internal)?,
        access,
    )?;
    if body.len() > len {
        return Err(ApiError::bad("unexpected trailing data"));
    }
    if req.uri().path() == apps::PATH && req.method() == "POST" {
        if media_type(&req) != "application/octet-stream" {
            return Err(ApiError(
                415,
                "send the APK or IPA as application/octet-stream".into(),
            ));
        }
        // Its size has no use for a limit on the whole, only on each wait.
        stream
            .set_read_timeout(Some(TIMEOUT))
            .map_err(ApiError::internal)?;
        let left = (len - body.len()) as u64;
        let saved = world.android_apps.save(|file| {
            file.write_all(&body).map_err(ApiError::storage)?;
            apps::copy(&mut *stream, file, left)
        })?;
        return Ok(Some(server::ok(saved)));
    }
    if let ("POST", Some(name)) = (req.method().as_str(), media::sent(req.uri().path())) {
        if media_type(&req) != "application/octet-stream" {
            let reason = "send the picture or video as application/octet-stream";
            return Err(ApiError(415, reason.into()));
        }
        stream
            .set_read_timeout(Some(TIMEOUT))
            .map_err(ApiError::internal)?;
        let left = (len - body.len()) as u64;
        let saved = world.media.save(name, &body, &mut *stream, left)?;
        return Ok(Some(server::ok(saved)));
    }
    let mut filled = body.len();
    body.resize(len, 0);
    while filled < len {
        filled += read_chunk(stream, start, &mut body[filled..])?;
    }
    if req.headers().contains_key("upgrade") {
        if req.uri().path() != "/v1/stream" {
            return Err(ApiError::missing());
        }
        let response = create_response(&req).map_err(ApiError::bad)?;
        write_response(&mut *stream, &response).map_err(ApiError::bad)?;
        stream_snapshots(stream, world);
        return Ok(None);
    }
    let path = req
        .uri()
        .path_and_query()
        .ok_or_else(ApiError::missing)?
        .as_str();
    if req.method() == "GET"
        && matches!(req.uri().path(), "/" | "/canvas")
        && req
            .headers()
            .get("sec-fetch-dest")
            .is_some_and(|v| v == "document")
        && req
            .headers()
            .get("sec-fetch-mode")
            .is_some_and(|v| v == "navigate")
    {
        if let Some(key) = &access.dashboard_key {
            return Ok(Some(server::dashboard(key)));
        }
    }
    if (req.method().as_str(), path) == ("POST", "/v1/builds") {
        if media_type(&req) != "application/octet-stream" {
            let reason = "send the APK or IPA as application/octet-stream";
            return Err(ApiError(415, reason.into()));
        }
        return Ok(Some(server::ok(world.open_build(body)?)));
    }
    if let Some(rest) = path.strip_prefix(apps::PATH) {
        let method = req.method().as_str();
        return world
            .android_apps
            .route(phones, method, rest, &body)
            .map(Some);
    }
    if let Some(rest) = path.strip_prefix(media::PATH) {
        let method = req.method().as_str();
        return world.media.route(phones, method, rest, &body).map(Some);
    }
    if path == "/v1/phones" {
        return phones::computer(phones, req.method().as_str(), &body).map(Some);
    }
    if let Some(rest) = path.strip_prefix("/v1/procedures") {
        if rest.is_empty() || rest.starts_with('/') {
            return phones::procedures(phones, req.method().as_str(), rest, &body).map(Some);
        }
    }
    if path == "/v1/cloud" {
        return cloud::route(cloud, req.method().as_str(), &body).map(Some);
    }
    if path == "/v1/metrics" {
        let text = phones.metrics().into_bytes();
        return Ok(Some((200, "text/plain; version=0.0.4", text)));
    }
    if let Some(parts) = phones::parts(path) {
        let method = req.method().as_str();
        if let ("GET", [serial, "video"]) = (method, parts.as_slice()) {
            phones::send_video(stream, phones, serial)?;
            return Ok(None);
        }
        return phones::route(phones, method, &parts, &body).map(Some);
    }
    server::dispatch(world, req.method().as_str(), path, &body, media_type(&req)).map(Some)
}

fn stream_snapshots(stream: &mut TcpStream, world: &World) {
    if stream
        .set_read_timeout(Some(Duration::from_millis(50)))
        .is_err()
    {
        return;
    }
    let config = WebSocketConfig {
        max_frame_size: Some(4096),
        max_message_size: Some(4096),
        max_write_buffer_size: 2 * 1024 * 1024,
        ..Default::default()
    };
    let mut socket = WebSocket::from_raw_socket(stream, Role::Server, Some(config));
    let mut previous = String::new();
    loop {
        let sessions = world.summaries();
        let chats = server::chats(sessions.clone());
        let note = serde_json::json!({"type":"tick","sessions":sessions,"chats":chats}).to_string();
        if note != previous {
            if socket.send(Message::Text(note.clone())).is_err() {
                break;
            }
            previous = note;
        }
        match socket.read() {
            Ok(Message::Close(_)) => {
                let _ = socket.flush();
                break;
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => {
                if socket.flush().is_err() {
                    break;
                }
            }
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) => {}
            _ => break,
        }
    }
}
fn respond(mut stream: TcpStream, (status, content, data): Response) -> io::Result<()> {
    let reason = tungstenite::http::StatusCode::from_u16(status)
        .ok()
        .and_then(|s| s.canonical_reason())
        .unwrap_or("Error");
    write!(stream,"HTTP/1.1 {status} {reason}\r\nContent-Type: {content}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",data.len())?;
    stream.write_all(&data)?;
    if status >= 400 && status != 503 {
        // An early rejection can leave unread body bytes. Half-close first so
        // the peer sees the error response even if its upload is still in flight.
        stream.shutdown(std::net::Shutdown::Write)?;
        let deadline = Instant::now() + Duration::from_millis(50);
        let mut buf = [0; 8192];
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            stream.set_read_timeout(Some(left))?;
            if !matches!(stream.read(&mut buf), Ok(1..)) {
                break;
            }
        }
    }
    Ok(())
}
pub fn serve(
    world: World,
    phones: Arc<Phones>,
    cloud: Option<Arc<Cloud>>,
    listener: TcpListener,
    token: String,
    dashboard_key: Option<String>,
) -> io::Result<()> {
    let world = Arc::new(world);
    let ticking = Arc::downgrade(&world);
    thread::Builder::new()
        .name("surface-clock".into())
        .spawn(move || {
            while let Some(w) = ticking.upgrade() {
                w.tick(Instant::now());
                thread::sleep(Duration::from_secs_f64(1.0 / 120.0));
            }
        })?;
    let watched = Arc::downgrade(&phones);
    thread::Builder::new()
        .name("surface-phones".into())
        .spawn(move || {
            while let Some(phones) = watched.upgrade() {
                thread::sleep(phones.watch());
            }
        })?;
    let access = Arc::new(Access {
        token,
        dashboard_key,
    });
    // Only the accept loop creates leases. Each worker drops its lease on exit.
    let leases = Arc::new(());
    for connection in listener.incoming() {
        let Ok(mut stream) = connection else { continue };
        if stream.set_write_timeout(Some(TIMEOUT)).is_err() {
            continue;
        }
        if Arc::strong_count(&leases) > 64 {
            let _ = respond(
                stream,
                ApiError(503, "connection limit reached".into()).response(),
            );
            continue;
        }
        let lease = Arc::clone(&leases);
        let world = Arc::clone(&world);
        let phones = Arc::clone(&phones);
        let cloud = cloud.clone();
        let access = Arc::clone(&access);
        if let Err(err) = thread::Builder::new().spawn(move || {
            let _lease = lease;
            let response = serve_request(&mut stream, &world, &phones, cloud.as_ref(), &access)
                .unwrap_or_else(|e| Some(e.response()));
            if let Some(response) = response {
                let _ = respond(stream, response);
            }
        }) {
            eprintln!("connection worker: {err}");
        }
    }
    Ok(())
}
