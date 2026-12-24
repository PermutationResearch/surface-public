//! A port on this computer that leads to `adb` on a cloud phone. E2B passes only
//! web traffic on, so each connection goes through a WebSocket of its own.
use rustls::{pki_types::ServerName, ClientConnection};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, PoisonError,
    },
    thread,
    time::Duration,
};
use surface_agent::web;
use tungstenite::{client::IntoClientRequest, protocol::Role, Message, WebSocket};

const CONNECT: Duration = Duration::from_secs(10);
/// How long the far side may take no bytes before the line counts as cut.
const STUCK: Duration = Duration::from_secs(30);

/// The far end, and the token that opens it.
#[derive(Clone, Debug)]
pub struct Door {
    pub host: String,
    pub port: u16,
    /// Only a test goes without.
    pub secure: bool,
    pub token: String,
}

/// One connection that two threads use, one to read and one to write.
#[derive(Clone)]
struct Line {
    stream: Arc<TcpStream>,
    tls: Option<Arc<Mutex<ClientConnection>>>,
    /// What was read and is not asked for yet.
    ready: Vec<u8>,
}

impl Line {
    fn open(door: &Door) -> io::Result<Line> {
        let mut why = io::Error::from(ErrorKind::AddrNotAvailable);
        let mut places = (door.host.as_str(), door.port).to_socket_addrs()?;
        let stream = loop {
            let Some(place) = places.next() else {
                return Err(why);
            };
            match TcpStream::connect_timeout(&place, CONNECT) {
                Ok(stream) => break stream,
                Err(error) => why = error,
            }
        };
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(STUCK))?;
        let tls = if door.secure {
            let name = ServerName::try_from(door.host.clone()).map_err(io::Error::other)?;
            let session = ClientConnection::new(web::tls(), name).map_err(io::Error::other)?;
            Some(Arc::new(Mutex::new(session)))
        } else {
            None
        };
        Ok(Line {
            stream: Arc::new(stream),
            tls,
            ready: Vec::new(),
        })
    }

    fn send_all(&self, tls: &mut ClientConnection) -> io::Result<()> {
        while tls.wants_write() {
            tls.write_tls(&mut &*self.stream)?;
        }
        Ok(())
    }
}

impl Read for Line {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some(tls) = self.tls.clone() else {
            return (&*self.stream).read(buf);
        };
        while self.ready.is_empty() {
            // Not while the session is locked, as the other thread writes meanwhile.
            let mut raw = [0; 16 * 1024];
            let n = (&*self.stream).read(&mut raw)?;
            if n == 0 {
                return Ok(0);
            }
            let mut tls = tls.lock().unwrap_or_else(PoisonError::into_inner);
            let mut raw = &raw[..n];
            while !raw.is_empty() {
                tls.read_tls(&mut raw)?;
                let now = tls.process_new_packets().map_err(io::Error::other)?;
                let from = self.ready.len();
                self.ready.resize(from + now.plaintext_bytes_to_read(), 0);
                tls.reader().read_exact(&mut self.ready[from..])?;
                if now.peer_has_closed() {
                    break;
                }
            }
            self.send_all(&mut tls)?;
        }
        let n = buf.len().min(self.ready.len());
        buf[..n].copy_from_slice(&self.ready[..n]);
        self.ready.drain(..n);
        Ok(n)
    }
}

impl Write for Line {
    /// All of it or nothing, so that what two threads write never mixes.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(tls) = &self.tls else {
            return (&*self.stream).write(buf);
        };
        let mut tls = tls.lock().unwrap_or_else(PoisonError::into_inner);
        let mut left = buf;
        while !left.is_empty() {
            let n = tls.writer().write(left)?;
            left = &left[n..];
            self.send_all(&mut tls)?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        match &self.tls {
            Some(tls) => self.send_all(&mut tls.lock().unwrap_or_else(PoisonError::into_inner)),
            None => Ok(()),
        }
    }
}

/// Listens until it is dropped, which also cuts the connections through it.
pub struct Tunnel {
    open: Arc<Open>,
    port: u16,
}

struct Open {
    closed: AtomicBool,
    streams: Mutex<Vec<Arc<TcpStream>>>,
}

impl Tunnel {
    pub fn new(port: u16, door: Door) -> io::Result<Tunnel> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let port = listener.local_addr()?.port();
        let open = Arc::new(Open {
            closed: AtomicBool::new(false),
            streams: Mutex::default(),
        });
        let mine = Arc::clone(&open);
        thread::spawn(move || {
            for near in listener.incoming() {
                if mine.closed.load(Ordering::SeqCst) {
                    return;
                }
                let (Ok(near), door, open) = (near, door.clone(), Arc::clone(&mine)) else {
                    continue;
                };
                thread::spawn(move || {
                    // `adb` tries again by itself, and says when it cannot.
                    let _ = carry(near, &door, &open);
                });
            }
        });
        Ok(Tunnel { open, port })
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.open.closed.store(true, Ordering::SeqCst);
        for stream in self.open.streams().drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
        // Wakes the thread that waits for the next connection.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

impl Open {
    fn streams(&self) -> std::sync::MutexGuard<'_, Vec<Arc<TcpStream>>> {
        self.streams.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when the tunnel was closed meanwhile.
    fn keep(&self, streams: [&Arc<TcpStream>; 2]) -> bool {
        let mut all = self.streams();
        all.extend(streams.map(Arc::clone));
        !self.closed.load(Ordering::SeqCst)
    }

