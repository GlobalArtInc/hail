use std::ffi::OsString;
use std::future::{Future, pending};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use hail_client::wire::Message;
use hail_client::{Client, ClientConfig, ClientDeps, ErrorCode, Health, Subscription};
use hail_core::secrets::{SECRET_STORE_ENV, SecretStoreChoice};
use hail_sip::{AudioConfig, TlsPolicy, TlsTrust};
use serde_json::Value;
use tokio::io::{AsyncWrite, AsyncWriteExt, BufReader, Stdout};
use tokio::task::{JoinError, JoinSet};
use tokio::time::{Sleep, sleep};

use crate::args::{AudioChoice, RunOptions, UsageError};
use crate::browser::NoBrowser;
use crate::config::{LOOPBACK_HTTP_WARNING, auth_config, default_data_dir, user_agent};
use crate::exit::Exit;
use crate::lines::{Line, LineReader};
use crate::protocol::{self, Incoming};

pub const MAX_IN_FLIGHT: usize = 32;
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(30);
const AUDIO_ENV: &str = "HAIL_AUDIO";
const SIP_CA_ENV: &str = "HAIL_SIP_CA";
const SOURCE_FILE: &str = "source.wav";
const SINK_FILE: &str = "sink.wav";
const MAX_AUDIO_PATH_BYTES: usize = 120;

#[derive(Debug)]
pub struct Plan {
    pub data_dir: PathBuf,
    pub secret_store: SecretStoreChoice,
    pub audio: AudioConfig,
    pub tls_trust: TlsTrust,
    pub allow_loopback_http: bool,
}

fn engine_accepts_audio_path(path: &Path) -> bool {
    path.to_str().is_some_and(|text| {
        text.len() <= MAX_AUDIO_PATH_BYTES
            && path.is_absolute()
            && text
                .chars()
                .all(|c| !c.is_control() && !c.is_whitespace() && c != ',' && c != ';')
    })
}

fn audio_config(
    flag: Option<AudioChoice>,
    env: Option<OsString>,
) -> Result<AudioConfig, UsageError> {
    let choice = match (flag, env.filter(|value| !value.is_empty())) {
        (Some(choice), _) => choice,
        (None, Some(value)) => value
            .into_string()
            .ok()
            .and_then(|text| AudioChoice::parse(&text).ok())
            .ok_or_else(|| {
                UsageError(format!(
                    "{AUDIO_ENV} is not platform or files:DIR with an absolute DIR"
                ))
            })?,
        (None, None) => AudioChoice::Platform,
    };
    match choice {
        AudioChoice::Platform => Ok(AudioConfig::Platform),
        AudioChoice::Files(dir) => {
            let source = dir.join(SOURCE_FILE);
            let sink = dir.join(SINK_FILE);
            if !engine_accepts_audio_path(&source) || !engine_accepts_audio_path(&sink) {
                return Err(UsageError(format!(
                    "the audio files must have absolute UTF-8 paths of at most {MAX_AUDIO_PATH_BYTES} \
                     bytes without whitespace, control characters, commas or semicolons: {SOURCE_FILE} \
                     and {SINK_FILE} in the audio directory"
                )));
            }
            if !dir.is_dir() {
                return Err(UsageError(format!(
                    "the audio directory {} does not exist",
                    dir.display()
                )));
            }
            if !source.is_file() {
                return Err(UsageError(format!(
                    "the audio directory has no {SOURCE_FILE}: {}",
                    source.display()
                )));
            }
            Ok(AudioConfig::Files { source, sink })
        }
    }
}

fn tls_trust(flags: Vec<PathBuf>, env: Option<OsString>) -> Result<TlsTrust, UsageError> {
    let files = match (flags.is_empty(), env.filter(|value| !value.is_empty())) {
        (false, _) => flags,
        (true, Some(value)) => vec![PathBuf::from(value)],
        (true, None) => return Ok(TlsTrust::SystemRoots),
    };
    for file in &files {
        if file.to_str().is_none() || !file.is_file() {
            return Err(UsageError(format!(
                "the CA file {} does not exist or its path is not UTF-8",
                file.display()
            )));
        }
    }
    Ok(TlsTrust::CaFiles(files))
}

