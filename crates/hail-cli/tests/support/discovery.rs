use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const GATE_LIMIT: Duration = Duration::from_secs(60);

pub struct FakeDiscovery {
    pub origin: String,
    pub challenges: Arc<Mutex<Vec<String>>>,
    gate: Option<Arc<Gate>>,
}

#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn wait(&self) {
        let open = self.open.lock().unwrap();
        let _ = self
            .changed
            .wait_timeout_while(open, GATE_LIMIT, |open| !*open)
            .unwrap();
    }

    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

struct Script {
    gate: Option<Arc<Gate>>,
    document: Option<String>,
    replies: Mutex<VecDeque<Value>>,
    challenges: Arc<Mutex<Vec<String>>>,
}

fn document(origin: &str) -> String {
    json!({
        "issuer": origin,
        "name": "Fake Org",
        "api": [1],
        "min_client_version": "0.1.0",
        "dev_mode": true,
        "auth_methods": [{ "id": "local", "type": "password", "label": "Password", "flow": "challenge" }],
        "endpoints": {
            "authorize": "/oauth/authorize",
            "token": "/oauth/token",
            "challenge": "/oauth/challenge",
            "revoke": "/oauth/revoke"
        }
    })
    .to_string()
}

pub fn credentials_step(error: bool) -> Value {
    let mut step = json!({
        "status": "step",
        "auth_session": "fake-auth-session",
        "step": "credentials",
        "fields": [
            { "name": "username", "kind": "text", "label": "Email" },
            { "name": "password", "kind": "secret", "label": "Password" }
        ]
    });
    if error {
        step["error"] =
            json!({ "code": "invalid_credentials", "message": "Wrong user name or password" });
    }
    step
}

fn read_request(stream: &mut TcpStream) -> Option<(String, String)> {
    let mut request = Vec::new();
    let mut chunk = [0u8; 1024];
    let split = loop {
        if let Some(at) = request.windows(4).position(|window| window == b"\r\n\r\n") {
            break at + 4;
        }
        if request.len() > 16 * 1024 {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(read) => request.extend_from_slice(&chunk[..read]),
        }
    };
    let head = String::from_utf8_lossy(&request[..split]).into_owned();
    let length = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while request.len() < split + length {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(read) => request.extend_from_slice(&chunk[..read]),
        }
    }
    let body = String::from_utf8_lossy(&request[split..split + length]).into_owned();
    Some((head, body))
}

fn json_reply(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn answer(mut stream: TcpStream, script: &Script) {
    let Some((head, body)) = read_request(&mut stream) else {
        return;
    };
    let reply = if head.starts_with("GET /.well-known/hail ") && script.document.is_some() {
        if let Some(gate) = &script.gate {
            gate.wait();
        }
        json_reply("200 OK", script.document.as_deref().unwrap_or_default())
    } else if head.starts_with("POST /oauth/challenge ") {
        script.challenges.lock().unwrap().push(body);
        match script.replies.lock().unwrap().pop_front() {
            Some(reply) => json_reply("200 OK", &reply.to_string()),
            None => json_reply("400 Bad Request", r#"{"error":"invalid_session"}"#),
        }
    } else {
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
    };
    let _ = stream.write_all(reply.as_bytes());
}

impl FakeDiscovery {
    pub fn serving() -> FakeDiscovery {
        FakeDiscovery::start(true, Vec::new())
    }

    pub fn answering_not_found() -> FakeDiscovery {
        FakeDiscovery::start(false, Vec::new())
    }

    pub fn challenging(replies: Vec<Value>) -> FakeDiscovery {
        FakeDiscovery::start(true, replies)
    }

    pub fn gated() -> FakeDiscovery {
        FakeDiscovery::build(true, Vec::new(), Some(Arc::new(Gate::default())))
    }

    pub fn release(&self) {
        if let Some(gate) = &self.gate {
            gate.release();
        }
    }

    fn start(with_document: bool, replies: Vec<Value>) -> FakeDiscovery {
        FakeDiscovery::build(with_document, replies, None)
    }

    fn build(with_document: bool, replies: Vec<Value>, gate: Option<Arc<Gate>>) -> FakeDiscovery {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let challenges = Arc::new(Mutex::new(Vec::new()));
        let script = Arc::new(Script {
            gate: gate.clone(),
            document: with_document.then(|| document(&origin)),
            replies: Mutex::new(replies.into()),
            challenges: Arc::clone(&challenges),
        });
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let script = Arc::clone(&script);
                thread::spawn(move || answer(stream, &script));
            }
        });
        FakeDiscovery {
            origin,
            challenges,
            gate,
        }
    }
}

pub fn refused_origin() -> String {
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    origin
}
