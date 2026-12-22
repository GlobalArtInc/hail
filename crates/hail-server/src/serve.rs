use std::cell::Cell;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::{Extension, Router};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use sqlx::{Connection, PgConnection, PgPool};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinError, JoinHandle, JoinSet};
use tokio::time::MissedTickBehavior;
use tower::ServiceExt;

use crate::admin::{self, SipChecks};
use crate::api::CredentialsApi;
use crate::avatar::gravatar::{self, GravatarResolver};
use crate::bootstrap::{self as setup, Mode};
use crate::config::{Config, OrganisationConfig};
use crate::db::{self, Migration};
use crate::discovery::{DevMode, DiscoveryState, PgMethodSource, PluginRegistry};
use crate::events::{self, EventSettings, Events, Listener};
use crate::http::{self, AppState, PeerAddr, Readiness};
use crate::metrics::Metrics;
use crate::oauth::{OAuthLimits, OAuthState};
use crate::passwords::PasswordHasher;
use crate::push;
use crate::secrets::{KekUsage, Keyring, PgSecretStore, SecretStore};
use crate::signin::{self, SigninService};
use crate::store::{self, auth_methods, organisations};
use crate::tokens::keys::KEY_SET_MAX_AGE;
use crate::tokens::{CLEANUP_INTERVAL, SystemClock, TokenService, TokenSettings};

const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(100);
const BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(10);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(2);
const KEY_MAINTENANCE_INTERVAL: Duration = KEY_SET_MAX_AGE;

#[derive(Debug, thiserror::Error)]
#[error("shutdown forced by a second signal")]
pub struct ForcedShutdown;

#[derive(Debug, Clone, Copy)]
pub struct ConnectionLimits {
    pub header_read_timeout: Duration,
    pub idle_close_grace: Duration,
    pub max_buf_size: usize,
}

impl Default for ConnectionLimits {
    fn default() -> ConnectionLimits {
        ConnectionLimits {
            header_read_timeout: Duration::from_secs(10),
            idle_close_grace: Duration::from_secs(1),
            max_buf_size: 16 * 1024,
        }
    }
}

enum Stop {
    Signal,
    Failed(anyhow::Error),
}

fn log_target(config: &Config) -> Result<()> {
    tracing::info!(
        database = %db::describe_target(&config.database)?,
        "connecting to the database"
    );
    Ok(())
}

pub async fn migrate(config: &Config) -> Result<()> {
    let mut signals = Signals::install().context("cannot install signal handlers")?;
    migrate_on(config, &mut signals).await
}

pub(crate) async fn migrate_on(config: &Config, signals: &mut Signals) -> Result<()> {
    log_target(config)?;
    match db::migrate_until(&config.database, &db::migrator(), signals.recv()).await? {
        Migration::Done => {
            tracing::info!("migrations are up to date");
            Ok(())
        }
        Migration::Interrupted => Err(anyhow::anyhow!(
            "interrupted by a signal before migrations finished"
        )),
    }
}

pub struct Routers {
    pub main: Router,
    pub metrics: Option<Router>,
    pub events: Events,
}

pub fn routers(
    config: &Config,
    state: AppState,
    tokens: TokenService,
    secrets: Arc<dyn SecretStore>,
    signin: Option<SigninService>,
) -> Routers {
    let mut oauth = OAuthState::new(
        tokens.clone(),
        OAuthLimits::new(&config.tokens, config.server.trusted_proxies.clone()),
    );
    if let Some(signin) = signin {
        oauth = oauth.with_signin(signin, config.signin.failed_attempts_per_minute);
    }
    let credentials = CredentialsApi::new(&config.credentials);
    let events = Events::new(
        tokens.clone(),
        &state.discovery.config.issuer,
        EventSettings::default(),
    );
    let separate = config.server.metrics_listen.is_some();
    let main = http::app_router_with_events(
        state.clone(),
        oauth,
        credentials.clone(),
        events.clone(),
        !separate,
    )
    .layer(Extension(secrets))
    .layer(Extension(Arc::new(SipChecks::system(&config.admin))));
    let metrics = separate
        .then(|| http::app_metrics_router_with(state, tokens.metrics(), credentials.metrics()));
    Routers {
        main,
        metrics,
        events,
    }
}

