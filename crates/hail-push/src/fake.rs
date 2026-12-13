use std::collections::VecDeque;
use std::convert::Infallible;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, Version};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use uuid::Uuid;

const DEVICE_PREFIX: &str = "/3/device/";
const PUSHES_PATH: &str = "/fake/pushes";
const ANSWER_PATH: &str = "/fake/answer";
const MAX_BODY_BYTES: usize = 64 * 1024;
const SHOWN_TOKEN_CHARS: usize = 8;
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub struct ReceivedPush {
    pub method: String,
    pub path: String,
    pub version: Version,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub answered: u16,
}

impl ReceivedPush {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn summary(&self) -> Value {
        let token_prefix: String = self
            .path
            .strip_prefix(DEVICE_PREFIX)
            .unwrap_or_default()
            .chars()
            .take(SHOWN_TOKEN_CHARS)
            .collect();
        json!({
            "token_prefix": token_prefix,
            "push_type": self.header("apns-push-type"),
            "topic": self.header("apns-topic"),
            "priority": self.header("apns-priority"),
            "expiration": self.header("apns-expiration"),
            "authorized": self.header("authorization").is_some_and(|value| value.starts_with("bearer ")),
            "payload": serde_json::from_slice::<Value>(&self.body).unwrap_or(Value::Null),
            "answered": self.answered,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeAnswer {
    pub status: u16,
    pub reason: Option<String>,
}

impl FakeAnswer {
    pub fn ok() -> FakeAnswer {
        FakeAnswer {
            status: 200,
            reason: None,
        }
    }

    pub fn error(status: u16, reason: &str) -> FakeAnswer {
        FakeAnswer {
            status,
            reason: Some(reason.to_owned()),
        }
    }
}

#[derive(Default)]
struct State {
    received: Vec<ReceivedPush>,
    queued: VecDeque<FakeAnswer>,
    fallback: Option<FakeAnswer>,
    log: bool,
}

type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct FakeApns {
    address: SocketAddr,
    state: Shared,
    task: JoinHandle<()>,
}

impl FakeApns {
    pub async fn start(address: SocketAddr) -> io::Result<FakeApns> {
        let listener = TcpListener::bind(address).await?;
        let address = listener.local_addr()?;
        let state: Shared = Arc::default();
        let task = tokio::spawn(accept(listener, state.clone()));
        Ok(FakeApns {
            address,
            state,
            task,
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn received(&self) -> Vec<ReceivedPush> {
        lock(&self.state).received.clone()
    }

    pub fn queue(&self, answer: FakeAnswer) {
        lock(&self.state).queued.push_back(answer);
    }

    pub fn answer_always(&self, answer: FakeAnswer) {
        lock(&self.state).fallback = Some(answer);
    }

    pub fn log_to_stdout(&self, log: bool) {
        lock(&self.state).log = log;
    }
}

impl Drop for FakeApns {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn accept(listener: TcpListener, state: Shared) {
    let mut connections = JoinSet::new();
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                eprintln!("fake APNs cannot accept a connection: {error}");
                tokio::time::sleep(ACCEPT_BACKOFF).await;
                continue;
            }
        };
        while connections.try_join_next().is_some() {}
        let state = state.clone();
        connections.spawn(async move {
            let service = service_fn(move |request| handle(request, state.clone()));
            let served = auto::Builder::new(TokioExecutor::new())
                .serve_connection(TokioIo::new(stream), service)
                .await;
            if let Err(error) = served {
                eprintln!("fake APNs connection ended with an error: {error}");
            }
        });
    }
}

fn reply(status: StatusCode, body: Value) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body.to_string())));
    *response.status_mut() = status;
    response
}

async fn handle(
    request: Request<Incoming>,
    state: Shared,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_owned();
    let body = match Limited::new(body, MAX_BODY_BYTES).collect().await {
        Ok(collected) => collected.to_bytes().to_vec(),
        Err(_) => {
            return Ok(reply(
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({"reason": "PayloadTooLarge"}),
            ));
        }
    };
    match (&parts.method, path.as_str()) {
        (&Method::POST, device) if device.starts_with(DEVICE_PREFIX) => {
            let mut state = lock(&state);
            let answer = state
                .queued
                .pop_front()
                .or_else(|| state.fallback.clone())
                .unwrap_or_else(FakeAnswer::ok);
            let push = ReceivedPush {
                method: parts.method.to_string(),
                path,
                version: parts.version,
                headers: parts
                    .headers
                    .iter()
                    .map(|(name, value)| {
                        (
                            name.as_str().to_owned(),
                            String::from_utf8_lossy(value.as_bytes()).into_owned(),
                        )
                    })
                    .collect(),
                body,
                answered: answer.status,
            };
            if state.log {
                println!(
                    "push type={} topic={} answered={}",
                    push.header("apns-push-type").unwrap_or("-"),
                    push.header("apns-topic").unwrap_or("-"),
                    answer.status
                );
            }
            state.received.push(push);
            let status =
                StatusCode::from_u16(answer.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let mut response = match answer.reason {
                Some(reason) => reply(status, json!({"reason": reason})),
                None => Response::new(Full::new(Bytes::new())),
            };
            *response.status_mut() = status;
            if let Ok(value) = Uuid::new_v4().to_string().parse() {
                response.headers_mut().insert("apns-id", value);
            }
            Ok(response)
        }
        (&Method::GET, PUSHES_PATH) => {
            let pushes: Vec<Value> = lock(&state)
                .received
                .iter()
                .map(ReceivedPush::summary)
                .collect();
            Ok(reply(StatusCode::OK, Value::Array(pushes)))
        }
        (&Method::PUT, ANSWER_PATH) => {
            let parsed: Option<FakeAnswer> =
                serde_json::from_slice::<Value>(&body)
                    .ok()
                    .and_then(|value| {
                        let status = u16::try_from(value.get("status")?.as_u64()?).ok()?;
                        StatusCode::from_u16(status).ok()?;
                        let reason = value
                            .get("reason")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        Some(FakeAnswer { status, reason })
                    });
            match parsed {
                Some(answer) => {
                    lock(&state).fallback = Some(answer);
                    Ok(reply(StatusCode::OK, json!({})))
                }
                None => Ok(reply(
                    StatusCode::BAD_REQUEST,
                    json!({"error": "expected {\"status\": <code>, \"reason\": <text>}"}),
                )),
            }
        }
        _ => Ok(reply(StatusCode::NOT_FOUND, json!({"reason": "BadPath"}))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listing_shows_only_the_start_of_the_device_token() {
        let token = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
        let push = ReceivedPush {
            method: "POST".to_owned(),
            path: format!("{DEVICE_PREFIX}{token}"),
            version: Version::HTTP_2,
            headers: vec![(
                "authorization".to_owned(),
                "bearer secret.jwt.value".to_owned(),
            )],
            body: b"{}".to_vec(),
            answered: 200,
        };
        let listed = push.summary().to_string();
        assert!(listed.contains("\"token_prefix\":\"00112233\""), "{listed}");
        assert!(!listed.contains("0011223344"), "{listed}");
        assert!(!listed.contains("secret.jwt.value"), "{listed}");
    }
}
