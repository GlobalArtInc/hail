#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use futures_util::{SinkExt, StreamExt};
use hail_proto::events::{EventEnvelope, EventType};
use hail_server::api::CredentialsApi;
use hail_server::config::CredentialsConfig;
use hail_server::events::{EventSettings, Events, Listener};
use hail_server::http;
use hail_server::oauth::OAuthState;
use hail_server::serve::Servers;
use hail_server::store::{OrgScope, events};
use hail_server::tokens::{Clock, SystemClock, TokenService};
use serde_json::Value;
use sqlx::PgPool;
use tokio::net::{TcpSocket, TcpStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Error;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderName, HeaderValue};
use tokio_tungstenite::tungstenite::protocol::Message;
use uuid::Uuid;

use crate::common::secrets::{KEK_A, store};
use crate::tokens_support::{DESKTOP_CLIENT, Harness, app_state, limits, serve_router, settings};

pub const WAIT: Duration = Duration::from_secs(10);
pub const QUIET: Duration = Duration::from_millis(400);

pub fn quick() -> EventSettings {
    EventSettings {
        recheck_interval: Duration::from_millis(300),
        ..EventSettings::default()
    }
}

pub struct Replica {
    pub pool: PgPool,
    pub tokens: TokenService,
    pub events: Events,
    pub router: Router,
    pub address: SocketAddr,
    servers: Servers,
    listener: Option<Listener>,
}

impl Replica {
    pub async fn start(h: &Harness, settings: EventSettings) -> Replica {
        Replica::start_with(h, settings, Arc::new(SystemClock)).await
    }

    pub async fn start_with(
        h: &Harness,
        event_settings: EventSettings,
        clock: Arc<dyn Clock>,
    ) -> Replica {
        let pool = h.database.wide_pool(6).await;
        let secrets = Arc::new(store(&pool, KEK_A, &[]));
        let tokens = TokenService::new(pool.clone(), settings(), clock, secrets).unwrap();
        let events = Events::new(
            tokens.clone(),
            &crate::tokens_support::ISSUER.parse().unwrap(),
            event_settings,
        );
        let router = http::app_router_with_events(
            app_state(pool.clone()),
            OAuthState::new(tokens.clone(), limits(10_000, 100_000)),
            CredentialsApi::new(&CredentialsConfig::default()),
            events.clone(),
            true,
        );
        let before = listening(&pool).await;
        let listener = Listener::start(&events, &pool);
        let (address, servers) = serve_router(router.clone()).await;
        let deadline = tokio::time::Instant::now() + WAIT;
        while listening(&pool).await <= before {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the listener never started"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Replica {
            pool,
            tokens,
            events,
            router,
            address,
            servers,
            listener: Some(listener),
        }
    }

    pub async fn connect(&self, access: &str, query: &str) -> Client {
        connect(self.address, access, query, &[], None)
            .await
            .unwrap_or_else(|(status, body)| panic!("refused with {status}: {body}"))
    }

    pub async fn stop(mut self) {
        self.servers.shut_down(Duration::from_secs(5)).await;
        self.events.shut_down(Duration::from_secs(5)).await;
        if let Some(listener) = self.listener.take() {
            listener.stop().await;
        }
        drop(self.router);
        drop(self.tokens);
        self.pool.close().await;
    }
}

