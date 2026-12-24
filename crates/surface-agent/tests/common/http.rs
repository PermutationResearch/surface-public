//! A started `Server` on a pretend phone service, and a small client for it.
#![allow(dead_code)] // Each test file uses its own part of this.
use crate::common::{temp_store, Folder, Phones};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread,
    time::Duration,
};
use surface_agent::{
    model::Model,
    runner::{Options, Runner},
    server,
    stop::Stop,
    store::{Customer, Store},
    voice::Voice,
    web,
};

pub struct Server {
    pub phones: Phones,
    pub store: Arc<Store>,
    url: String,
    runner: Arc<Runner>,
    _folder: Folder,
}

/// A customer with a key of each kind.
pub struct Joined {
    pub customer: Customer,
    pub tasks: Client,
    pub approve: Client,
}

impl Server {
    /// `change` sets what is not as usual for the runner.
    pub fn new(
        phones: Phones,
        model: Arc<dyn Model>,
        voice: Option<Voice>,
        change: impl FnOnce(Options) -> Options,
    ) -> Server {
        let (store, folder) = temp_store();
        let options = Options {
            tick: Duration::from_millis(10),
            settle: Duration::from_millis(1),
            asks: true,
            log: Box::new(|_| {}),
            ask_every: true,
            ..Options::new(
                Arc::clone(&store),
                Arc::clone(&phones.surface),
                Box::new(move |_| Ok(Arc::clone(&model))),
            )
        };
        let runner = Arc::new(Runner::new(change(options)).expect("a runner"));
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let url = format!("http://{}", listener.local_addr().expect("its address"));
        let server = Arc::new(server::Server {
            store: Arc::clone(&store),
            runner: Arc::clone(&runner),
            surface: Arc::clone(&phones.surface),
            voice,
            log: Box::new(|_| {}),
        });
        thread::spawn(move || server.serve(&listener));
        runner.start().expect("the runner starts");
        Server {
            phones,
            store,
            url,
            runner,
            _folder: folder,
        }
    }

    pub fn client(&self, key: Option<String>) -> Client {
        Client {
            url: self.url.clone(),
            key,
        }
    }

    /// A new customer who is given these phones.
    pub fn join<S: AsRef<str>>(&self, name: &str, serials: &[S]) -> Joined {
        let customer = self.store.add_customer(name, None).expect("a customer");
        for serial in serials {
            let given = self.store.give_phone(&customer, serial.as_ref());
            given.expect("a phone");
        }
        let key = |role| Some(self.store.add_key(&customer, role).expect("a key"));
        Joined {
            tasks: self.client(key("tasks")),
            approve: self.client(key("approve")),
            customer,
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.runner.close();
    }
}

pub struct Client {
    url: String,
    key: Option<String>,
}

impl Client {
    /// The status and the bytes that came back.
    pub fn send(&self, method: &str, path: &str, body: Option<&[u8]>) -> (u16, Vec<u8>) {
        let headers: Vec<(&str, String)> = self
            .key
            .iter()
            .map(|key| ("Authorization", format!("Bearer {key}")))
            .collect();
        let reply = web::send(&web::Request {
            method,
            url: &format!("{}{path}", self.url),
            headers: &headers,
            body,
            timeout: Duration::from_secs(10),
            stop: &Stop::default(),
        })
        .expect("an answer");
        (reply.status, reply.body)
    }

    /// A body that is sent as it is, and an answer in JSON.
    pub fn ask(&self, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
        let (status, body) = self.send(method, path, body.map(str::as_bytes));
        (status, serde_json::from_slice(&body).expect("JSON"))
    }

    pub fn get(&self, path: &str) -> (u16, Value) {
        self.ask("GET", path, None)
    }

    pub fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.ask("POST", path, Some(&body.to_string()))
    }

    pub fn connect(&self) -> TcpStream {
        let place = self.url.trim_start_matches("http://");
        let stream = TcpStream::connect(place).expect("the server listens");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("a timeout");
        stream
    }

    /// The head of a request of this client, up to the empty line.
    pub fn head(&self, method: &str, path: &str, more: &str) -> String {
        let key = self.key.as_deref().expect("a key");
        format!("{method} {path} HTTP/1.1\r\nAuthorization: Bearer {key}\r\n{more}\r\n")
    }

    /// The head of the answer, for what `send` does not tell, and its body.
    pub fn whole(&self, path: &str) -> (String, Vec<u8>) {
        let mut stream = self.connect();
        let head = self.head("GET", path, "");
        stream.write_all(head.as_bytes()).expect("sent");
        reply(&mut stream)
    }
}

/// Everything until the server closes, as head and body.
pub fn reply(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("the whole answer");
    let end = raw.windows(4).position(|four| four == b"\r\n\r\n");
    let body = raw.split_off(end.expect("a head") + 4);
    (String::from_utf8_lossy(&raw).into_owned(), body)
}

/// The field `name` of each item of a list.
pub fn each(list: &Value, name: &str) -> Vec<Value> {
    let items = list.as_array().expect("a list");
    items.iter().map(|item| json!(item[name])).collect()
}
