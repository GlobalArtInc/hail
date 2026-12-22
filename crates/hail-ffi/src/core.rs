use std::mem;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use hail_client::{CallbackUrl, Client, ClientDeps, ErrorCode, Request};
use hail_core::auth::MAX_CALLBACK_BYTES;
use hail_proto::Secret;
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::sync::oneshot::error::TryRecvError;
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, timeout, timeout_at};
use zeroize::Zeroizing;

use crate::browser::{AppBrowser, BrowserLauncher, NoBrowser};
use crate::error::{CoreError, joined};
use crate::listener::{self, StateListener};
use crate::logs::{self, Attached, FileAttached, LogWriter};
use crate::request;
use crate::settings::{self, CALLBACK_SCHEME, CORE_VERSION, CoreSettings, LOOPBACK_HTTP_WARNING};

const RUNTIME_WORKERS: usize = 2;
const CLIENT_STOP_TIMEOUT: Duration = Duration::from_secs(30);
const LISTENER_STOP_TIMEOUT: Duration = Duration::from_secs(5);
const RUNTIME_STOP_TIMEOUT: Duration = Duration::from_secs(5);

const FREE: u8 = 0;
const LIVE: u8 = 1;
const STUCK: u8 = 2;

static SLOT: AtomicU8 = AtomicU8::new(FREE);

struct Claim {
    slot: &'static AtomicU8,
}

impl Claim {
    fn take(slot: &'static AtomicU8) -> Result<Claim, ErrorCode> {
        match slot.compare_exchange(FREE, LIVE, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => Ok(Claim { slot }),
            Err(STUCK) => Err(ErrorCode::Failed),
            Err(_) => Err(ErrorCode::Refused),
        }
    }

    fn keep_stuck(self) {
        self.slot.store(STUCK, Ordering::Release);
        mem::forget(self);
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.slot.store(FREE, Ordering::Release);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Running,
    Clean,
    Stuck,
}

struct Parts {
    client: Option<Arc<Client>>,
    runtime: Option<Runtime>,
    listeners: Vec<oneshot::Receiver<()>>,
    logs: Option<Attached>,
    file_log: Option<FileAttached>,
    claim: Option<Claim>,
    stopped: bool,
    finished: watch::Sender<Stop>,
}

impl Parts {
    fn dispose(mut self) {
        let listeners = mem::take(&mut self.listeners);
        self.stopped = match (self.runtime.as_ref(), self.client.take()) {
            (Some(runtime), Some(client)) => runtime.block_on(async move {
                let stopped = timeout(CLIENT_STOP_TIMEOUT, client.shutdown())
                    .await
                    .is_ok();
                if !stopped {
                    tracing::error!("the client did not stop within 30 s");
                }
                let deadline = Instant::now() + LISTENER_STOP_TIMEOUT;
                for listener in listeners {
                    if timeout_at(deadline, listener).await.is_err() {
                        tracing::warn!("a state listener was still busy when the core stopped");
                        break;
                    }
                }
                stopped
            }),
            (_, None) => true,
            (None, Some(_)) => false,
        };
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(RUNTIME_STOP_TIMEOUT);
        }
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
        self.client.take();
        if !self.stopped {
            tracing::error!("the core did not stop, so no other core can start in this process");
        }
        self.file_log.take();
        self.logs.take();
        let stop = match (self.claim.take(), self.stopped) {
            (Some(claim), false) => {
                claim.keep_stuck();
                Stop::Stuck
            }
            _ => Stop::Clean,
        };
        self.finished.send_replace(stop);
    }
}

struct Live {
    parts: Option<Parts>,
}

impl Live {
    fn parts(&self) -> Option<&Parts> {
        self.parts.as_ref()
    }

    fn running(&self) -> Result<(Arc<Client>, Handle), CoreError> {
        match self.parts() {
            Some(Parts {
                client: Some(client),
                runtime: Some(runtime),
                ..
            }) => Ok((Arc::clone(client), runtime.handle().clone())),
            _ => Err(ErrorCode::Stopping.into()),
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let Some(parts) = self.parts.take() else {
            return;
        };
        let spawned = thread::Builder::new()
            .name("hail-ffi-stop".to_owned())
            .spawn(move || parts.dispose());
        if spawned.is_err() {
            tracing::error!("the stop thread did not start");
        }
    }
}

#[derive(uniffi::Object)]
pub struct HailCore {
    live: Mutex<Option<Live>>,
    finished: watch::Receiver<Stop>,
    pub(crate) app_version: String,
}

impl HailCore {
    pub(crate) fn running(&self) -> Result<(Arc<Client>, Handle), CoreError> {
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        live.as_ref()
            .ok_or_else(|| ErrorCode::Stopping.into())
            .and_then(Live::running)
    }