pub async fn serve(mut config: Config, mode: Mode) -> Result<()> {
    mode.check_listeners(&[
        ("server.listen", Some(config.server.listen)),
        ("server.metrics_listen", config.server.metrics_listen),
    ])
    .context("invalid configuration")?;
    mode.announce();
    let organisation = mode.organisation(&config.organisation);
    let discovery_config = config.discovery_config().context("invalid configuration")?;
    let keyring = Keyring::load(&mut config.secrets).context("invalid configuration")?;
    if push::sender(&config.push)
        .context("invalid configuration")?
        .is_some()
    {
        tracing::info!("direct APNs push is configured");
    }
    let config = &config;
    let mut signals = Signals::install().context("cannot install signal handlers")?;
    let pool = db::pool(&config.database)?;
    let secrets = Arc::new(PgSecretStore::new(pool.clone(), Arc::new(keyring)));
    let shared_secrets: Arc<dyn SecretStore> = secrets.clone();
    let readiness = Arc::new(Readiness::new());
    let tokens = TokenService::new(
        pool.clone(),
        TokenSettings::new(&discovery_config.issuer, &config.tokens),
        Arc::new(SystemClock),
        shared_secrets.clone(),
    )
    .context("cannot create the token metrics")?;
    let gravatar =
        gravatar::resolver(&config.avatars, &tokens).context("cannot set up Gravatar")?;
    if gravatar.is_some() {
        tracing::info!(
            "Gravatar pictures are on: the server fetches them from gravatar.com for users without an uploaded picture"
        );
    }
    let plugins = PluginRegistry::stage_one();
    let hash_settings = config.signin.hash_settings();
    let hasher = tokio::task::spawn_blocking(move || PasswordHasher::new(&hash_settings))
        .await
        .context("cannot set up password hashing")?
        .context("cannot set up password hashing")?;
    let signin = SigninService::new(
        tokens.clone(),
        Arc::new(plugins.clone()),
        hasher,
        shared_secrets.clone(),
        config.signin.settings(),
    )
    .context("a sign-in method describes invalid challenge steps")?;
    let metrics = Metrics::new().context("cannot create metrics registry")?;
    metrics.set_dev_mode(mode.is_development());
    let state = AppState {
        pool: pool.clone(),
        metrics: Arc::new(metrics),
        readiness: readiness.clone(),
        discovery: DiscoveryState::new(
            discovery_config,
            Arc::new(PgMethodSource::new(pool.clone())),
            plugins,
            DevMode(mode.is_development()),
        ),
    };

    let mut servers = Servers::new(ConnectionLimits::default());
    let main_listener = bind("server.listen", config.server.listen).await?;
    let routers = routers(
        config,
        state,
        tokens.clone(),
        shared_secrets,
        Some(signin.clone()),
    );
    let events = routers.events.clone();
    servers.spawn(
        main_listener,
        http::closed_until_serving(routers.main, readiness.clone()),
    );
    if let (Some(addr), Some(router)) = (config.server.metrics_listen, routers.metrics) {
        let listener = bind("server.metrics_listen", addr).await?;
        servers.spawn(listener, router);
    }

    log_target(config)?;
    let reason = Cell::new(None);
    let startup = db::migrate_until(&config.database, &db::migrator(), async {
        let stop = tokio::select! {
            () = signals.recv() => {
                tracing::info!("shutdown requested during startup");
                Stop::Signal
            }
            error = servers.stopped_unexpectedly() => Stop::Failed(error),
        };
        reason.set(Some(stop));
    })
    .await;
    let startup = match startup {
        Ok(Migration::Done) => {
            bootstrap_until(&pool, &organisation, BOOTSTRAP_TIMEOUT, async {
                let stop = tokio::select! {
                    () = signals.recv() => {
                        tracing::info!("shutdown requested during bootstrap");
                        Stop::Signal
                    }
                    error = servers.stopped_unexpectedly() => Stop::Failed(error),
                };
                reason.set(Some(stop));
            })
            .await
        }
        other => other,
    };
    let mut listener = None;
    let (stop, drain) = match startup {
        Ok(Migration::Done) => {
            let started = Started {
                mode,
                pool: &pool,
                organisation: &organisation,
                hasher: signin.hasher(),
            };
            let checked = match started.run(&mut signals, &mut servers).await {
                Some(stop) => Some(stop),
                None => match check_secrets(&secrets, &mut signals, &mut servers).await {
                    Some(stop) => Some(stop),
                    None => match prepare_tokens(&tokens, &mut signals, &mut servers).await {
                        Some(stop) => Some(stop),
                        None => prepare_signin(&signin, &mut signals, &mut servers).await,
                    },
                },
            };
            match checked {
                Some(stop) => (stop, Duration::ZERO),
                None => {
                    listener = Some(Listener::start(&events, &pool));
                    readiness.set_serving();
                    tracing::info!("migrations are up to date, serving");
                    let background = Background::start(
                        &tokens,
                        &signin,
                        &events,
                        config.audit.retention,
                        gravatar,
                    );
                    let stop = tokio::select! {
                        () = signals.recv() => Stop::Signal,
                        error = servers.stopped_unexpectedly() => Stop::Failed(error),
                    };
                    background.stop();
                    let drain = match stop {
                        Stop::Signal => config.server.drain,
                        Stop::Failed(_) => Duration::ZERO,
                    };
                    (stop, drain)
                }
            }
        }
        Ok(Migration::Interrupted) => (
            reason.take().unwrap_or_else(|| {
                Stop::Failed(anyhow::anyhow!("startup stopped without a reason"))
            }),
            Duration::ZERO,
        ),
        Err(error) => (Stop::Failed(error), Duration::ZERO),
    };

    let shutdown = Shutdown {
        readiness: &readiness,
        pool: &pool,
        events: &events,
        listener,
        drain,
        timeout: config.server.shutdown_timeout,
    };
    if let Err(forced) = shutdown.run(&mut signals, &mut servers).await {
        tracing::warn!("second signal received, exiting immediately");
        return Err(forced.into());
    }
    match stop {
        Stop::Signal => Ok(()),
        Stop::Failed(error) => Err(error),
    }
}

