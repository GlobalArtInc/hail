use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use hail_proto::Secret;
use hail_proto::client::HEADER_NAME;
use hail_proto::events::{
    CLOSE_ACCESS_TOKEN_EXPIRED, CLOSE_SESSION_REVOKED, EventEnvelope, EventType,
};
use reqwest::header::{AUTHORIZATION, HeaderValue, RETRY_AFTER};
use rustls::pki_types::ServerName;
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{WebSocketStream, client_async_with_config};
use url::{Host, Url};

use crate::auth::http::bearer;
use crate::auth::{AuthError, Session};
use crate::provisioning::api::EVENTS_PATH;
use crate::provisioning::backoff::Backoff;
use crate::provisioning::rejection::{Channel, Rejections};
use crate::provisioning::state::{Cause, Shared};
use crate::provisioning::timer::Timer;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_MESSAGE_BYTES: usize = 64 * 1024;
const MAX_EVENT_ID_LEN: usize = 64;
const LAST_EVENT_ID: &str = "last_event_id";

#[derive(Deserialize)]
struct EventKind {
    r#type: EventType,
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

type Socket = WebSocketStream<Box<dyn Io>>;

#[derive(Debug, Clone, Copy)]
pub(crate) struct StreamSettings {
    pub(crate) idle_timeout: Duration,
    pub(crate) stable_after: Duration,
    pub(crate) retry_min: Duration,
    pub(crate) retry_max: Duration,
}

enum Handshake {
    Unauthorized,
    Busy(Option<Duration>),
    Failed,
}

enum Round {
    Revoked(Cause),
    Reconnect,
    Retry {
        after: Option<Duration>,
        stable: bool,
    },
}

impl Round {
    fn retry() -> Round {
        Round::Retry {
            after: None,
            stable: false,
        }
    }
}

pub(crate) struct Listener {
    session: Session,
    url: Url,
    tls: Arc<rustls::ClientConfig>,
    hail_client: HeaderValue,
    timer: Arc<dyn Timer>,
    settings: StreamSettings,
    shared: Arc<Shared>,
    last_id: Option<String>,
    rejections: Arc<Rejections>,
}

fn session_error(error: &AuthError) -> Round {
    match error {
        AuthError::SessionEnded | AuthError::SignedOut => Round::Revoked(Cause::SessionEnded),
        _ => Round::retry(),
    }
}

fn retry_after(response: &tungstenite::handshake::client::Response) -> Option<Duration> {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
}

impl Listener {
    pub(crate) fn new(
        session: Session,
        timer: Arc<dyn Timer>,
        settings: StreamSettings,
        shared: Arc<Shared>,
        rejections: Arc<Rejections>,
    ) -> Result<Listener, AuthError> {
        let http = session.client().http();
        let mut url =
            session.issuer().url().join(EVENTS_PATH).map_err(|_| {
                AuthError::InvalidDiscovery("the issuer cannot carry API paths".into())
            })?;
        http.check(&url)?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).map_err(|()| {
            AuthError::InvalidDiscovery("the issuer cannot carry API paths".into())
        })?;
        Ok(Listener {
            url,
            tls: http.tls(),
            hail_client: http.hail_client().clone(),
            session,
            timer,
            settings,
            shared,
            last_id: None,
            rejections,
        })
    }

    pub(crate) async fn run(mut self) {
        let mut backoff = Backoff::new(self.settings.retry_min, self.settings.retry_max);
        let mut network = self.shared.network.subscribe();
        loop {
            network.borrow_and_update();
            let round = tokio::select! {
                biased;
                Ok(()) = network.changed() => Round::Reconnect,
                round = self.round() => round,
            };
            self.shared.set_connected(false);
            match round {
                Round::Revoked(cause) => {
                    self.shared.revoke(cause);
                    return;
                }
                Round::Reconnect => backoff.reset(),
                Round::Retry { after, stable } => {
                    if stable {
                        backoff.reset();
                    }
                    let asked = after.unwrap_or_default().min(self.settings.retry_max);
                    let delay = backoff.next_delay().max(asked);
                    let pause = self.timer.sleep_until(self.timer.now() + delay);
                    tokio::select! {
                        biased;
                        Ok(()) = network.changed() => backoff.reset(),
                        () = pause => {}
                    }
                }
            }
        }
    }

    async fn round(&mut self) -> Round {
        let token = match self.session.access_token().await {
            Ok(token) => token,
            Err(error) => return session_error(&error),
        };
        let socket = match self.connect(&token).await {
            Ok(socket) => socket,
            Err(Handshake::Unauthorized) => {
                if !self.rejections.may_refresh() {
                    self.rejections.rejected(Channel::Stream);
                    return Round::retry();
                }
                return match self.session.refresh_after_rejection(&token).await {
                    Ok(_) => {
                        self.rejections.rejected(Channel::Stream);
                        Round::retry()
                    }
                    Err(error) => session_error(&error),
                };
            }
            Err(Handshake::Busy(after)) => {
                return Round::Retry {
                    after,
                    stable: false,
                };
            }
            Err(Handshake::Failed) => return Round::retry(),
        };
        self.rejections.accepted(Channel::Stream);
        self.shared.set_connected(true);
        if self.last_id.is_none() {
            self.shared.changed.notify_one();
        }
        self.read(socket, &token).await
    }