    async fn browser_result(&self, request: Request) -> Result<(), CoreError> {
        let (client, handle) = self.running()?;
        handle
            .spawn(async move { client.execute(request).await })
            .await
            .map_err(|error| joined(&error))??;
        Ok(())
    }

    fn register(&self, done: oneshot::Receiver<()>) -> Result<(Arc<Client>, Handle), CoreError> {
        let mut live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(Live { parts: Some(parts) }) = live.as_mut() else {
            return Err(ErrorCode::Stopping.into());
        };
        let (Some(client), Some(runtime)) = (parts.client.as_ref(), parts.runtime.as_ref()) else {
            return Err(ErrorCode::Stopping.into());
        };
        let running = (Arc::clone(client), runtime.handle().clone());
        parts
            .listeners
            .retain_mut(|listener| matches!(listener.try_recv(), Err(TryRecvError::Empty)));
        parts.listeners.push(done);
        Ok(running)
    }
}

#[uniffi::export]
impl HailCore {
    pub async fn execute(&self, request: String) -> Result<String, CoreError> {
        let request = Zeroizing::new(request);
        let (client, handle) = self.running()?;
        let parsed = request::parse(&request).map_err(|reason| {
            tracing::warn!(reason, "a request was rejected");
            CoreError::from(ErrorCode::InvalidArgument)
        })?;
        drop(request);
        let value = handle
            .spawn(async move { client.execute(parsed).await })
            .await
            .map_err(|error| joined(&error))??;
        serde_json::to_string(&value).map_err(|_| {
            tracing::error!("a request result could not be encoded");
            ErrorCode::Failed.into()
        })
    }

    pub async fn browser_callback(&self, url: String) -> Result<(), CoreError> {
        let url = Secret::new(url);
        if url.expose().len() > MAX_CALLBACK_BYTES {
            tracing::warn!("a browser callback larger than 8 KiB was rejected");
            return Err(ErrorCode::InvalidArgument.into());
        }
        self.browser_result(Request::SigninBrowserCallback(CallbackUrl::new(url)))
            .await
    }

    pub async fn browser_failed(&self) -> Result<(), CoreError> {
        self.browser_result(Request::SigninBrowserFailed).await
    }

    pub async fn avatar(
        &self,
        user_id: String,
        token: String,
    ) -> Result<Option<Vec<u8>>, CoreError> {
        let (client, handle) = self.running()?;
        handle
            .spawn(async move { client.avatar(&user_id, &token).await })
            .await
            .map_err(|error| joined(&error))
    }

    pub async fn subscribe(&self, listener: Arc<dyn StateListener>) -> Result<(), CoreError> {
        let (finished, done) = oneshot::channel();
        let (client, handle) = self.register(done)?;
        let subscription = handle
            .spawn(async move { client.subscribe().await })
            .await
            .map_err(|error| joined(&error))??;
        listener::deliver(handle, subscription, listener, finished).map_err(|_| {
            tracing::error!("the state thread did not start");
            ErrorCode::Failed.into()
        })
    }