    fn forget(&self, streams: [&Arc<TcpStream>; 2]) {
        self.streams()
            .retain(|one| !streams.iter().any(|gone| Arc::ptr_eq(one, gone)));
    }
}

fn carry(near: TcpStream, door: &Door, open: &Open) -> Result<(), tungstenite::Error> {
    near.set_nodelay(true)?;
    let line = Line::open(door)?;
    let (near, far) = (Arc::new(near), Arc::clone(&line.stream));
    let both = [&near, &far];
    let result = if open.keep(both) {
        pass(&near, line, door)
    } else {
        Ok(())
    };
    for stream in both {
        let _ = stream.shutdown(Shutdown::Both);
    }
    open.forget(both);
    result
}

fn pass(near: &Arc<TcpStream>, line: Line, door: &Door) -> Result<(), tungstenite::Error> {
    let kind = if door.secure { "wss" } else { "ws" };
    let mut ask = format!("{kind}://{}:{}/", door.host, door.port).into_client_request()?;
    let token = door.token.parse().map_err(io::Error::other)?;
    ask.headers_mut().insert("e2b-traffic-access-token", token);
    line.stream.set_read_timeout(Some(STUCK))?;
    let mut writes = WebSocket::from_raw_socket(line.clone(), Role::Client, None);
    let (mut reads, _) = tungstenite::client(ask, line.clone())
        .map_err(|error| io::Error::other(error.to_string()))?;
    line.stream.set_read_timeout(None)?;

    let (from, far) = (Arc::clone(near), Arc::clone(&line.stream));
    let up = thread::spawn(move || {
        let mut part = vec![0; 64 * 1024];
        while let Ok(n @ 1..) = (&*from).read(&mut part) {
            if writes.send(Message::Binary(part[..n].to_vec())).is_err() {
                break;
            }
        }
        let _ = far.shutdown(Shutdown::Both);
    });
    let result = loop {
        match reads.read() {
            Ok(Message::Binary(bytes)) => {
                if let Err(error) = (&**near).write_all(&bytes) {
                    break Err(error.into());
                }
            }
            Ok(Message::Close(_)) => break Ok(()),
            Ok(_) => {}
            Err(error) => break Err(error),
        }
    };
    let _ = near.shutdown(Shutdown::Both);
    let _ = up.join();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A far end that sends everything back, and tells which token it was given.
    fn echo() -> (Door, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let tokens = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&tokens);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let seen = Arc::clone(&seen);
                thread::spawn(move || {
                    #[allow(clippy::result_large_err)]
                    let look = |ask: &tungstenite::handshake::server::Request, answer| {
                        let token = ask.headers()["e2b-traffic-access-token"].to_str();
                        seen.lock().unwrap().push(token.unwrap().to_owned());
                        Ok(answer)
                    };
                    let mut socket = tungstenite::accept_hdr(stream.unwrap(), look).unwrap();
                    while let Ok(message) = socket.read() {
                        if message.is_binary() && socket.send(message).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        let door = Door {
            host: "127.0.0.1".into(),
            port,
            secure: false,
            token: "key-1".into(),
        };
        (door, tokens)
    }

    #[test]
    fn bytes_go_both_ways_at_once_and_a_dropped_tunnel_cuts_them() {
        let (door, tokens) = echo();
        let tunnel = Tunnel::new(0, door).unwrap();
        let mut near = TcpStream::connect(("127.0.0.1", tunnel.port)).unwrap();
        near.set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let sent: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let (mut writer, all) = (near.try_clone().unwrap(), sent.clone());
        let writing = thread::spawn(move || writer.write_all(&all));
        let mut got = vec![0; sent.len()];
        near.read_exact(&mut got).unwrap();
        writing.join().unwrap().unwrap();
        assert!(got == sent, "the bytes came back different");
        assert_eq!(*tokens.lock().unwrap(), ["key-1"]);

        let port = tunnel.port;
        drop(tunnel);
        assert!(matches!(near.read(&mut [0; 1]), Ok(0) | Err(_)));
        // The port is free for the same phone's next start.
        let again = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(20));
            TcpListener::bind(("127.0.0.1", port)).is_ok()
        });
        assert!(again);
    }
}
