use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::config::Config;
use crate::db;
use crate::http::{self, AppState};
use crate::metrics::Metrics;

pub async fn migrate(config: &Config) -> Result<()> {
    let pool = db::connect(&config.database).await?;
    let result = db::migrate(&pool, &db::migrator()).await;
    pool.close().await;
    result?;
    tracing::info!("migrations are up to date");
    Ok(())
}

pub async fn serve(config: &Config) -> Result<()> {
    tracing::info!(
        database = %db::describe_target(&config.database)?,
        "connecting to the database"
    );
    let pool = db::connect(&config.database).await?;
    db::migrate(&pool, &db::migrator()).await?;
    tracing::info!("migrations are up to date");

    let metrics = Arc::new(Metrics::new().context("cannot create metrics registry")?);
    let state = AppState {
        pool: pool.clone(),
        metrics,
    };

    let main_listener = bind("server.listen", config.server.listen).await?;
    let main_router = http::main_router(state.clone(), config.server.metrics_listen.is_none());
    let metrics_listener = match config.server.metrics_listen {
        Some(addr) => Some(bind("server.metrics_listen", addr).await?),
        None => None,
    };

    let (stop_tx, stop_rx) = watch::channel(false);
    let mut servers = JoinSet::new();
    spawn_server(&mut servers, main_listener, main_router, stop_rx.clone());
    if let Some(listener) = metrics_listener {
        spawn_server(&mut servers, listener, http::metrics_router(state), stop_rx);
    }

    let mut failure = None;
    tokio::select! {
        signal = wait_for_signal() => {
            signal.context("cannot install signal handlers")?;
            tracing::info!(
                timeout_secs = config.server.shutdown_timeout.as_secs(),
                "shutdown requested, draining connections"
            );
        }
        Some(joined) = servers.join_next() => {
            failure = Some(exit_error(joined).unwrap_or_else(|| anyhow::anyhow!("server stopped unexpectedly")));
        }
    }
    stop_tx.send_replace(true);

    let drained = tokio::time::timeout(config.server.shutdown_timeout, async {
        while let Some(joined) = servers.join_next().await {
            if let Some(error) = exit_error(joined) {
                tracing::error!(%error, "server task failed during shutdown");
            }
        }
    })
    .await;
    if drained.is_err() {
        tracing::warn!("shutdown timeout reached, dropping remaining connections");
        servers.abort_all();
    }
    pool.close().await;
    tracing::info!("stopped");
    failure.map_or(Ok(()), Err)
}

fn exit_error(
    joined: Result<std::io::Result<()>, tokio::task::JoinError>,
) -> Option<anyhow::Error> {
    match joined {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(anyhow::Error::from(error).context("server failed")),
        Err(error) => Some(anyhow::Error::from(error).context("server task failed")),
    }
}

async fn bind(key: &str, addr: std::net::SocketAddr) -> Result<TcpListener> {
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot listen on {addr} ({key})"))?;
    tracing::info!(address = %listener.local_addr()?, "listening");
    Ok(listener)
}

fn spawn_server(
    servers: &mut JoinSet<std::io::Result<()>>,
    listener: TcpListener,
    router: Router,
    mut stop: watch::Receiver<bool>,
) {
    servers.spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = stop.wait_for(|stopped| *stopped).await;
            })
            .await
    });
}

#[cfg(unix)]
async fn wait_for_signal() -> std::io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tokio::select! {
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }
    Ok(())
}

#[cfg(not(unix))]
async fn wait_for_signal() -> std::io::Result<()> {
    tokio::signal::ctrl_c().await
}