    async fn read(&mut self, mut socket: Socket, token: &Secret) -> Round {
        let opened = self.timer.now();
        let mut heard = opened;
        loop {
            let idle = self.timer.sleep_until(heard + self.settings.idle_timeout);
            let frame = tokio::select! {
                biased;
                frame = socket.next() => frame,
                () = idle => return self.closed(opened),
            };
            heard = self.timer.now();
            match frame {
                None | Some(Err(_)) => return self.closed(opened),
                Some(Ok(Message::Text(text))) => {
                    if let Some(cause) = self.event(text.as_str()) {
                        return Round::Revoked(cause);
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    return match frame.map(|frame| u16::from(frame.code)) {
                        Some(CLOSE_SESSION_REVOKED) => Round::Revoked(Cause::SessionRevoked),
                        Some(CLOSE_ACCESS_TOKEN_EXPIRED) => {
                            match self.session.refresh_after_rejection(token).await {
                                Ok(_) => self.closed(opened),
                                Err(error) => match session_error(&error) {
                                    Round::Revoked(cause) => Round::Revoked(cause),
                                    Round::Reconnect | Round::Retry { .. } => self.closed(opened),
                                },
                            }
                        }
                        _ => self.closed(opened),
                    };
                }
                Some(Ok(_)) => {}
            }
        }
    }

    fn closed(&self, opened: std::time::Instant) -> Round {
        Round::Retry {
            after: None,
            stable: self.timer.now().saturating_duration_since(opened)
                >= self.settings.stable_after,
        }
    }

    fn event(&mut self, text: &str) -> Option<Cause> {
        let kind: EventKind = serde_json::from_str(text).ok()?;
        match kind.r#type {
            EventType::DeviceRevoked => return Some(Cause::DeviceRevoked),
            EventType::SessionRevoked => return Some(Cause::SessionRevoked),
            _ => {}
        }
        let envelope: EventEnvelope = serde_json::from_str(text).ok()?;
        if envelope.id.is_empty() || envelope.id.len() > MAX_EVENT_ID_LEN {
            return None;
        }
        self.last_id = Some(envelope.id);
        if matches!(
            envelope.r#type,
            EventType::ProfileChanged | EventType::Resync
        ) {
            self.shared.changed.notify_one();
        }
        None
    }

    async fn connect(&self, token: &Secret) -> Result<Socket, Handshake> {
        let mut url = self.url.clone();
        if let Some(id) = &self.last_id {
            url.query_pairs_mut().append_pair(LAST_EVENT_ID, id);
        }
        let io = timeout(CONNECT_TIMEOUT, self.open(&url))
            .await
            .map_err(|_| Handshake::Failed)??;
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| Handshake::Failed)?;
        let headers = request.headers_mut();
        headers.insert(AUTHORIZATION, bearer(token).map_err(|_| Handshake::Failed)?);
        headers.insert(HEADER_NAME, self.hail_client.clone());
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let handshake = client_async_with_config(request, io, Some(config));
        match timeout(HANDSHAKE_TIMEOUT, handshake).await {
            Ok(Ok((socket, _))) => Ok(socket),
            Ok(Err(tungstenite::Error::Http(response))) => Err(match response.status().as_u16() {
                401 => Handshake::Unauthorized,
                429 | 503 => Handshake::Busy(retry_after(&response)),
                _ => Handshake::Failed,
            }),
            Ok(Err(_)) | Err(_) => Err(Handshake::Failed),
        }
    }

    async fn open(&self, url: &Url) -> Result<Box<dyn Io>, Handshake> {
        let port = url.port_or_known_default().ok_or(Handshake::Failed)?;
        let (tcp, name) = match url.host() {
            Some(Host::Domain(domain)) => (
                TcpStream::connect((domain, port)).await,
                ServerName::try_from(domain.to_owned()).map_err(|_| Handshake::Failed)?,
            ),
            Some(Host::Ipv4(address)) => (
                TcpStream::connect((address, port)).await,
                ServerName::IpAddress(IpAddr::V4(address).into()),
            ),
            Some(Host::Ipv6(address)) => (
                TcpStream::connect((address, port)).await,
                ServerName::IpAddress(IpAddr::V6(address).into()),
            ),
            None => return Err(Handshake::Failed),
        };
        let tcp = tcp.map_err(|_| Handshake::Failed)?;
        if url.scheme() != "wss" {
            return Ok(Box::new(tcp));
        }
        let tls = TlsConnector::from(Arc::clone(&self.tls))
            .connect(name, tcp)
            .await
            .map_err(|_| Handshake::Failed)?;
        Ok(Box::new(tls))
    }
}
