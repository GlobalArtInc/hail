use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use sqlx::{Connection, PgPool};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinError, JoinSet};
use tower::ServiceExt;

use crate::config::Config;
use crate::db;
use crate::http::{self, AppState, Readiness};
use crate::metrics::Metrics;

const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_CLOSE_GRACE: Duration = Duration::from_secs(1);
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(100);

#[derive(Debug, thiserror::Error)]
#[error("shutdown forced by a second signal")]
pub struct ForcedShutdown;

enum Stop {
    Signal,
    Failed(anyhow::Error),
}

pub async fn migrate(config: &Config) -> Result<()> {
    let mut signals = Signals::install().context("cannot install signal handlers")?;
    tokio::select! {
        result = run_migrations(config) => {
            result?;
            tracing::info!("migrations are up to date");
            Ok(())
        }
        () = signals.recv() => {
            Err(anyhow::anyhow!("interrupted by a signal before migrations finished"))
        }
    }
}

async fn run_migrations(config: &Config) -> Result<()> {
    tracing::info!(
        database = %db::describe_target(&config.database)?,
        "connecting to the database"
    );
    let mut connection = db::connect(&config.database).await?;
    let result = db::migrate(&mut connection, &db::migrator()).await;
    if let Err(error) = connection.close().await {
        tracing::warn!(%error, "cannot close the migration connection cleanly");
    }
    result
}

pub async fn serve(config: &Config) -> Result<()> {
    let mut signals = Signals::install().context("cannot install signal handlers")?;
    let pool = db::pool(&config.database)?;
    let readiness = Arc::new(Readiness::new());
    let state = AppState {
        pool: pool.clone(),
        metrics: Arc::new(Metrics::new().context("cannot create metrics registry")?),
        readiness: readiness.clone(),
    };

    let (stop_tx, stop_rx) = watch::channel(false);
    let mut servers = JoinSet::new();
    let main_listener = bind("server.listen", config.server.listen).await?;
    let main_router = http::main_router(state.clone(), config.server.metrics_listen.is_none());
    servers.spawn(accept_loop(main_listener, main_router, stop_rx.clone()));
    if let Some(addr) = config.server.metrics_listen {
        let listener = bind("server.metrics_listen", addr).await?;
        servers.spawn(accept_loop(listener, http::metrics_router(state), stop_rx));
    }

    let startup = tokio::select! {
        result = run_migrations(config) => result.err().map(Stop::Failed),
        () = signals.recv() => {
            tracing::info!("shutdown requested during startup");
            Some(Stop::Signal)
        }
        Some(joined) = servers.join_next() => Some(Stop::Failed(server_exit_error(joined))),
    };
    let (stop, drain) = match startup {
        Some(stop) => (stop, Duration::ZERO),
        None => {
            readiness.set_serving();
            tracing::info!("migrations are up to date, serving");
            let stop = tokio::select! {
                () = signals.recv() => Stop::Signal,
                Some(joined) = servers.join_next() => Stop::Failed(server_exit_error(joined)),
            };
            let drain = match stop {
                Stop::Signal => config.server.drain,
                Stop::Failed(_) => Duration::ZERO,
            };
            (stop, drain)
        }
    };

    let shutdown = Shutdown {
        readiness: &readiness,
        stop: &stop_tx,
        pool: &pool,
        drain,
        timeout: config.server.shutdown_timeout,
    };
    if let Err(forced) = shutdown.run(&mut signals, &mut servers).await {
        tracing::warn!("second signal received, exiting immediately");
        servers.abort_all();
        return Err(forced.into());
    }
    match stop {
        Stop::Signal => Ok(()),
        Stop::Failed(error) => Err(error),
    }
}

struct Shutdown<'a> {
    readiness: &'a Readiness,
    stop: &'a watch::Sender<bool>,
    pool: &'a PgPool,
    drain: Duration,
    timeout: Duration,
}

impl Shutdown<'_> {
    async fn run(
        self,
        signals: &mut Signals,
        servers: &mut JoinSet<()>,
    ) -> Result<(), ForcedShutdown> {
        self.readiness.set_draining();
        if !self.drain.is_zero() {
            tracing::info!(
                drain_secs = self.drain.as_secs(),
                "shutdown requested, reporting not ready before closing listeners"
            );
            tokio::select! {
                () = tokio::time::sleep(self.drain) => {}
                () = signals.recv() => return Err(ForcedShutdown),
            }
        }
        tracing::info!(
            timeout_secs = self.timeout.as_secs(),
            "closing listeners and waiting for open requests"
        );
        self.stop.send_replace(true);
        let drained = async {
            while let Some(joined) = servers.join_next().await {
                if let Err(error) = joined {
                    tracing::error!(%error, "server task failed during shutdown");
                }
            }
        };
        let finished = tokio::select! {
            finished = tokio::time::timeout(self.timeout, drained) => finished.is_ok(),
            () = signals.recv() => return Err(ForcedShutdown),
        };
        if !finished {
            tracing::warn!("shutdown timeout reached, dropping remaining connections");
            servers.abort_all();
            while servers.join_next().await.is_some() {}
        }
        tokio::select! {
            () = self.pool.close() => {}
            () = signals.recv() => return Err(ForcedShutdown),
        }
        tracing::info!("stopped");
        Ok(())
    }
}

