use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use hail_core::auth::{BrowserOpenError, BrowserOpener};
use url::{Url, form_urlencoded};

use super::{CODE, Fake, Form, lock, parse_form};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Callback {
    Code,
    WrongState,
    WrongIssuer,
    Refused,
    WrongPath,
    Post,
    SecondHost,
    WrongHost,
    Oversized,
    DuplicateCode,
    DuplicateState,
    Nothing,
}

pub struct CallbackBrowser {
    fake: Arc<Fake>,
    callback: Callback,
    pub opened: Mutex<Option<Form>>,
    answer: Mutex<Option<JoinHandle<String>>>,
}

pub fn send_raw(port: u16, head: &str) -> String {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return String::new();
    };
    if stream.write_all(head.as_bytes()).is_err() {
        return String::new();
    }
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

fn query(pairs: &[(&str, &str)]) -> String {
    let mut out = form_urlencoded::Serializer::new(String::new());
    for (name, value) in pairs {
        out.append_pair(name, value);
    }
    out.finish()
}

impl CallbackBrowser {
    pub fn new(fake: &Arc<Fake>, callback: Callback) -> Arc<CallbackBrowser> {
        Arc::new(CallbackBrowser {
            fake: Arc::clone(fake),
            callback,
            opened: Mutex::new(None),
            answer: Mutex::new(None),
        })
    }

    pub fn answer(&self) -> String {
        lock(&self.answer)
            .take()
            .map(|handle| handle.join().unwrap())
            .unwrap_or_default()
    }

    fn head(&self, port: u16, state: &str) -> Option<String> {
        let issuer = self.fake.issuer.as_str();
        let target = match self.callback {
            Callback::Code
            | Callback::Post
            | Callback::SecondHost
            | Callback::WrongHost
            | Callback::Oversized => {
                format!(
                    "/cb?{}",
                    query(&[("code", CODE), ("state", state), ("iss", issuer)])
                )
            }
            Callback::WrongState => format!(
                "/cb?{}",
                query(&[("code", CODE), ("state", "forged"), ("iss", issuer)])
            ),
            Callback::WrongIssuer => format!(
                "/cb?{}",
                query(&[
                    ("code", CODE),
                    ("state", state),
                    ("iss", "https://evil.example")
                ])
            ),
            Callback::Refused => format!(
                "/cb?{}",
                query(&[
                    ("error", "access_denied"),
                    ("state", state),
                    ("iss", issuer)
                ])
            ),
            Callback::DuplicateCode => format!(
                "/cb?{}",
                query(&[
                    ("code", CODE),
                    ("code", "other"),
                    ("state", state),
                    ("iss", issuer)
                ])
            ),
            Callback::DuplicateState => format!(
                "/cb?{}",
                query(&[
                    ("code", CODE),
                    ("state", state),
                    ("state", state),
                    ("iss", issuer)
                ])
            ),
            Callback::WrongPath => format!(
                "/other?{}",
                query(&[("code", CODE), ("state", state), ("iss", issuer)])
            ),
            Callback::Nothing => return None,
        };
        let method = if self.callback == Callback::Post {
            "POST"
        } else {
            "GET"
        };
        let host = if self.callback == Callback::WrongHost {
            "evil.example".to_owned()
        } else {
            format!("127.0.0.1:{port}")
        };
        let mut head = format!("{method} {target} HTTP/1.1\r\nHost: {host}\r\n");
        if self.callback == Callback::SecondHost {
            head.push_str("Host: evil.example\r\n");
        }
        if self.callback == Callback::Oversized {
            head.push_str(&format!("X-Pad: {}\r\n", "a".repeat(9 * 1024)));
        }
        head.push_str("Connection: close\r\n\r\n");
        Some(head)
    }
}

impl BrowserOpener for CallbackBrowser {
    fn open(&self, url: &Url) -> Result<(), BrowserOpenError> {
        let params = parse_form(url.query().unwrap_or_default());
        *lock(&self.fake.pkce) = params.get("code_challenge").cloned();
        *lock(&self.fake.redirect) = params.get("redirect_uri").cloned();
        *lock(&self.opened) = Some(params.clone());
        let redirect = Url::parse(&params["redirect_uri"]).unwrap();
        let port = redirect.port().unwrap();
        if let Some(head) = self.head(port, &params["state"]) {
            *lock(&self.answer) = Some(std::thread::spawn(move || send_raw(port, &head)));
        }
        Ok(())
    }
}

pub struct SlowOpener {
    pub inner: Arc<CallbackBrowser>,
    pub release: Mutex<std::sync::mpsc::Receiver<()>>,
}

impl BrowserOpener for SlowOpener {
    fn open(&self, url: &Url) -> Result<(), BrowserOpenError> {
        self.inner.open(url)?;
        let _released = lock(&self.release).recv_timeout(std::time::Duration::from_secs(30));
        Ok(())
    }
}