pub fn plan(options: RunOptions) -> Result<Plan, UsageError> {
    let secret_store = match options.secret_store {
        Some(choice) => choice,
        None => SecretStoreChoice::from_env().map_err(|_| {
            UsageError(format!(
                "{SECRET_STORE_ENV} is not auto, login-keychain or memory"
            ))
        })?,
    };
    let data_dir = match options.data_dir {
        Some(path) => path,
        None => default_data_dir()
            .ok_or_else(|| UsageError("there is no home directory: pass --data-dir".to_owned()))?,
    };
    let audio = audio_config(options.audio, std::env::var_os(AUDIO_ENV))?;
    let tls_trust = tls_trust(options.sip_ca, std::env::var_os(SIP_CA_ENV))?;
    Ok(Plan {
        data_dir,
        secret_store,
        audio,
        tls_trust,
        allow_loopback_http: options.allow_loopback_http,
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Fault {
    StdoutClosed,
    StdoutFailed,
    StateEnded,
}

impl Fault {
    fn exit(self) -> Exit {
        match self {
            Fault::StdoutClosed => Exit::Clean,
            Fault::StdoutFailed | Fault::StateEnded => Exit::Runtime,
        }
    }
}

async fn write_line<W: AsyncWrite + Unpin>(out: &mut W, text: &str) -> Result<(), Fault> {
    let mut bytes = Vec::with_capacity(text.len() + 1);
    bytes.extend_from_slice(text.as_bytes());
    bytes.push(b'\n');
    let written = async {
        out.write_all(&bytes).await?;
        out.flush().await
    }
    .await;
    written.map_err(|error| match error.kind() {
        std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset => {
            tracing::info!(kind = ?error.kind(), "stdout is closed");
            Fault::StdoutClosed
        }
        kind => {
            tracing::error!(?kind, "stdout could not be written");
            Fault::StdoutFailed
        }
    })
}

struct Writer {
    stdout: Stdout,
    subscription: Subscription,
}

impl Writer {
    async fn line(&mut self, text: &str) -> Result<(), Fault> {
        write_line(&mut self.stdout, text).await
    }

    async fn message(&mut self, message: &Message) -> Result<(), Fault> {
        match serde_json::to_string(message) {
            Ok(text) => self.line(&text).await,
            Err(_) => {
                tracing::error!("a state message could not be encoded");
                Err(Fault::StateEnded)
            }
        }
    }

    async fn drain(&mut self) -> Result<(), Fault> {
        loop {
            let next = tokio::select! {
                biased;
                next = self.subscription.recv() => next,
                () = std::future::ready(()) => return Ok(()),
            };
            match next {
                Some(message) => self.message(&message).await?,
                None => return Err(Fault::StateEnded),
            }
        }
    }

    async fn result(&mut self, id: &Value, outcome: Result<Value, ErrorCode>) -> Result<(), Fault> {
        self.drain().await?;
        self.line(&protocol::result(id, outcome)).await
    }
}

type Finished = (Value, Result<Value, ErrorCode>);

struct InFlight {
    tasks: JoinSet<Finished>,
}

impl InFlight {
    fn new() -> InFlight {
        InFlight {
            tasks: JoinSet::new(),
        }
    }

    fn has_room(&self) -> bool {
        self.tasks.len() < MAX_IN_FLIGHT
    }

    fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    fn spawn(&mut self, work: impl Future<Output = Finished> + Send + 'static) {
        self.tasks.spawn(work);
    }

    async fn next(&mut self) -> Option<Result<Finished, JoinError>> {
        self.tasks.join_next().await
    }
}

type Deadline = Option<Pin<Box<Sleep>>>;

async fn expired(deadline: &mut Deadline) {
    match deadline {
        Some(sleep) => sleep.as_mut().await,
        None => pending().await,
    }
}

fn stop_reading(reading: &mut bool, deadline: &mut Deadline) {
    *reading = false;
    *deadline = Some(Box::pin(sleep(DRAIN_TIMEOUT)));
}

async fn serve(client: &Arc<Client>) -> Result<Exit, Fault> {
    let subscription = match client.subscribe().await {
        Ok(subscription) => subscription,
        Err(code) => {
            tracing::error!(code = code.as_str(), "the state stream did not open");
            return Ok(Exit::Runtime);
        }
    };
    let mut writer = Writer {
        stdout: tokio::io::stdout(),
        subscription,
    };
    let mut health = client.health();
    writer.drain().await?;
    if *health.borrow_and_update() != Health::Running {
        tracing::error!("the client did not start fully: the SIP engine is not running");
        return Ok(Exit::Runtime);
    }
    let mut reader = LineReader::new(BufReader::new(tokio::io::stdin()));
    let mut tasks = InFlight::new();
    let mut reading = true;
    let mut deadline: Deadline = None;
    let mut farewell: Option<Value> = None;
    while reading || !tasks.is_empty() {
        tokio::select! {
            biased;
            message = writer.subscription.recv() => match message {
                Some(message) => writer.message(&message).await?,
                None => {
                    tracing::error!("the state stream ended");
                    return Ok(Exit::Runtime);
                }
            },
            Some(joined) = tasks.next(), if !tasks.is_empty() => match joined {
                Ok((id, outcome)) => writer.result(&id, outcome).await?,
                Err(_) => {
                    tracing::error!("a request task failed");
                    return Ok(Exit::Runtime);
                }
            },
            changed = health.changed() => {
                if changed.is_err() || *health.borrow_and_update() != Health::Running {
                    writer.drain().await.ok();
                    tracing::error!("the core or the SIP engine stopped");
                    return Ok(Exit::Runtime);
                }
            },
            line = reader.next_line(), if reading && tasks.has_room() => match line {
                Err(error) => {
                    tracing::error!(kind = ?error.kind(), "stdin failed");
                    return Ok(Exit::Runtime);
                }
                Ok(Line::Eof) => stop_reading(&mut reading, &mut deadline),
                Ok(Line::TooLong) => {
                    tracing::warn!(reason = "the line is too long", "an input line was rejected");
                    writer.result(&Value::Null, Err(ErrorCode::InvalidArgument)).await?;
                }
                Ok(Line::Complete(bytes)) => {
                    if bytes.iter().all(u8::is_ascii_whitespace) {
                        continue;
                    }
                    match protocol::parse(&bytes) {
                        Incoming::Execute { id, request } => {
                            let client = Arc::clone(client);
                            tasks.spawn(async move { (id, client.execute(request).await) });
                        }
                        Incoming::Shutdown { id } => {
                            farewell = Some(id);
                            stop_reading(&mut reading, &mut deadline);
                        }
                        Incoming::Rejected { id, reason } => {
                            tracing::warn!(reason, "an input line was rejected");
                            writer.result(&id, Err(ErrorCode::InvalidArgument)).await?;
                        }
                    }
                }
            },
            () = expired(&mut deadline), if deadline.is_some() => {
                tracing::error!("requests were still running at the stop deadline");
                return Ok(Exit::Runtime);
            }
        }
    }
    if let Some(id) = farewell {
        writer.result(&id, Ok(Value::Null)).await?;
    }
    match writer.drain().await {
        Err(Fault::StdoutFailed) => Err(Fault::StdoutFailed),
        _ => Ok(Exit::Clean),
    }
}

pub async fn run(plan: Plan) -> Exit {
    if plan.allow_loopback_http {
        tracing::warn!("{LOOPBACK_HTTP_WARNING}");
    }
    let mut config = ClientConfig::new(plan.data_dir, auth_config(plan.allow_loopback_http));
    config.secret_store = plan.secret_store;
    config.engine.audio = plan.audio;
    config.engine.tls_trust = plan.tls_trust;
    config.engine.tls_policy = TlsPolicy::VerifyServer;
    config.engine.user_agent = user_agent();
    let mut deps = ClientDeps::system();
    deps.browser = Arc::new(NoBrowser);
    let client = match Client::start(config, deps).await {
        Ok(client) => Arc::new(client),
        Err(error) => {
            tracing::error!(%error, "the client did not start");
            return Exit::Runtime;
        }
    };
    let exit = match serve(&client).await {
        Ok(exit) => exit,
        Err(fault) => fault.exit(),
    };
    client.shutdown().await;
    exit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn existing_file() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")
    }

    #[tokio::test]
    async fn no_more_than_the_cap_of_requests_run_and_a_finished_one_makes_room() {
        let mut flight = InFlight::new();
        let mut gates = Vec::new();
        for number in 0..MAX_IN_FLIGHT {
            let (open, wait) = tokio::sync::oneshot::channel::<()>();
            gates.push(open);
            flight.spawn(async move {
                let _ = wait.await;
                (Value::from(number), Ok(Value::Null))
            });
            assert_eq!(flight.has_room(), number + 1 < MAX_IN_FLIGHT);
        }
        assert_eq!(MAX_IN_FLIGHT, 32);
        let _ = gates.pop().unwrap().send(());
        let finished = flight.next().await.unwrap().unwrap();
        assert_eq!(finished.0, Value::from(MAX_IN_FLIGHT - 1));
        assert!(flight.has_room());
    }

    #[tokio::test(start_paused = true)]
    async fn the_stop_deadline_comes_after_the_drain_timeout() {
        let mut reading = true;
        let mut deadline: Deadline = None;
        stop_reading(&mut reading, &mut deadline);
        assert!(!reading);
        let started = tokio::time::Instant::now();
        expired(&mut deadline).await;
        assert_eq!(started.elapsed(), DRAIN_TIMEOUT);
    }

    struct Failing(std::io::ErrorKind);

    impl AsyncWrite for Failing {
        fn poll_write(
            self: Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            _: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Err(self.0.into()))
        }

        fn poll_flush(
            self: Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn only_a_broken_pipe_or_a_reset_is_a_clean_stop_and_any_other_write_error_is_exit_1() {
        use std::io::ErrorKind;
        for (kind, fault, exit) in [
            (ErrorKind::BrokenPipe, Fault::StdoutClosed, Exit::Clean),
            (ErrorKind::ConnectionReset, Fault::StdoutClosed, Exit::Clean),
            (ErrorKind::StorageFull, Fault::StdoutFailed, Exit::Runtime),
            (ErrorKind::Other, Fault::StdoutFailed, Exit::Runtime),
            (ErrorKind::WouldBlock, Fault::StdoutFailed, Exit::Runtime),
        ] {
            let found = write_line(&mut Failing(kind), "x").await.unwrap_err();
            assert_eq!(found, fault, "{kind:?}");
            assert_eq!(found.exit(), exit, "{kind:?}");
        }
        assert_eq!(Fault::StateEnded.exit(), Exit::Runtime);
        let mut sink = Vec::new();
        write_line(&mut sink, "{}").await.unwrap();
        assert_eq!(sink, b"{}\n");
    }

    #[test]
    fn an_empty_environment_value_is_unset() {
        let empty = Some(OsString::new());
        assert_eq!(
            audio_config(None, empty.clone()).unwrap(),
            AudioConfig::Platform
        );
        assert_eq!(tls_trust(Vec::new(), empty).unwrap(), TlsTrust::SystemRoots);
    }

    #[test]
    fn an_audio_flag_wins_over_the_environment_and_a_bad_environment_value_is_refused() {
        let bad = Some(OsString::from("speakers"));
        assert_eq!(
            audio_config(Some(AudioChoice::Platform), bad.clone()).unwrap(),
            AudioConfig::Platform
        );
        assert!(audio_config(None, bad).is_err());
        assert_eq!(
            audio_config(None, Some(OsString::from("platform"))).unwrap(),
            AudioConfig::Platform
        );
        assert_eq!(audio_config(None, None).unwrap(), AudioConfig::Platform);
    }

    #[test]
    fn a_ca_flag_replaces_the_environment_and_a_missing_file_is_refused() {
        let missing = Some(OsString::from("/nonexistent/ca.pem"));
        assert_eq!(
            tls_trust(vec![existing_file()], missing.clone()).unwrap(),
            TlsTrust::CaFiles(vec![existing_file()])
        );
        assert!(tls_trust(Vec::new(), missing).is_err());
        assert!(tls_trust(vec![PathBuf::from("/nonexistent/ca.pem")], None).is_err());
        assert_eq!(tls_trust(Vec::new(), None).unwrap(), TlsTrust::SystemRoots);
    }
}
