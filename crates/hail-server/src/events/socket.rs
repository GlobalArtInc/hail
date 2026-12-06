use std::convert::Infallible;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, close_code};
use hail_proto::events::{
    CLOSE_ACCESS_TOKEN_EXPIRED, CLOSE_SESSION_REVOKED, EventEnvelope, EventType,
};
use hail_proto::timestamp::Timestamp;
use serde_json::json;
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior, interval_at};

use super::Events;
use super::hub::Subscription;
use super::resume::{Resync, Start};
use crate::store::OrgScope;
use crate::store::events::{self as journal, Reader, StoredEvent};

const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Close(u16, &'static str),
    Closed,
    Gone(&'static str),
}

pub(super) struct Connection {
    pub events: Events,
    pub subscription: Subscription,
    pub scope: OrgScope,
    pub reader: Reader,
    pub start: Start,
    pub expires: Instant,
}

fn receive_failure(error: axum::Error) -> End {
    let inner = error.into_inner();
    match inner.downcast_ref::<tungstenite::Error>() {
        Some(tungstenite::Error::Capacity(_)) => End::Close(close_code::SIZE, "message too large"),
        Some(tungstenite::Error::Protocol(_)) => End::Close(close_code::PROTOCOL, "protocol error"),
        Some(tungstenite::Error::Utf8(_)) => End::Close(close_code::INVALID, "invalid text"),
        _ => End::Gone("the connection failed"),
    }
}

async fn closed(closing: &mut watch::Receiver<bool>) {
    if closing.wait_for(|closing| *closing).await.is_err() {
        std::future::pending::<()>().await;
    }
}

impl Connection {
    pub async fn run(mut self, mut socket: WebSocket) {
        let end = match self.serve(&mut socket).await {
            Ok(never) => match never {},
            Err(end) => end,
        };
        match end {
            End::Close(code, reason) => {
                tracing::debug!(code, reason, "closing an event stream");
                let frame = CloseFrame {
                    code,
                    reason: Utf8Bytes::from_static(reason),
                };
                let sent =
                    tokio::time::timeout(CLOSE_TIMEOUT, socket.send(Message::Close(Some(frame))))
                        .await;
                if matches!(sent, Ok(Ok(()))) {
                    drain(&mut socket).await;
                }
            }
            End::Closed => drain(&mut socket).await,
            End::Gone(reason) => tracing::debug!(reason, "dropping an event stream"),
        }
    }

    async fn serve(&mut self, socket: &mut WebSocket) -> Result<Infallible, End> {
        let settings = self.events.settings().clone();
        let mut closing = self.events.hub().closing();
        if *closing.borrow() {
            return Err(End::Close(close_code::AWAY, "server shutting down"));
        }
        if let Some(resync) = self.start.resync {
            self.send_resync(socket, resync).await?;
        }
        self.deliver(socket).await?;
        let wake = self.subscription.wake();
        let now = Instant::now();
        let mut ping = interval_at(now + settings.ping_interval, settings.ping_interval);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut recheck = interval_at(now + settings.recheck_interval, settings.recheck_interval);
        recheck.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut heard = now;
        loop {
            tokio::select! {
                biased;
                () = closed(&mut closing) => {
                    return Err(End::Close(close_code::AWAY, "server shutting down"));
                }
                () = tokio::time::sleep_until(self.expires) => {
                    return Err(End::Close(CLOSE_ACCESS_TOKEN_EXPIRED, "access token expired"));
                }
                () = wake.notified() => self.deliver(socket).await?,
                _ = recheck.tick() => {
                    let live = self.recheck().await?;
                    self.deliver(socket).await?;
                    if !live {
                        return Err(End::Close(CLOSE_SESSION_REVOKED, "session revoked"));
                    }
                }
                received = socket.recv() => match received {
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => heard = Instant::now(),
                    Some(Ok(Message::Close(_))) | None => return Err(End::Closed),
                    Some(Ok(Message::Text(_) | Message::Binary(_))) => {
                        return Err(End::Close(close_code::UNSUPPORTED, "the event stream accepts no messages"));
                    }
                    Some(Err(error)) => return Err(receive_failure(error)),
                },
                () = tokio::time::sleep_until(heard + settings.idle_timeout) => {
                    return Err(End::Close(close_code::AWAY, "idle timeout"));
                }
                _ = ping.tick() => self.send(socket, Message::Ping(Default::default())).await?,
            }
        }
    }

    async fn send(&self, socket: &mut WebSocket, message: Message) -> Result<(), End> {
        let timeout = self.events.settings().send_timeout;
        match tokio::time::timeout(timeout, socket.send(message)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => Err(End::Gone("the connection failed")),
            Err(_) => {
                tracing::info!(
                    user_id = %self.reader.user_id,
                    session_id = %self.reader.session_id,
                    "dropping an event stream that does not keep up"
                );
                Err(End::Close(close_code::POLICY, "too slow"))
            }
        }
    }

    async fn send_envelope(
        &self,
        socket: &mut WebSocket,
        envelope: &EventEnvelope,
    ) -> Result<(), End> {
        let text = serde_json::to_string(envelope).map_err(|error| {
            tracing::error!(%error, "cannot encode an event");
            End::Close(close_code::ERROR, "events unavailable")
        })?;
        self.send(socket, Message::text(text)).await
    }

    async fn send_resync(&self, socket: &mut WebSocket, resync: Resync) -> Result<(), End> {
        let envelope = EventEnvelope {
            id: self.start.cursor.to_string(),
            r#type: EventType::Resync,
            time: Timestamp::new(self.events.tokens().now()),
            data: Some(json!({ "reason": resync.reason() })),
        };
        self.send_envelope(socket, &envelope).await
    }

    async fn page(&self, cursor: i64) -> Result<Vec<StoredEvent>, End> {
        let settings = self.events.settings();
        let fetched = tokio::time::timeout(
            settings.store_timeout,
            journal::after(
                self.events.pool(),
                &self.scope,
                &self.reader,
                cursor,
                settings.page_size,
            ),
        )
        .await;
        match fetched {
            Ok(Ok(page)) => Ok(page),
            Ok(Err(error)) => {
                tracing::warn!(%error, "cannot read events for a stream");
                Err(End::Close(close_code::ERROR, "events unavailable"))
            }
            Err(_) => {
                tracing::warn!("reading events for a stream timed out");
                Err(End::Close(close_code::ERROR, "events unavailable"))
            }
        }
    }

    async fn deliver(&mut self, socket: &mut WebSocket) -> Result<(), End> {
        let page_size = usize::try_from(self.events.settings().page_size).unwrap_or(usize::MAX);
        loop {
            let page = self.page(self.start.cursor).await?;
            let full = page.len() >= page_size;
            for event in page {
                let revoked = event.kind == EventType::SessionRevoked;
                let id = event.id;
                let envelope = EventEnvelope {
                    id: id.to_string(),
                    r#type: event.kind,
                    time: Timestamp::new(event.created_at),
                    data: event.data,
                };
                self.send_envelope(socket, &envelope).await?;
                self.start.cursor = id;
                if revoked {
                    return Err(End::Close(CLOSE_SESSION_REVOKED, "session revoked"));
                }
            }
            if !full || *self.events.hub().closing().borrow() {
                return Ok(());
            }
        }
    }

    async fn recheck(&self) -> Result<bool, End> {
        let checked = tokio::time::timeout(
            self.events.settings().store_timeout,
            self.events.still_live(&self.scope, self.reader.session_id),
        )
        .await;
        match checked {
            Ok(Ok(live)) => Ok(live),
            Ok(Err(error)) => {
                tracing::warn!(%error, "cannot check the session of an event stream");
                Err(End::Close(close_code::ERROR, "events unavailable"))
            }
            Err(_) => {
                tracing::warn!("checking the session of an event stream timed out");
                Err(End::Close(close_code::ERROR, "events unavailable"))
            }
        }
    }
}

async fn drain(socket: &mut WebSocket) {
    let drained = tokio::time::timeout(CLOSE_TIMEOUT, async {
        while let Some(Ok(_)) = socket.recv().await {}
    })
    .await;
    if drained.is_err() {
        tracing::debug!("the peer did not finish closing an event stream in time");
    }
}