pub async fn bootstrap_until(
    pool: &PgPool,
    organisation: &OrganisationConfig,
    timeout: Duration,
    interrupt: impl Future<Output = ()>,
) -> Result<Migration> {
    let backend = Cell::new(None);
    let outcome = tokio::select! {
        result = tokio::time::timeout(timeout, bootstrap(pool, organisation, &backend)) => match result {
            Ok(Ok(())) => return Ok(Migration::Done),
            Ok(Err(error)) => return Err(error),
            Err(_) => Err(anyhow::anyhow!("bootstrap timed out after {}s", timeout.as_secs())),
        },
        () = interrupt => Ok(Migration::Interrupted),
    };
    if let Some(backend) = backend.get() {
        cancel_backend(pool, backend, "bootstrap").await;
    }
    outcome
}

pub(crate) async fn cancel_backend(pool: &PgPool, backend: i32, step: &'static str) {
    let attempt = async {
        let mut connection = PgConnection::connect_with(&pool.connect_options()).await?;
        let cancelled: bool = sqlx::query_scalar("select pg_cancel_backend($1)")
            .bind(backend)
            .fetch_one(&mut connection)
            .await?;
        connection.close().await?;
        Ok::<bool, sqlx::Error>(cancelled)
    };
    match tokio::time::timeout(CANCEL_TIMEOUT, attempt).await {
        Ok(Ok(cancelled)) => {
            tracing::info!(
                backend,
                cancelled,
                step,
                "asked the database to cancel the interrupted start-up step"
            );
        }
        Ok(Err(error)) => {
            tracing::warn!(%error, step, "cannot cancel the interrupted start-up step");
        }
        Err(_) => tracing::warn!(
            timeout_secs = CANCEL_TIMEOUT.as_secs(),
            step,
            "cannot cancel the interrupted start-up step in time"
        ),
    }
}

