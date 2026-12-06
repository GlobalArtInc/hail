use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::{PgListener, PgPoolOptions};
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::Events;

pub const CHANNEL: &str = "hail_events";
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
const BACKOFF_START: Duration = Duration::from_millis(100);
const BACKOFF_MAX: Duration = Duration::from_secs(5);

pub struct Listener {
    task: JoinHandle<()>,
    pool: PgPool,
}

impl Listener {
    pub fn start(events: &Events, pool: &PgPool) -> Listener {
        let own = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(ACQUIRE_TIMEOUT)
            .connect_lazy_with((*pool.connect_options()).clone());
        Listener {
            task: tokio::spawn(listen(events.clone(), own.clone())),
            pool: own,
        }
    }

    pub async fn stop(self) {
        self.task.abort();
        if let Err(error) = self.task.await
            && !error.is_cancelled()
        {
            tracing::error!(%error, "the event listener failed");
        }
        self.pool.close().await;
    }
}

async fn subscribe(pool: &PgPool) -> Result<PgListener, sqlx::Error> {
    let mut listener = PgListener::connect_with(pool).await?;
    listener.eager_reconnect(false);
    listener.listen(CHANNEL).await?;
    Ok(listener)
}

fn deliver(events: &Events, payload: &str) {
    match Uuid::parse_str(payload) {
        Ok(user_id) => events.wake(user_id),
        Err(_) => tracing::warn!(
            channel = CHANNEL,
            "ignoring a notification that does not name a user"
        ),
    }
}

async fn listen(events: Events, pool: PgPool) {
    let mut backoff = BACKOFF_START;
    loop {
        match subscribe(&pool).await {
            Ok(mut listener) => {
                tracing::info!(
                    channel = CHANNEL,
                    "listening for events; rereading every stream"
                );
                events.wake_all();
                loop {
                    match listener.try_recv().await {
                        Ok(Some(notification)) => {
                            backoff = BACKOFF_START;
                            deliver(&events, notification.payload());
                        }
                        Ok(None) => {
                            tracing::warn!(
                                channel = CHANNEL,
                                "the event listener lost its connection"
                            );
                            break;
                        }
                        Err(sqlx::Error::PoolClosed) => return,
                        Err(error) => {
                            tracing::warn!(%error, channel = CHANNEL, "the event listener failed");
                            break;
                        }
                    }
                }
            }
            Err(sqlx::Error::PoolClosed) => return,
            Err(error) => {
                tracing::warn!(%error, channel = CHANNEL, "cannot listen for events");
            }
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}
