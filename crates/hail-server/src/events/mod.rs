mod connect;
mod hub;
mod listener;
mod resume;
mod socket;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::middleware;
use axum::response::Response;
use axum::routing::get;
use hail_proto::discovery::Issuer;
use sqlx::PgPool;
use url::Url;
use uuid::Uuid;

use crate::auth;
use crate::store::{OrgScope, StoreError, events, sessions};
use crate::tokens::TokenService;

pub use hub::{Limits, Refusal};
pub use listener::{CHANNEL, Listener};

pub const EVENTS_PATH: &str = "/api/v1/events";
pub const RETENTION: time::Duration = time::Duration::hours(24);
pub const CLEANUP_INTERVAL: Duration = Duration::from_secs(600);
const CLEANUP_LOCK: i64 = 0x6861_696c_5f65_7621;
const NO_STORE: &str = "no-store";

#[derive(Debug, Clone)]
pub struct EventSettings {
    pub limits: Limits,
    pub ping_interval: Duration,
    pub idle_timeout: Duration,
    pub send_timeout: Duration,
    pub recheck_interval: Duration,
    pub store_timeout: Duration,
    pub page_size: i64,
    pub max_message_bytes: usize,
    pub max_write_buffer_bytes: usize,
}

impl Default for EventSettings {
    fn default() -> EventSettings {
        EventSettings {
            limits: Limits {
                per_session: 2,
                per_user: 10,
                total: 10_000,
            },
            ping_interval: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(70),
            send_timeout: Duration::from_secs(10),
            recheck_interval: Duration::from_secs(30),
            store_timeout: Duration::from_secs(5),
            page_size: 64,
            max_message_bytes: 4096,
            max_write_buffer_bytes: 64 * 1024,
        }
    }
}

struct Inner {
    tokens: TokenService,
    origin: Option<String>,
    settings: EventSettings,
    hub: Arc<hub::Hub>,
}

#[derive(Clone)]
pub struct Events {
    inner: Arc<Inner>,
}

impl Events {
    pub fn new(tokens: TokenService, issuer: &Issuer, settings: EventSettings) -> Events {
        let origin = Url::parse(issuer.as_str())
            .ok()
            .map(|url| url.origin().ascii_serialization());
        let hub = Arc::new(hub::Hub::new(settings.limits));
        Events {
            inner: Arc::new(Inner {
                tokens,
                origin,
                settings,
                hub,
            }),
        }
    }

    pub fn settings(&self) -> &EventSettings {
        &self.inner.settings
    }

    fn tokens(&self) -> &TokenService {
        &self.inner.tokens
    }

    fn pool(&self) -> &PgPool {
        self.inner.tokens.pool()
    }

    fn hub(&self) -> &Arc<hub::Hub> {
        &self.inner.hub
    }

    pub fn open_connections(&self) -> usize {
        self.inner.hub.open()
    }

    fn wake(&self, user_id: Uuid) {
        self.inner.hub.wake(user_id);
    }

    fn wake_all(&self) {
        self.inner.hub.wake_all();
    }

    pub async fn shut_down(&self, timeout: Duration) -> bool {
        let closed = self.inner.hub.close(timeout).await;
        if !closed {
            tracing::warn!(
                open = self.open_connections(),
                "event streams did not close before the shutdown timeout"
            );
        }
        closed
    }

    fn foreign_origin(&self, headers: &HeaderMap) -> bool {
        let mut values = headers.get_all(header::ORIGIN).iter();
        let Some(origin) = values.next() else {
            return false;
        };
        values.next().is_some()
            || self
                .inner
                .origin
                .as_ref()
                .is_none_or(|own| own.as_bytes() != origin.as_bytes())
    }

    async fn still_live(&self, scope: &OrgScope, session_id: Uuid) -> Result<bool, StoreError> {
        let Some(found) = sessions::authorization(self.pool(), scope, session_id).await? else {
            return Ok(false);
        };
        let device_live = found.session.device_id.is_none() || found.device_active == Some(true);
        Ok(found.session.is_live(self.tokens().now()) && found.user_active && device_live)
    }

    pub async fn clean_up(&self) -> Result<u64, StoreError> {
        let scope = match self.tokens().scope().await {
            Ok(scope) => scope,
            Err(StoreError::NoOrganisation) => return Ok(0),
            Err(error) => return Err(error),
        };
        let mut tx = self.pool().begin().await?;
        let locked: bool = sqlx::query_scalar("select pg_try_advisory_xact_lock($1)")
            .bind(CLEANUP_LOCK)
            .fetch_one(&mut *tx)
            .await?;
        if !locked {
            tx.rollback().await?;
            return Ok(0);
        }
        let deleted = events::delete_older_than(&mut *tx, &scope, RETENTION).await?;
        tx.commit().await?;
        Ok(deleted)
    }
}

async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(NO_STORE));
    response
}

pub fn router<S>(tokens: TokenService, events: Events) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route(EVENTS_PATH, get(connect::connect))
        .route_layer(middleware::from_fn_with_state(tokens, auth::require))
        .layer(middleware::map_response(no_store))
        .with_state(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_bound_what_a_stream_holds_and_match_the_documented_timings() {
        let settings = EventSettings::default();
        assert_eq!(settings.page_size, 64);
        assert_eq!(settings.max_write_buffer_bytes, 64 * 1024);
        assert_eq!(settings.max_message_bytes, 4096);
        assert_eq!(
            settings.limits,
            Limits {
                per_session: 2,
                per_user: 10,
                total: 10_000,
            }
        );
        let timings = [
            settings.ping_interval,
            settings.idle_timeout,
            settings.send_timeout,
            settings.recheck_interval,
            settings.store_timeout,
        ];
        assert_eq!(timings.map(|timing| timing.as_secs()), [30, 70, 10, 30, 5]);
    }
}