async fn bootstrap(
    pool: &PgPool,
    organisation: &OrganisationConfig,
    backend: &Cell<Option<i32>>,
) -> Result<()> {
    let mut connection = pool
        .acquire()
        .await
        .context("cannot get a bootstrap connection")?;
    let pid: i32 = sqlx::query_scalar("select pg_backend_pid()")
        .fetch_one(&mut *connection)
        .await
        .context("cannot read the bootstrap backend id")?;
    backend.set(Some(pid));
    let mut tx = connection
        .begin()
        .await
        .context("cannot start the bootstrap transaction")?;
    let (scope, organisation_created) =
        store::ensure_single_organisation_in(&mut tx, &organisation.name, &organisation.slug)
            .await
            .context("cannot ensure the organisation exists")?;
    let existing = if organisation_created {
        None
    } else {
        Some(
            organisations::get(&mut *tx, &scope)
                .await
                .context("cannot read the organisation")?,
        )
    };
    let method_created = auth_methods::ensure_default_password_method(&mut *tx, &scope)
        .await
        .context("cannot ensure the default sign-in method exists")?;
    tx.commit()
        .await
        .context("cannot commit the bootstrap transaction")?;
    if organisation_created {
        tracing::info!(
            name = %organisation.name,
            slug = %organisation.slug,
            "created the organisation"
        );
    }
    if let Some(existing) = existing
        && (existing.name != organisation.name || existing.slug != organisation.slug)
    {
        tracing::warn!(
            configured_name = %organisation.name,
            configured_slug = %organisation.slug,
            stored_name = %existing.name,
            stored_slug = %existing.slug,
            "the configured organisation differs from the stored one, keeping the stored one"
        );
    }
    if method_created {
        tracing::info!(
            method_id = auth_methods::DEFAULT_METHOD_ID,
            "created the default sign-in method"
        );
    }
    Ok(())
}

struct Started<'a> {
    mode: Mode,
    pool: &'a PgPool,
    organisation: &'a OrganisationConfig,
    hasher: &'a PasswordHasher,
}

impl Started<'_> {
    async fn run(self, signals: &mut Signals, servers: &mut Servers) -> Option<Stop> {
        let backend = Cell::new(None);
        let stop = tokio::select! {
            started = self.start(&backend) => return started.err().map(Stop::Failed),
            () = signals.recv() => {
                tracing::info!("shutdown requested during startup");
                Stop::Signal
            }
            error = servers.stopped_unexpectedly() => Stop::Failed(error),
        };
        if let Some(backend) = backend.get() {
            cancel_backend(self.pool, backend, "start").await;
        }
        Some(stop)
    }

    async fn start(&self, backend: &Cell<Option<i32>>) -> Result<()> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .context("cannot get a start-up connection")?;
        let pid: i32 = sqlx::query_scalar("select pg_backend_pid()")
            .fetch_one(&mut *connection)
            .await
            .context("cannot read the start-up backend id")?;
        backend.set(Some(pid));
        setup::on_start(self.mode, &mut connection, self.organisation, self.hasher).await?;
        Ok(())
    }
}

async fn prepare_tokens(
    tokens: &TokenService,
    signals: &mut Signals,
    servers: &mut Servers,
) -> Option<Stop> {
    let prepared = tokio::select! {
        prepared = tokens.prepare() => prepared,
        () = signals.recv() => {
            tracing::info!("shutdown requested during startup");
            return Some(Stop::Signal);
        }
        error = servers.stopped_unexpectedly() => return Some(Stop::Failed(error)),
    };
    prepared.err().map(|error| {
        Stop::Failed(anyhow::Error::from(error).context("cannot prepare the signing keys"))
    })
}

async fn prepare_signin(
    signin: &SigninService,
    signals: &mut Signals,
    servers: &mut Servers,
) -> Option<Stop> {
    let prepared = tokio::select! {
        prepared = signin.prepare() => prepared,
        () = signals.recv() => {
            tracing::info!("shutdown requested during startup");
            return Some(Stop::Signal);
        }
        error = servers.stopped_unexpectedly() => return Some(Stop::Failed(error)),
    };
    prepared.err().map(|error| {
        Stop::Failed(anyhow::Error::from(error).context("cannot open the sign-in failure key"))
    })
}

struct Background {
    tasks: Vec<JoinHandle<()>>,
}

