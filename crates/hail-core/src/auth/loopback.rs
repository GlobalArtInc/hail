use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use hail_proto::Secret;
use hail_proto::auth::OAuthErrorCode;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use url::form_urlencoded;
use zeroize::Zeroizing;

use crate::auth::client::CallbackPages;
use crate::auth::error::{AuthError, CallbackError};

pub(crate) const CALLBACK_PATH: &str = "/cb";
const MAX_HEAD_BYTES: usize = 8 * 1024;
const READ_CHUNK: usize = 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PENDING: usize = 8;

pub(crate) struct Loopback {
    listener: TcpListener,
    address: SocketAddr,
}

pub(crate) struct Expected<'a> {
    pub(crate) state: &'a Secret,
    pub(crate) issuer: &'a str,
    pub(crate) pages: &'a CallbackPages,
}

pub(crate) enum Callback {
    Code(Secret),
    Refused {
        code: OAuthErrorCode,
        description: Option<String>,
    },
}

type Head = Result<Zeroizing<String>, CallbackError>;

async fn read_head(mut stream: TcpStream) -> Option<(TcpStream, Head)> {
    let mut buffer = Zeroizing::new(Vec::with_capacity(MAX_HEAD_BYTES));
    let mut chunk = Zeroizing::new([0u8; READ_CHUNK]);
    let read = tokio::time::timeout(HEAD_TIMEOUT, async {
        loop {
            if let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                return Some(Ok(end));
            }
            let room = MAX_HEAD_BYTES - buffer.len();
            if room == 0 {
                return Some(Err(CallbackError::Malformed));
            }
            let limit = room.min(READ_CHUNK);
            match stream.read(&mut chunk[..limit]).await {
                Ok(0) | Err(_) => return None,
                Ok(count) => buffer.extend_from_slice(&chunk[..count]),
            }
        }
    })
    .await;
    let head = match read {
        Ok(Some(Ok(end))) => std::str::from_utf8(&buffer[..end])
            .map(|text| Zeroizing::new(text.to_owned()))
            .map_err(|_| CallbackError::Malformed),
        Ok(Some(Err(error))) => Err(error),
        Ok(None) | Err(_) => return None,
    };
    Some((stream, head))
}

fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn request_target(head: &str, port: u16) -> Result<&str, CallbackError> {
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or(CallbackError::Malformed)?;
    let parts: Vec<&str> = request_line.split(' ').collect();
    let [method, target, version] = parts.as_slice() else {
        return Err(CallbackError::Malformed);
    };
    if *method != "GET" || !matches!(*version, "HTTP/1.1" | "HTTP/1.0") {
        return Err(CallbackError::Malformed);
    }
    let expected_host = format!("127.0.0.1:{port}");
    let mut hosts = 0;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(CallbackError::Malformed)?;
        if !is_token(name) {
            return Err(CallbackError::Malformed);
        }
        let value = value.trim_matches([' ', '\t']);
        if name.eq_ignore_ascii_case("host") {
            hosts += 1;
            if value != expected_host {
                return Err(CallbackError::Malformed);
            }
        }
        let has_body = name.eq_ignore_ascii_case("transfer-encoding")
            || (name.eq_ignore_ascii_case("content-length") && value != "0");
        if has_body {
            return Err(CallbackError::Malformed);
        }
    }
    if hosts != 1 {
        return Err(CallbackError::Malformed);
    }
    Ok(target)
}

fn evaluate(head: &str, port: u16, expected: &Expected<'_>) -> Result<Callback, CallbackError> {
    let target = request_target(head, port)?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != CALLBACK_PATH {
        return Err(CallbackError::Malformed);
    }
    let mut seen = BTreeSet::new();
    let mut state = None;
    let mut issuer = None;
    let mut code = None;
    let mut error = None;
    let mut description = None;
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        if !seen.insert(name.clone().into_owned()) {
            return Err(CallbackError::Malformed);
        }
        match name.as_ref() {
            "state" => state = Some(Zeroizing::new(value.into_owned())),
            "iss" => issuer = Some(value.into_owned()),
            "code" => code = Some(Secret::new(value.into_owned())),
            "error" => error = Some(value.into_owned()),
            "error_description" => description = Some(value.into_owned()),
            _ => {}
        }
    }
    let state = state.ok_or(CallbackError::Malformed)?;
    let matches: bool = state
        .as_bytes()
        .ct_eq(expected.state.expose().as_bytes())
        .into();
    if !matches {
        return Err(CallbackError::StateMismatch);
    }
    if issuer.as_deref() != Some(expected.issuer) {
        return Err(CallbackError::IssuerMismatch);
    }
    match (code, error) {
        (Some(code), None) if !code.expose().is_empty() => Ok(Callback::Code(code)),
        (None, Some(error)) if !error.is_empty() => Ok(Callback::Refused {
            code: OAuthErrorCode::from(error),
            description,
        }),
        _ => Err(CallbackError::Malformed),
    }
}

async fn respond(mut stream: TcpStream, status: &str, text: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\n\
         cache-control: no-store\r\nreferrer-policy: no-referrer\r\nx-content-type-options: nosniff\r\n\
         connection: close\r\n\r\n{text}",
        text.len()
    );
    let delivered = tokio::time::timeout(WRITE_TIMEOUT, async {
        stream.write_all(response.as_bytes()).await?;
        stream.shutdown().await
    })
    .await;
    drop(delivered);
}

impl Loopback {
    pub(crate) async fn bind() -> Result<Loopback, AuthError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| AuthError::Loopback)?;
        let address = listener.local_addr().map_err(|_| AuthError::Loopback)?;
        Ok(Loopback { listener, address })
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }

    pub(crate) fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", self.address.port())
    }

    pub(crate) async fn receive(self, expected: Expected<'_>) -> Result<Callback, AuthError> {
        let mut pending = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept(), if pending.len() < MAX_PENDING => {
                    let (stream, peer) = accepted.map_err(|_| AuthError::Loopback)?;
                    if peer.ip().is_loopback() {
                        pending.spawn(read_head(stream));
                    }
                }
                Some(joined) = pending.join_next() => {
                    let Some((stream, head)) = joined.map_err(|_| AuthError::TaskFailed)? else {
                        continue;
                    };
                    let outcome = head.and_then(|head| evaluate(&head, self.address.port(), &expected));
                    let (status, text) = match &outcome {
                        Ok(Callback::Code(_)) => ("200 OK", expected.pages.success.as_str()),
                        Ok(Callback::Refused { .. }) => ("200 OK", expected.pages.failure.as_str()),
                        Err(_) => ("400 Bad Request", expected.pages.failure.as_str()),
                    };
                    respond(stream, status, text).await;
                    return outcome.map_err(AuthError::from);
                }
            }
        }
    }
}