    pub async fn shutdown(&self) -> Result<(), CoreError> {
        let live = self
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(live);
        match stopped(self.finished.clone()).await {
            Stop::Clean => Ok(()),
            Stop::Running | Stop::Stuck => Err(ErrorCode::Failed.into()),
        }
    }
}

async fn stopped(mut finished: watch::Receiver<Stop>) -> Stop {
    match finished.wait_for(|stop| *stop != Stop::Running).await {
        Ok(stop) => *stop,
        Err(_) => {
            tracing::error!("the core stop signal was lost");
            Stop::Running
        }
    }
}

fn deps(browser: Option<Arc<dyn BrowserLauncher>>) -> ClientDeps {
    let mut deps = ClientDeps::system();
    deps.browser = match browser {
        Some(launcher) => Arc::new(AppBrowser::new(launcher, CALLBACK_SCHEME)),
        None => Arc::new(NoBrowser),
    };
    deps
}

fn file_log(client: &Client) -> Option<FileAttached> {
    let attached = open_file_log(client);
    if attached.is_none() {
        logs::discard_backlog();
    }
    attached
}

fn open_file_log(client: &Client) -> Option<FileAttached> {
    let Some(diagnostics) = client.diagnostics() else {
        tracing::warn!("the client stopped before the diagnostics log file was opened");
        return None;
    };
    let writer = match diagnostics.open_log_writer() {
        Ok(writer) => writer,
        Err(error) => {
            tracing::warn!(%error, "the diagnostics log file could not be opened, so logs stay in memory");
            return None;
        }
    };
    match logs::attach_file(writer) {
        Ok(attached) => Some(attached),
        Err(error) => {
            tracing::warn!(kind = ?error.kind(), "the diagnostics log file could not be attached");
            None
        }
    }
}

fn build_runtime() -> std::io::Result<Runtime> {
    Builder::new_multi_thread()
        .worker_threads(RUNTIME_WORKERS)
        .thread_name("hail-ffi")
        .enable_all()
        .build()
}

#[uniffi::export]
pub async fn start_core(
    settings: CoreSettings,
    log: Arc<dyn LogWriter>,
    browser: Option<Arc<dyn BrowserLauncher>>,
) -> Result<Arc<HailCore>, CoreError> {
    let claim = Claim::take(&SLOT).map_err(|code| {
        match code {
            ErrorCode::Refused => tracing::warn!("a second core in this process was refused"),
            _ => tracing::error!("an earlier core did not stop, so no new core can start"),
        }
        CoreError::from(code)
    })?;
    let logs = logs::attach(log).map_err(|_| CoreError::from(ErrorCode::Failed))?;
    let config = settings::client_config(&settings).map_err(|reason| {
        tracing::warn!(reason, "the core settings were refused");
        CoreError::from(ErrorCode::InvalidArgument)
    })?;
    if settings.allow_loopback_http {
        tracing::warn!("{LOOPBACK_HTTP_WARNING}");
    }
    let runtime = build_runtime().map_err(|error| {
        tracing::error!(kind = ?error.kind(), "the core runtime did not start");
        CoreError::from(ErrorCode::Failed)
    })?;
    let (sender, finished) = watch::channel(Stop::Running);
    let started = runtime.spawn(Client::start(config, deps(browser)));
    let mut live = Live {
        parts: Some(Parts {
            client: None,
            runtime: Some(runtime),
            listeners: Vec::new(),
            logs: Some(logs),
            file_log: None,
            claim: Some(claim),
            stopped: false,
            finished: sender,
        }),
    };
    let failure = match started.await {
        Ok(Ok(client)) => {
            let file_log = file_log(&client);
            if let Some(parts) = live.parts.as_mut() {
                parts.client = Some(Arc::new(client));
                parts.file_log = file_log;
            }
            return Ok(Arc::new(HailCore {
                live: Mutex::new(Some(live)),
                finished,
                app_version: settings.app_version,
            }));
        }
        Ok(Err(error)) => {
            tracing::error!(%error, "the core did not start");
            CoreError::from(ErrorCode::Failed)
        }
        Err(error) => joined(&error),
    };
    drop(live);
    stopped(finished).await;
    Err(failure)
}

#[uniffi::export]
pub fn core_version() -> String {
    CORE_VERSION.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_core_claim_lives_at_a_time_and_a_released_one_can_be_taken_again() {
        static SLOT: AtomicU8 = AtomicU8::new(FREE);
        let first = Claim::take(&SLOT).expect("the first claim");
        assert_eq!(Claim::take(&SLOT).err(), Some(ErrorCode::Refused));
        drop(first);
        let again = Claim::take(&SLOT).expect("a claim after release");
        drop(again);
    }

    #[test]
    fn a_browser_callback_over_8_kib_is_an_invalid_argument_before_the_core_is_asked() {
        let core = HailCore {
            live: Mutex::new(None),
            finished: watch::channel(Stop::Clean).1,
            app_version: String::new(),
        };
        let runtime = Builder::new_current_thread().build().unwrap();
        let refused = |url: String| runtime.block_on(core.browser_callback(url)).err();
        assert_eq!(
            refused("a".repeat(MAX_CALLBACK_BYTES + 1)),
            Some(CoreError::from(ErrorCode::InvalidArgument))
        );
        assert_eq!(
            refused("a".repeat(MAX_CALLBACK_BYTES)),
            Some(CoreError::from(ErrorCode::Stopping))
        );
    }

    #[test]
    fn a_picture_asked_of_a_stopped_core_is_a_stopping_error() {
        let core = HailCore {
            live: Mutex::new(None),
            finished: watch::channel(Stop::Clean).1,
            app_version: String::new(),
        };
        let runtime = Builder::new_current_thread().build().unwrap();
        let asked = runtime.block_on(core.avatar(
            "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e".to_owned(),
            "h0123456789abcdef".to_owned(),
        ));
        assert_eq!(asked, Err(CoreError::from(ErrorCode::Stopping)));
    }

    #[test]
    fn a_claim_kept_by_a_core_that_did_not_stop_is_never_given_out_again() {
        static SLOT: AtomicU8 = AtomicU8::new(FREE);
        Claim::take(&SLOT).expect("the first claim").keep_stuck();
        assert_eq!(Claim::take(&SLOT).err(), Some(ErrorCode::Failed));
        assert_eq!(Claim::take(&SLOT).err(), Some(ErrorCode::Failed));
    }
}