impl Background {
    fn start(
        tokens: &TokenService,
        signin: &SigninService,
        events: &Events,
        retention: Duration,
        gravatar: Option<GravatarResolver>,
    ) -> Background {
        let maintained = tokens.clone();
        let cleaned = tokens.clone();
        let audited = tokens.clone();
        let signin = signin.clone();
        let events = events.clone();
        let mut background = Background {
            tasks: vec![
                tokio::spawn(every(KEY_MAINTENANCE_INTERVAL, move || {
                    let tokens = maintained.clone();
                    async move {
                        if let Err(error) = tokens.maintain().await {
                            tracing::warn!(%error, "signing key maintenance failed");
                        }
                    }
                })),
                tokio::spawn(every(CLEANUP_INTERVAL, move || {
                    let tokens = cleaned.clone();
                    async move {
                        if let Err(error) = tokens.clean_up().await {
                            tracing::warn!(%error, "token cleanup failed");
                        }
                    }
                })),
                tokio::spawn(every(signin::CLEANUP_INTERVAL, move || {
                    let signin = signin.clone();
                    async move {
                        if let Err(error) = signin.clean_up().await {
                            tracing::warn!(%error, "sign-in session cleanup failed");
                        }
                    }
                })),
                tokio::spawn(every(events::CLEANUP_INTERVAL, move || {
                    let events = events.clone();
                    async move {
                        if let Err(error) = events.clean_up().await {
                            tracing::warn!(%error, "event cleanup failed");
                        }
                    }
                })),
                tokio::spawn(every(admin::ADMIN_CLEANUP_INTERVAL, move || {
                    let tokens = audited.clone();
                    async move {
                        match admin::clean_up(&tokens, retention).await {
                            Ok(done) => tracing::debug!(
                                audit_events = done.audit_events,
                                "admin cleanup finished"
                            ),
                            Err(error) => tracing::warn!(%error, "admin cleanup failed"),
                        }
                    }
                })),
            ],
        };
        if let Some(resolver) = gravatar {
            background.tasks.push(tokio::spawn(resolver.run()));
        }
        background
    }

    fn stop(self) {
        for task in self.tasks {
            task.abort();
        }
    }
}

async fn every<F, T>(period: Duration, mut run: F)
where
    F: FnMut() -> T,
    T: Future<Output = ()>,
{
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval.tick().await;
    loop {
        interval.tick().await;
        run().await;
    }
}

async fn check_secrets(
    store: &PgSecretStore,
    signals: &mut Signals,
    servers: &mut Servers,
) -> Option<Stop> {
    let checked = tokio::select! {
        checked = store.verify() => checked,
        () = signals.recv() => {
            tracing::info!("shutdown requested during startup");
            return Some(Stop::Signal);
        }
        error = servers.stopped_unexpectedly() => return Some(Stop::Failed(error)),
    };
    match checked {
        Ok(usage) => {
            report_key_usage(store, &usage);
            None
        }
        Err(error) => {
            let context = error.start_context();
            Some(Stop::Failed(anyhow::Error::from(error).context(context)))
        }
    }
}

fn report_key_usage(store: &PgSecretStore, usage: &[KekUsage]) {
    let current = store.current_kek();
    let total: i64 = usage.iter().map(|entry| entry.secrets).sum();
    let pending: i64 = usage
        .iter()
        .filter(|entry| &entry.kek_id != current)
        .map(|entry| entry.secrets)
        .sum();
    tracing::info!(
        current_kek = %current,
        secrets = total,
        "the configured key encryption keys open the stored secrets"
    );
    if pending > 0 {
        tracing::warn!(
            secrets = pending,
            "secrets are still wrapped by a previous key encryption key; run `hail-server keys rotate`"
        );
    }
}

struct Shutdown<'a> {
    readiness: &'a Readiness,
    pool: &'a PgPool,
    events: &'a Events,
    listener: Option<Listener>,
    drain: Duration,
    timeout: Duration,
}

impl Shutdown<'_> {
    async fn run(self, signals: &mut Signals, servers: &mut Servers) -> Result<(), ForcedShutdown> {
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
        tokio::select! {
            _ = async {
                tokio::join!(servers.shut_down(self.timeout), self.events.shut_down(self.timeout))
            } => {}
            () = signals.recv() => return Err(ForcedShutdown),
        }
        if let Some(listener) = self.listener {
            tokio::select! {
                () = listener.stop() => {}
                () = signals.recv() => return Err(ForcedShutdown),
            }
        }
        tokio::select! {
            () = self.pool.close() => {}
            () = signals.recv() => return Err(ForcedShutdown),
        }
        tracing::info!("stopped");
        Ok(())
    }
}