async fn listening(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "select count(*) from pg_stat_activity \
         where datname = current_database() and query ilike 'listen %'",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

pub type Client = WebSocketStream<TcpStream>;

#[derive(Debug, PartialEq)]
pub enum Frame {
    Event(EventEnvelope),
    Close(Option<u16>),
    Ping,
    Ended,
}

pub async fn connect(
    address: SocketAddr,
    access: &str,
    query: &str,
    headers: &[(&str, &str)],
    receive_buffer: Option<u32>,
) -> Result<Client, (u16, String)> {
    let mut request = format!("ws://{address}/api/v1/events{query}")
        .into_client_request()
        .unwrap();
    let fields = request.headers_mut();
    if !access.is_empty() {
        fields.insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {access}")).unwrap(),
        );
    }
    fields.insert("hail-client", HeaderValue::from_static(DESKTOP_CLIENT));
    for (name, value) in headers {
        fields.insert(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    let socket = TcpSocket::new_v4().unwrap();
    if let Some(size) = receive_buffer {
        socket.set_recv_buffer_size(size).unwrap();
    }
    let stream = socket.connect(address).await.unwrap();
    match tokio_tungstenite::client_async(request, stream).await {
        Ok((client, _)) => Ok(client),
        Err(Error::Http(response)) => {
            let body = response
                .body()
                .as_ref()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                .unwrap_or_default();
            Err((response.status().as_u16(), body))
        }
        Err(error) => panic!("handshake failed: {error}"),
    }
}

pub async fn next_frame(client: &mut Client, within: Duration) -> Option<Frame> {
    let received = tokio::time::timeout(within, client.next()).await.ok()?;
    Some(match received {
        Some(Ok(Message::Text(text))) => Frame::Event(serde_json::from_str(&text).unwrap()),
        Some(Ok(Message::Close(frame))) => Frame::Close(frame.map(|frame| frame.code.into())),
        Some(Ok(Message::Ping(_))) => Frame::Ping,
        Some(Ok(other)) => panic!("unexpected frame {other:?}"),
        Some(Err(_)) | None => Frame::Ended,
    })
}

pub async fn next_event(client: &mut Client) -> EventEnvelope {
    loop {
        match next_frame(client, WAIT).await {
            Some(Frame::Event(event)) => return event,
            Some(Frame::Ping) => {}
            other => panic!("expected an event, got {other:?}"),
        }
    }
}

pub async fn close_code(client: &mut Client) -> Option<u16> {
    loop {
        match next_frame(client, WAIT).await {
            Some(Frame::Close(code)) => return code,
            Some(Frame::Ping) => {}
            other => panic!("expected a close frame, got {other:?}"),
        }
    }
}

pub async fn silent(client: &mut Client) -> bool {
    silent_for(client, QUIET).await
}

pub async fn silent_for(client: &mut Client, period: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + period;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return true;
        }
        match next_frame(client, left).await {
            None => return true,
            Some(Frame::Ping) => {}
            Some(_) => return false,
        }
    }
}

pub async fn send_text(client: &mut Client, text: String) {
    client.send(Message::text(text)).await.unwrap();
}

pub fn kinds(events: &[EventEnvelope]) -> Vec<String> {
    events
        .iter()
        .map(|event| event.r#type.as_str().to_owned())
        .collect()
}

pub async fn publish(pool: &PgPool, scope: &OrgScope, kind: EventType, users: &[Uuid]) {
    let mut connection = pool.acquire().await.unwrap();
    events::users_changed(&mut connection, scope, kind, users)
        .await
        .unwrap();
}

pub async fn publish_data(pool: &PgPool, scope: &OrgScope, user_id: Uuid, data: &Value, n: usize) {
    let mut tx = pool.begin().await.unwrap();
    for _ in 0..n {
        let event = events::NewEvent {
            user_id,
            kind: EventType::DirectoryChanged,
            session_id: None,
            device_id: None,
            data: Some(data),
        };
        events::append(&mut tx, scope, &event).await.unwrap();
    }
    tx.commit().await.unwrap();
}

pub async fn session_of(pool: &PgPool, device_id: &str) -> Uuid {
    sqlx::query_scalar("select id from session where device_id = $1 and revoked_at is null")
        .bind(Uuid::parse_str(device_id).unwrap())
        .fetch_one(pool)
        .await
        .unwrap()
}

pub fn refused_with(result: Result<Client, (u16, String)>, status: u16, code: &str) {
    match result {
        Ok(_) => panic!("the stream opened, expected {status} {code}"),
        Err((found, body)) => {
            assert_eq!(found, status, "{body}");
            let problem: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            assert_eq!(problem["code"], code, "{body}");
        }
    }
}

pub async fn wait_for_open(events: &Events, open: usize) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while events.open_connections() != open {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{} streams open instead of {open}",
            events.open_connections()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