fn server_exit_error(joined: Result<(), JoinError>) -> anyhow::Error {
    match joined {
        Ok(()) => anyhow::anyhow!("server stopped unexpectedly"),
        Err(error) => anyhow::Error::from(error).context("server task failed"),
    }
}

async fn bind(key: &str, addr: SocketAddr) -> Result<TcpListener> {
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot listen on {addr} ({key})"))?;
    tracing::info!(address = %listener.local_addr()?, "listening");
    Ok(listener)
}

fn connection_builder() -> http1::Builder {
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT)
        .keep_alive(true);
    builder
}

fn is_connection_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionRefused
    )
}

fn report_connection(joined: Result<(), JoinError>) {
    if let Err(error) = joined {
        tracing::error!(%error, "connection task failed");
    }
}

async fn accept_loop(listener: TcpListener, router: Router, mut stop: watch::Receiver<bool>) {
    let builder = connection_builder();
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            () = stop_requested(&mut stop) => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    connections.spawn(serve_connection(
                        builder.clone(),
                        stream,
                        router.clone(),
                        stop.clone(),
                    ));
                }
                Err(error) if is_connection_error(&error) => {
                    tracing::debug!(%error, "connection failed before accept");
                }
                Err(error) => {
                    tracing::warn!(%error, "cannot accept a connection");
                    tokio::time::sleep(ACCEPT_ERROR_BACKOFF).await;
                }
            },
            Some(joined) = connections.join_next() => report_connection(joined),
        }
    }
    drop(listener);
    while let Some(joined) = connections.join_next().await {
        report_connection(joined);
    }
}

struct InFlight(Arc<watch::Sender<usize>>);

impl InFlight {
    fn enter(counter: &Arc<watch::Sender<usize>>) -> InFlight {
        counter.send_modify(|count| *count += 1);
        InFlight(counter.clone())
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count -= 1);
    }
}

async fn stop_requested(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|stopped| *stopped).await.is_err() {
        tracing::debug!("stop channel closed, stopping");
    }
}

async fn idle_for_grace(idle: &mut watch::Receiver<usize>) {
    if idle.wait_for(|count| *count == 0).await.is_ok() {
        tokio::time::sleep(IDLE_CLOSE_GRACE).await;
    }
}

async fn serve_connection(
    builder: http1::Builder,
    stream: TcpStream,
    router: Router,
    mut stop: watch::Receiver<bool>,
) {
    let counter = Arc::new(watch::Sender::new(0_usize));
    let mut idle = counter.subscribe();
    let service = hyper::service::service_fn(move |request: hyper::Request<Incoming>| {
        let guard = InFlight::enter(&counter);
        let response = router.clone().oneshot(request);
        async move {
            let response = response.await;
            drop(guard);
            response
        }
    });
    let connection = builder.serve_connection(TokioIo::new(stream), service);
    tokio::pin!(connection);
    let result = tokio::select! {
        result = connection.as_mut() => Some(result),
        () = stop_requested(&mut stop) => {
            connection.as_mut().graceful_shutdown();
            loop {
                tokio::select! {
                    result = connection.as_mut() => break Some(result),
                    () = idle_for_grace(&mut idle) => {
                        if *idle.borrow() == 0 {
                            break None;
                        }
                    }
                }
            }
        }
    };
    match result {
        Some(Ok(())) => {}
        Some(Err(error)) => tracing::debug!(%error, "connection closed with an error"),
        None => tracing::debug!("closing a connection without a request in flight"),
    }
}

#[cfg(unix)]
struct Signals {
    terminate: tokio::signal::unix::Signal,
    interrupt: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Signals {
    fn install() -> std::io::Result<Signals> {
        use tokio::signal::unix::{SignalKind, signal};

        Ok(Signals {
            terminate: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
        })
    }

    async fn recv(&mut self) {
        tokio::select! {
            Some(()) = self.terminate.recv() => {}
            Some(()) = self.interrupt.recv() => {}
            else => std::future::pending().await,
        }
    }
}

#[cfg(not(unix))]
struct Signals;

#[cfg(not(unix))]
impl Signals {
    fn install() -> std::io::Result<Signals> {
        Ok(Signals)
    }

    async fn recv(&mut self) {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "cannot listen for ctrl-c");
            std::future::pending::<()>().await;
        }
    }
}