pub struct Servers {
    tasks: JoinSet<()>,
    stop: watch::Sender<bool>,
    limits: ConnectionLimits,
}

impl Servers {
    pub fn new(limits: ConnectionLimits) -> Servers {
        Servers {
            tasks: JoinSet::new(),
            stop: watch::Sender::new(false),
            limits,
        }
    }

    pub fn spawn(&mut self, listener: TcpListener, router: Router) {
        self.tasks.spawn(accept_loop(
            listener,
            router,
            self.stop.subscribe(),
            self.limits,
        ));
    }

    async fn stopped_unexpectedly(&mut self) -> anyhow::Error {
        match self.tasks.join_next().await {
            Some(joined) => server_exit_error(joined),
            None => std::future::pending().await,
        }
    }

    pub async fn shut_down(&mut self, timeout: Duration) -> bool {
        self.stop.send_replace(true);
        let tasks = &mut self.tasks;
        let finished = tokio::time::timeout(timeout, async {
            while let Some(joined) = tasks.join_next().await {
                if let Err(error) = joined {
                    tracing::error!(%error, "server task failed during shutdown");
                }
            }
        })
        .await
        .is_ok();
        if !finished {
            tracing::warn!("shutdown timeout reached, dropping remaining connections");
            self.tasks.abort_all();
            while self.tasks.join_next().await.is_some() {}
        }
        finished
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

fn connection_builder(limits: ConnectionLimits) -> http1::Builder {
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_read_timeout)
        .max_buf_size(limits.max_buf_size)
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

async fn accept_loop(
    listener: TcpListener,
    router: Router,
    mut stop: watch::Receiver<bool>,
    limits: ConnectionLimits,
) {
    let builder = connection_builder(limits);
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            () = stop_requested(&mut stop) => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    connections.spawn(serve_connection(
                        builder.clone(),
                        stream,
                        peer,
                        router.clone(),
                        stop.clone(),
                        limits.idle_close_grace,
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

async fn idle_for_grace(idle: &mut watch::Receiver<usize>, grace: Duration) {
    if idle.wait_for(|count| *count == 0).await.is_ok() {
        tokio::time::sleep(grace).await;
    }
}

async fn serve_connection(
    builder: http1::Builder,
    stream: TcpStream,
    peer: SocketAddr,
    router: Router,
    mut stop: watch::Receiver<bool>,
    idle_close_grace: Duration,
) {
    let counter = Arc::new(watch::Sender::new(0_usize));
    let mut idle = counter.subscribe();
    let service = hyper::service::service_fn(move |mut request: hyper::Request<Incoming>| {
        request.extensions_mut().insert(PeerAddr(peer));
        let guard = InFlight::enter(&counter);
        let response = router.clone().oneshot(request);
        async move {
            let response = response.await;
            drop(guard);
            response
        }
    });
    let connection = builder
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    tokio::pin!(connection);
    let result = tokio::select! {
        result = connection.as_mut() => Some(result),
        () = stop_requested(&mut stop) => {
            connection.as_mut().graceful_shutdown();
            loop {
                tokio::select! {
                    result = connection.as_mut() => break Some(result),
                    () = idle_for_grace(&mut idle, idle_close_grace) => {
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
pub(crate) struct Signals {
    terminate: tokio::signal::unix::Signal,
    interrupt: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Signals {
    pub(crate) fn install() -> std::io::Result<Signals> {
        use tokio::signal::unix::{SignalKind, signal};

        Ok(Signals {
            terminate: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
        })
    }

    pub(crate) async fn recv(&mut self) {
        tokio::select! {
            Some(()) = self.terminate.recv() => {}
            Some(()) = self.interrupt.recv() => {}
            else => std::future::pending().await,
        }
    }
}

#[cfg(not(unix))]
pub(crate) struct Signals;

#[cfg(not(unix))]
impl Signals {
    pub(crate) fn install() -> std::io::Result<Signals> {
        Ok(Signals)
    }

    pub(crate) async fn recv(&mut self) {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "cannot listen for ctrl-c");
            std::future::pending::<()>().await;
        }
    }
}
