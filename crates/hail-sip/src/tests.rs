use std::net::{IpAddr, SocketAddr, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::config::{prepare_account, prepare_engine, prepare_target, render_engine_conf};
use crate::runtime::{Callback, inject, pem_certificate};
use crate::*;

mod audio_session;
mod features;
mod network;
mod peer;
mod tls;

static ENGINE_TESTS: Mutex<()> = Mutex::new(());
static UNIQUE: AtomicUsize = AtomicUsize::new(0);

type AccountCase = (&'static str, Box<dyn Fn(&mut AccountConfig)>, EngineError);
type EngineCase = (&'static str, Box<dyn Fn(&mut EngineConfig)>, EngineError);

const PASSWORD: &str = "pw-7f3a9c-never-logged";
const EVENT_WAIT: Duration = Duration::from_secs(10);

fn exclusive() -> MutexGuard<'static, ()> {
    ENGINE_TESTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("tokio runtime")
        .block_on(future)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        let dir = std::env::temp_dir().join(format!(
            "hail-sip-unit-{}-{}",
            std::process::id(),
            UNIQUE.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("could not remove {}: {error}", self.0.display());
        }
    }
}

fn write_wav(path: &std::path::Path) {
    let samples = 8_000u32;
    let data_len = samples * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(44 + data_len as usize, 0);
    std::fs::write(path, wav).expect("write wav");
}

fn file_audio(scratch: &Scratch) -> AudioConfig {
    let dir = &scratch.0;
    let source = dir.join("source.wav");
    write_wav(&source);
    AudioConfig::Files {
        source,
        sink: dir.join("sink.wav"),
    }
}

fn config(scratch: &Scratch) -> EngineConfig {
    EngineConfig {
        audio: file_audio(scratch),
        tls_policy: TlsPolicy::AllowInsecureTls,
        ..EngineConfig::default()
    }
}

fn start(config: EngineConfig) -> (SipEngine, EventStream) {
    SipEngine::start(config).expect("engine start")
}

fn host_ip() -> IpAddr {
    let probe = UdpSocket::bind("0.0.0.0:0").expect("probe socket");
    probe
        .connect("192.0.2.1:9")
        .expect("a non-loopback IPv4 route is needed: baresip never uses loopback addresses");
    probe.local_addr().expect("probe address").ip()
}

fn address(sink: &UdpSocket) -> SocketAddr {
    sink.local_addr().expect("sink address")
}

fn target(sink: &UdpSocket) -> String {
    format!("sip:2002@{}", address(sink))
}

fn udp_account(sink: &UdpSocket) -> AccountConfig {
    let mut account =
        AccountConfig::new(format!("sip:1001@{}", address(sink)), Secret::new(PASSWORD));
    account.transport = Transport::Udp;
    account.srtp = SrtpMode::Off;
    account.register_expires = 60;
    account
}

fn sink() -> UdpSocket {
    UdpSocket::bind((host_ip(), 0)).expect("udp sink")
}

fn closed_tcp_address() -> SocketAddr {
    let listener = TcpListener::bind((host_ip(), 0)).expect("tcp listener");
    listener.local_addr().expect("listener address")
}

async fn next_event(events: &mut EventStream) -> Option<EngineEvent> {
    tokio::time::timeout(EVENT_WAIT, events.recv())
        .await
        .expect("timed out waiting for an engine event")
}

async fn until(
    events: &mut EventStream,
    wanted: impl Fn(&EngineEvent) -> bool,
) -> Vec<EngineEvent> {
    let mut seen = Vec::new();
    loop {
        let event = next_event(events)
            .await
            .unwrap_or_else(|| panic!("event stream ended; saw {seen:?}"));
        let done = wanted(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn stopped(event: &EngineEvent) -> bool {
    matches!(event, EngineEvent::EngineStopped { .. })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Ended(CallId, TerminationReason, Option<u16>),
    Unregistered(AccountId),
    Stopped(StopReason),
    Other,
}

fn seen(event: &EngineEvent) -> Seen {
    match event {
        EngineEvent::CallState {
            call,
            state: CallState::Terminated {
                reason, sip_status, ..
            },
        } => Seen::Ended(*call, reason.clone(), *sip_status),
        EngineEvent::Registration {
            account,
            state: RegistrationState::Unregistered,
        } => Seen::Unregistered(*account),
        EngineEvent::EngineStopped { reason } => Seen::Stopped(*reason),
        _ => Seen::Other,
    }
}

struct Armed;

impl Armed {
    fn new(callback: Callback) -> Armed {
        inject::arm(callback);
        Armed
    }
}

impl Drop for Armed {
    fn drop(&mut self) {
        inject::disarm();
    }
}

#[test]
fn debug_output_never_contains_the_password() {
    let account = AccountConfig::new("sip:1001@example.com", Secret::new(PASSWORD));
    let shown = format!("{account:?} {:?}", account.password);
    assert!(!shown.contains(PASSWORD), "{shown}");
    assert!(shown.contains("<redacted>"));

    let prepared = prepare_account(&account).expect("valid account");
    let line = prepared.line.to_str().expect("utf-8 account line");
    assert!(!line.contains(PASSWORD), "{line}");
    assert!(!line.contains("auth_pass"), "{line}");

    let mut broken = account.clone();
    broken.aor = format!("sip:{PASSWORD}>@example.com");
    let error = prepare_account(&broken).expect_err("invalid aor");
    assert!(!error.to_string().contains(PASSWORD));
    assert!(!format!("{error:?}").contains(PASSWORD));
}

#[test]
fn account_line_is_built_from_validated_parts() {
    let mut account = AccountConfig::new("sip:1001@Asterisk.Lab", Secret::new(PASSWORD));
    account.port = Some(5061);
    account.outbound_proxy = Some("proxy.lab:5070".to_owned());
    account.stun_server = Some("stun.lab".to_owned());
    account.codecs = vec![Codec::Pcmu, Codec::Opus];
    let prepared = prepare_account(&account).expect("valid account");
    assert_eq!(
        prepared.line.to_str().expect("utf-8"),
        "<sip:1001@asterisk.lab:5061;transport=tls>;regint=600;answermode=manual;mwi=no;call_transfer=yes;dtmfmode=auto;audio_codecs=PCMU/8000/1,opus/48000/2;outbound=\"sip:proxy.lab:5070;transport=tls\";mediaenc=srtp;medianat=stun;stunserver=\"stun:stun.lab\""
    );
    assert_eq!(&prepared.password[..], format!("{PASSWORD}\0").as_bytes());
    for (mode, param) in [
        (DtmfMode::Rfc4733, "dtmfmode=rtpevent;"),
        (DtmfMode::SipInfo, "dtmfmode=info;"),
        (DtmfMode::Auto, "dtmfmode=auto;"),
    ] {
        account.dtmf_mode = mode;
        let prepared = prepare_account(&account).expect("valid account");
        let line = prepared.line.to_str().expect("utf-8");
        assert!(line.contains(param), "{line}");
    }
}

#[test]
fn invalid_accounts_are_rejected_before_queueing() {
    let base = AccountConfig::new("sip:1001@example.com", Secret::new(PASSWORD));
    let long_host = format!("sip:1001@{}.com", "a".repeat(300));
    let cases: Vec<AccountCase> = vec![
        (
            "no scheme",
            Box::new(|a| a.aor = "1001@example.com".into()),
            EngineError::InvalidArgument("aor must be sip:user@host"),
        ),
        (
            "uri parameter",
            Box::new(|a| a.aor = "sip:1001@example.com;transport=udp".into()),
            EngineError::InvalidArgument("aor must be sip:user@host"),
        ),
        (
            "header injection",
            Box::new(|a| a.aor = "sip:1001@example.com\r\nX: y".into()),
            EngineError::InvalidArgument("aor must be sip:user@host"),
        ),
        (
            "angle bracket",
            Box::new(|a| a.aor = "sip:10>01@example.com".into()),
            EngineError::InvalidArgument("aor must be sip:user@host"),
        ),
        (
            "no user",
            Box::new(|a| a.aor = "sip:example.com".into()),
            EngineError::InvalidArgument("aor must contain a user part"),
        ),
        (
            "too long",
            Box::new(move |a| a.aor = long_host.clone()),
            EngineError::LimitExceeded(Limit::UriLength),
        ),
        (
            "sips over udp",
            Box::new(|a| {
                a.aor = "sips:1001@example.com".into();
                a.transport = Transport::Udp;
                a.srtp = SrtpMode::Off;
            }),
            EngineError::InvalidConfig("a sips: aor requires TLS"),
        ),
        (
            "srtp over udp",
            Box::new(|a| a.transport = Transport::Udp),
            EngineError::InvalidConfig("SRTP keys are only offered over TLS"),
        ),
        (
            "short expiry",
            Box::new(|a| a.register_expires = 10),
            EngineError::InvalidConfig("register_expires must be between 30 and 86400 seconds"),
        ),
        (
            "no codecs",
            Box::new(|a| a.codecs.clear()),
            EngineError::InvalidConfig("codecs must list one to four codecs"),
        ),
        (
            "repeated codec",
            Box::new(|a| a.codecs = vec![Codec::Pcmu, Codec::Pcmu]),
            EngineError::InvalidConfig("codecs must not repeat"),
        ),
        (
            "empty password",
            Box::new(|a| a.password = Secret::new("")),
            EngineError::InvalidArgument("password must not be empty"),
        ),
        (
            "nul in password",
            Box::new(|a| a.password = Secret::new("a\0b")),
            EngineError::InvalidArgument("password contains NUL"),
        ),
        (
            "auth user",
            Box::new(|a| a.auth_user = Some("bob;x=1".into())),
            EngineError::InvalidArgument("auth_user has invalid characters"),
        ),
        (
            "proxy path",
            Box::new(|a| a.outbound_proxy = Some("proxy/x".into())),
            EngineError::InvalidArgument("outbound_proxy must be host[:port]"),
        ),
        (
            "stun scheme",
            Box::new(|a| a.stun_server = Some("stun:host".into())),
            EngineError::InvalidArgument("stun_server must be host[:port]"),
        ),
        (
            "zero port",
            Box::new(|a| a.port = Some(0)),
            EngineError::InvalidConfig("port must not be zero"),
        ),
    ];
    for (name, change, expected) in cases {
        let mut account = base.clone();
        change(&mut account);
        assert_eq!(prepare_account(&account).err(), Some(expected), "{name}");
    }
}

#[test]
fn call_targets_are_validated() {
    assert_eq!(
        prepare_target("sip:9196@Asterisk.Lab:5060")
            .expect("valid target")
            .to_str(),
        Ok("sip:9196@asterisk.lab:5060")
    );
    assert!(prepare_target("sip:+15551234@[2001:db8::1]").is_ok());
    assert_eq!(
        prepare_target("sip:*72%23@asterisk.lab:5062")
            .expect("an escaped hash")
            .to_str(),
        Ok("sip:*72%23@asterisk.lab:5062")
    );
    for bad in [
        "9196",
        "tel:9196",
        "sip:72#@asterisk.lab",
        "sip:72%2@asterisk.lab",
        "sip:72%25@asterisk.lab",
        "sip:72%0d%0a@asterisk.lab",
        "sip:72%3B@asterisk.lab",
        "sip:9196@asterisk.lab;transport=udp",
        "sip:9196@asterisk.lab?Subject=x",
        "sip:9196@asterisk.lab\r\nVia: x",
        "sip:asterisk.lab",
        "sip:9196@asterisk..lab",
        "sip:9196@asterisk.lab:0",
        "sip:9196@asterisk.lab:70000",
    ] {
        assert!(prepare_target(bad).is_err(), "{bad:?}");
    }
    let long = format!("sip:{}@example.com", "1".repeat(MAX_URI_LEN));
    assert_eq!(
        prepare_target(&long).err(),
        Some(EngineError::LimitExceeded(Limit::UriLength))
    );
}

#[test]
fn server_certificates_are_verified_unless_insecure_tls_is_chosen() {
    assert_eq!(EngineConfig::default().tls_policy, TlsPolicy::VerifyServer);
    let scratch = Scratch::new();
    let audio = file_audio(&scratch);
    let secure = render_engine_conf(TlsPolicy::VerifyServer, &audio).expect("config");
    assert!(
        secure.lines().any(|line| line == "sip_verify_server\tyes"),
        "{secure}"
    );
    let insecure = render_engine_conf(TlsPolicy::AllowInsecureTls, &audio).expect("config");
    assert!(
        insecure.lines().any(|line| line == "sip_verify_server\tno"),
        "{insecure}"
    );
    for text in [&secure, &insecure] {
        assert!(text.lines().any(|line| line == "sip_listen\t0.0.0.0:0"));
        assert!(text.lines().any(|line| line == "call_accept\tyes"));
        assert!(
            text.lines()
                .any(|line| line.starts_with("audio_source\taufile,/"))
        );
    }
}

#[test]
fn engine_configuration_is_validated() {
    let scratch = Scratch::new();
    let missing = scratch.0.join("missing-ca.pem");
    let cases: Vec<EngineCase> = vec![
        (
            "empty agent",
            Box::new(|c| c.user_agent.clear()),
            EngineError::InvalidConfig("user_agent must be printable ASCII and not empty"),
        ),
        (
            "agent newline",
            Box::new(|c| c.user_agent = "Hail\r\nX: y".into()),
            EngineError::InvalidConfig("user_agent must be printable ASCII and not empty"),
        ),
        (
            "agent length",
            Box::new(|c| c.user_agent = "a".repeat(129)),
            EngineError::LimitExceeded(Limit::FieldLength),
        ),
        (
            "no events",
            Box::new(|c| c.event_buffer = 0),
            EngineError::InvalidConfig("event_buffer must be between 1 and 65536"),
        ),
        (
            "huge events",
            Box::new(|c| c.event_buffer = 65_537),
            EngineError::InvalidConfig("event_buffer must be between 1 and 65536"),
        ),
        (
            "no queue",
            Box::new(|c| c.command_queue = 0),
            EngineError::InvalidConfig("command_queue must be between 1 and 1024"),
        ),
        (
            "empty ca list",
            Box::new(|c| {
                c.tls_policy = TlsPolicy::VerifyServer;
                c.tls_trust = TlsTrust::CaFiles(Vec::new());
            }),
            EngineError::InvalidConfig("CaFiles must name at least one file"),
        ),
        (
            "missing ca",
            Box::new(move |c| {
                c.tls_policy = TlsPolicy::VerifyServer;
                c.tls_trust = TlsTrust::CaFiles(vec![missing.clone()]);
            }),
            EngineError::InvalidConfig("CA file does not exist"),
        ),
        (
            "relative audio",
            Box::new(|c| {
                c.audio = AudioConfig::Files {
                    source: "in.wav".into(),
                    sink: "out.wav".into(),
                }
            }),
            EngineError::InvalidConfig(
                "audio file path must be absolute without whitespace, commas or semicolons",
            ),
        ),
        (
            "relative data dir",
            Box::new(|c| {
                c.data_dir = "relative".into();
                c.instance_uuid = Some(Uuid::nil());
            }),
            EngineError::InvalidConfig(
                "data_dir must be an absolute path when instance_uuid is set",
            ),
        ),
        (
            "audio comma",
            Box::new(|c| {
                c.audio = AudioConfig::Files {
                    source: "/tmp/a,b.wav".into(),
                    sink: "/tmp/out.wav".into(),
                }
            }),
            EngineError::InvalidConfig(
                "audio file path must be absolute without whitespace, commas or semicolons",
            ),
        ),
        (
            "transfer timeout zero",
            Box::new(|c| c.transfer_request_timeout = Duration::ZERO),
            EngineError::InvalidConfig(
                "transfer_request_timeout must be between 1 and 300 seconds",
            ),
        ),
        (
            "transfer timeout long",
            Box::new(|c| c.transfer_request_timeout = Duration::from_secs(301)),
            EngineError::InvalidConfig(
                "transfer_request_timeout must be between 1 and 300 seconds",
            ),
        ),
        (
            "transfer outcome timeout zero",
            Box::new(|c| c.transfer_outcome_timeout = Duration::ZERO),
            EngineError::InvalidConfig(
                "transfer_outcome_timeout must be between 1 and 300 seconds",
            ),
        ),
        (
            "transfer outcome timeout long",
            Box::new(|c| c.transfer_outcome_timeout = Duration::from_secs(301)),
            EngineError::InvalidConfig(
                "transfer_outcome_timeout must be between 1 and 300 seconds",
            ),
        ),
        (
            "hold outcome timeout zero",
            Box::new(|c| c.hold_outcome_timeout = Duration::ZERO),
            EngineError::InvalidConfig("hold_outcome_timeout must be between 1 and 300 seconds"),
        ),
        (
            "hold outcome timeout long",
            Box::new(|c| c.hold_outcome_timeout = Duration::from_secs(301)),
            EngineError::InvalidConfig("hold_outcome_timeout must be between 1 and 300 seconds"),
        ),
    ];
    for (name, change, expected) in cases {
        let mut config = config(&scratch);
        change(&mut config);
        assert_eq!(prepare_engine(&config).err(), Some(expected), "{name}");
    }
}

#[test]
fn errors_carry_codes_but_no_values() {
    let error = EngineError::Sip {
        operation: Operation::Connect,
        code: 22,
    };
    assert_eq!(error.to_string(), "call setup failed (error 22)");
    assert_eq!(crate::error::check(0, Operation::Answer), Ok(()));
    assert_eq!(
        crate::error::check(111, Operation::Register),
        Err(EngineError::Sip {
            operation: Operation::Register,
            code: 111
        })
    );
    assert_eq!(
        crate::config::reject_status(399).err(),
        Some(EngineError::InvalidArgument(
            "reject status must be between 400 and 699"
        ))
    );
    assert!(crate::config::reject_status(700).is_err());
    assert_eq!(
        crate::config::reject_status(603).map(|p| p.to_bytes()),
        Ok(&b"Decline"[..])
    );
}

#[test]
fn certificates_are_encoded_as_pem() {
    let der: Vec<u8> = (0..=255u8).cycle().take(200).collect();
    let pem = pem_certificate(&der).expect("pem");
    let text = pem.to_str().expect("ascii");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.first(), Some(&"-----BEGIN CERTIFICATE-----"));
    assert_eq!(lines.last(), Some(&"-----END CERTIFICATE-----"));
    assert!(
        lines[1..lines.len() - 1]
            .iter()
            .all(|line| line.len() <= 64)
    );
}

#[test]
fn engine_restarts_in_the_same_process() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    for _ in 0..3 {
        let (engine, mut events) = start(config(&scratch));
        block_on(async {
            engine.shutdown().await;
            let seen = until(&mut events, stopped).await;
            assert_eq!(
                seen.last(),
                Some(&EngineEvent::EngineStopped {
                    reason: StopReason::Requested
                })
            );
            assert_eq!(next_event(&mut events).await, None);
        });
        assert!(engine.is_stopped());
        assert!(engine.thread_finished());
    }
}

#[test]
fn default_trust_settings_start() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let config = EngineConfig {
        audio: file_audio(&scratch),
        ..EngineConfig::default()
    };
    let (engine, _events) = start(config);
    block_on(engine.shutdown());
}

#[test]
fn a_second_engine_is_refused_and_the_probe_waits() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, _events) = start(config(&scratch));
    assert_eq!(
        SipEngine::start(config(&scratch)).err(),
        Some(EngineError::AlreadyRunning)
    );
    let (probe_tx, probe_rx) = mpsc::channel();
    let prober = std::thread::spawn(move || {
        probe_tx
            .send(hail_sip_sys::engine_probe().is_ok())
            .expect("test is waiting");
    });
    assert!(probe_rx.recv_timeout(Duration::from_millis(300)).is_err());
    block_on(engine.shutdown());
    assert_eq!(probe_rx.recv_timeout(Duration::from_secs(30)), Ok(true));
    prober.join().expect("probe thread");
}

#[test]
fn dropping_the_engine_stops_it_quickly() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let account = engine
            .register_account(udp_account(&sink))
            .expect("queued")
            .await
            .expect("registered");
        engine
            .call(account, &target(&sink))
            .expect("queued")
            .await
            .expect("calling");
    });
    let began = Instant::now();
    drop(engine);
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "{:?}",
        began.elapsed()
    );
    block_on(async {
        let seen = until(&mut events, stopped).await;
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::EngineStopped {
                reason: StopReason::Dropped
            })
        );
    });
    let (again, _events) = start(config(&scratch));
    block_on(again.shutdown());
}

#[test]
fn a_full_command_queue_reports_busy() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let capacity = 4;
    let (engine, _events) = start(EngineConfig {
        command_queue: capacity,
        ..config(&scratch)
    });
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    engine
        .submit_test(Box::new(move || {
            started_tx.send(()).expect("test is waiting");
            release_rx
                .recv_timeout(Duration::from_secs(20))
                .expect("test releases the engine");
        }))
        .expect("stall queued");
    started_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("engine picked up the stall");
    let queued: Vec<_> = (0..capacity)
        .map(|n| engine.hangup(CallId(1_000 + n as u64)).expect("queued"))
        .collect();
    let overflow = std::thread::scope(|scope| {
        let (result_tx, result_rx) = mpsc::channel();
        let engine = &engine;
        scope.spawn(move || {
            result_tx
                .send(engine.hangup(CallId(2_000)).err())
                .expect("test is waiting");
        });
        let result = result_rx.recv_timeout(Duration::from_secs(1));
        release_tx.send(()).expect("engine is stalled");
        result
    });
    assert_eq!(overflow, Ok(Some(EngineError::Busy)));
    block_on(async {
        for reply in queued {
            assert_eq!(reply.await, Err(EngineError::UnknownCall));
        }
        engine.shutdown().await;
    });
    assert_eq!(engine.missed_wakeups(), 0);
}

#[test]
fn a_slow_consumer_gets_a_skip_count_and_does_not_block_the_engine() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let (engine, mut events) = start(EngineConfig {
        event_buffer: 2,
        ..config(&scratch)
    });
    block_on(async {
        let mut accounts = Vec::new();
        for _ in 0..4 {
            accounts.push(
                engine
                    .register_account(udp_account(&sink))
                    .expect("queued")
                    .await
                    .expect("registered"),
            );
        }
        for account in accounts {
            engine
                .unregister_account(account)
                .expect("queued")
                .await
                .expect("unregistered");
        }
        assert_eq!(
            next_event(&mut events).await,
            Some(EngineEvent::EventsSkipped { count: 6 })
        );
        let last = next_event(&mut events).await;
        assert!(
            matches!(
                last,
                Some(EngineEvent::Registration {
                    state: RegistrationState::Unregistered,
                    ..
                })
            ),
            "{last:?}"
        );
        engine.shutdown().await;
    });
}

#[test]
fn commands_after_shutdown_are_refused() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let (engine, _events) = start(config(&scratch));
    block_on(engine.shutdown());
    assert_eq!(
        engine.register_account(udp_account(&sink)).err(),
        Some(EngineError::Stopped)
    );
    assert_eq!(engine.hangup(CallId(1)).err(), Some(EngineError::Stopped));
    block_on(engine.shutdown());
}

#[test]
fn unknown_ids_and_limits_are_reported() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let target = target(&sink);
    let (engine, _events) = start(config(&scratch));
    block_on(async {
        assert_eq!(
            engine.answer(CallId(424_242)).expect("queued").await,
            Err(EngineError::UnknownCall)
        );
        assert_eq!(
            engine.reject(CallId(424_242), 486).expect("queued").await,
            Err(EngineError::UnknownCall)
        );
        assert_eq!(
            engine
                .unregister_account(AccountId(9_999))
                .expect("queued")
                .await,
            Err(EngineError::UnknownAccount)
        );
        assert_eq!(
            engine
                .call(AccountId(9_999), &target)
                .expect("queued")
                .await,
            Err(EngineError::UnknownAccount)
        );
        assert_eq!(
            engine.reject(CallId(1), 200).err(),
            Some(EngineError::InvalidArgument(
                "reject status must be between 400 and 699"
            ))
        );

        let mut accounts = Vec::new();
        for _ in 0..MAX_ACCOUNTS {
            accounts.push(
                engine
                    .register_account(udp_account(&sink))
                    .expect("queued")
                    .await
                    .expect("registered"),
            );
        }
        assert_eq!(
            engine
                .register_account(udp_account(&sink))
                .expect("queued")
                .await,
            Err(EngineError::LimitExceeded(Limit::Accounts))
        );
        for _ in 0..MAX_CALLS {
            engine
                .call(accounts[0], &target)
                .expect("queued")
                .await
                .expect("calling");
        }
        assert_eq!(
            engine.call(accounts[0], &target).expect("queued").await,
            Err(EngineError::LimitExceeded(Limit::Calls))
        );
        engine.shutdown().await;
    });
}

#[test]
fn a_cancelled_reply_skips_the_command() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let (engine, mut events) = start(config(&scratch));
    let (release_tx, release_rx) = mpsc::channel::<()>();
    engine
        .submit_test(Box::new(move || {
            release_rx
                .recv_timeout(Duration::from_secs(20))
                .expect("test releases the engine");
        }))
        .expect("stall queued");
    let abandoned = engine.register_account(udp_account(&sink)).expect("queued");
    drop(abandoned);
    release_tx.send(()).expect("engine is stalled");
    block_on(async {
        engine.shutdown().await;
        let seen = until(&mut events, stopped).await;
        assert_eq!(seen.len(), 1, "{seen:?}");
    });
}

#[test]
fn registration_failure_is_reported() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let closed = closed_tcp_address();
    let (engine, mut events) = start(config(&scratch));
    let mut account = AccountConfig::new(format!("sip:1001@{closed}"), Secret::new(PASSWORD));
    account.transport = Transport::Tcp;
    account.srtp = SrtpMode::Off;
    block_on(async {
        let id = engine
            .register_account(account)
            .expect("queued")
            .await
            .expect("created");
        let seen = until(&mut events, |event| {
            matches!(
                event,
                EngineEvent::Registration {
                    state: RegistrationState::Failed { .. },
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            seen.first(),
            Some(&EngineEvent::Registration {
                account: id,
                state: RegistrationState::Registering
            })
        );
        let Some(EngineEvent::Registration {
            account,
            state: RegistrationState::Failed { reason, detail },
        }) = seen.last()
        else {
            panic!("{seen:?}");
        };
        assert_eq!(*account, id);
        assert_eq!(*reason, RegistrationFailure::Network, "{detail}");
        assert!(!detail.is_empty());
        assert!(!detail.contains(PASSWORD));
        engine.shutdown().await;
    });
}

#[test]
fn shutdown_ends_calls_then_accounts() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    sink.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let target = target(&sink);
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let account = engine
            .register_account(udp_account(&sink))
            .expect("queued")
            .await
            .expect("registered");
        let call = engine
            .call(account, &target)
            .expect("queued")
            .await
            .expect("calling");
        let mut packet = [0u8; 4096];
        let mut received = Vec::new();
        for _ in 0..4 {
            let len = sink.recv(&mut packet).expect("engine sent SIP");
            received.extend_from_slice(&packet[..len]);
        }
        let received = String::from_utf8_lossy(&received);
        assert!(received.contains("INVITE sip:2002@"), "{received}");
        assert!(!received.contains(PASSWORD));
        engine.shutdown().await;
        let ends: Vec<Seen> = until(&mut events, stopped)
            .await
            .iter()
            .map(seen)
            .filter(|seen| *seen != Seen::Other)
            .collect();
        assert_eq!(
            ends,
            vec![
                Seen::Ended(call, TerminationReason::EngineShutdown, None),
                Seen::Unregistered(account),
                Seen::Stopped(StopReason::Requested),
            ]
        );
    });
}

#[cfg(debug_assertions)]
#[test]
fn engine_releases_every_libre_allocation() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let target = target(&sink);
    let round = || {
        let (engine, _events) = start(config(&scratch));
        block_on(async {
            let account = engine
                .register_account(udp_account(&sink))
                .expect("queued")
                .await
                .expect("registered");
            engine
                .call(account, &target)
                .expect("queued")
                .await
                .expect("calling");
            engine.shutdown().await;
        });
        assert!(engine.thread_finished());
    };
    let blocks = || {
        let lease = hail_sip_sys::EngineLease::try_acquire().expect("no engine is running");
        hail_sip_sys::allocated_blocks(&lease).expect("libre statistics")
    };
    let baseline = blocks();
    for _ in 0..3 {
        round();
        assert_eq!(blocks(), baseline);
    }
}

fn fault_stops_the_engine(callback: Callback, trigger: impl FnOnce(&SipEngine)) {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, mut events) = start(config(&scratch));
    let armed = Armed::new(callback);
    trigger(&engine);
    block_on(async {
        let seen = until(&mut events, stopped).await;
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::EngineStopped {
                reason: StopReason::Fault
            }),
            "{seen:?}"
        );
        engine.shutdown().await;
    });
    drop(armed);
    assert!(engine.thread_finished());
    let (again, _events) = start(config(&scratch));
    block_on(again.shutdown());
}

#[test]
fn a_panic_in_the_wake_callback_stops_the_engine() {
    fault_stops_the_engine(Callback::Wake, |engine| {
        let reply = engine.hangup(CallId(7)).expect("queued");
        assert_eq!(block_on(reply), Err(EngineError::Stopped));
    });
}

#[test]
fn a_panic_in_the_event_callback_stops_the_engine() {
    let sink = sink();
    fault_stops_the_engine(Callback::Event, |engine| {
        let reply = engine.register_account(udp_account(&sink)).expect("queued");
        assert!(block_on(reply).is_ok());
    });
}

#[test]
fn a_panic_in_the_exit_callback_stops_the_engine() {
    fault_stops_the_engine(Callback::Exit, |engine| block_on(engine.shutdown()));
}

#[test]
fn a_panic_in_a_timer_callback_stops_the_engine() {
    fault_stops_the_engine(Callback::Timer, |_| {});
}

#[test]
fn public_handles_cross_threads() {
    fn shared<T: Send + Sync>() {}
    fn sendable<T: Send>() {}
    shared::<SipEngine>();
    shared::<AccountId>();
    shared::<CallId>();
    shared::<EngineEvent>();
    shared::<EngineError>();
    shared::<EngineConfig>();
    shared::<AccountConfig>();
    sendable::<EventStream>();
    sendable::<Reply<CallId>>();
}

#[test]
fn unregistering_an_account_ends_its_calls_first() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let account = engine
            .register_account(udp_account(&sink))
            .expect("queued")
            .await
            .expect("registered");
        let call = engine
            .call(account, &target(&sink))
            .expect("queued")
            .await
            .expect("calling");
        engine
            .unregister_account(account)
            .expect("queued")
            .await
            .expect("unregistered");
        let seen = until(&mut events, |event| {
            matches!(
                event,
                EngineEvent::Registration {
                    state: RegistrationState::Unregistered,
                    ..
                }
            )
        })
        .await;
        let terminated = seen
            .iter()
            .map(self::seen)
            .position(|event| event == Seen::Ended(call, TerminationReason::AccountRemoved, None));
        assert_eq!(terminated, Some(seen.len() - 2), "{seen:?}");
        assert_eq!(
            engine.hangup(call).expect("queued").await,
            Err(EngineError::UnknownCall)
        );
        engine.shutdown().await;
    });
}

#[test]
fn updating_an_account_keeps_its_id_and_reregisters() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let other = self::sink();
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let account = engine
            .register_account(udp_account(&sink))
            .expect("queued")
            .await
            .expect("registered");
        until(&mut events, |event| {
            matches!(
                event,
                EngineEvent::Registration {
                    state: RegistrationState::Registering,
                    ..
                }
            )
        })
        .await;
        engine
            .update_account(account, udp_account(&other))
            .expect("queued")
            .await
            .expect("updated");
        let seen = until(&mut events, |event| {
            matches!(
                event,
                EngineEvent::Registration {
                    state: RegistrationState::Registering,
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            seen,
            vec![
                EngineEvent::Registration {
                    account,
                    state: RegistrationState::Unregistered
                },
                EngineEvent::Registration {
                    account,
                    state: RegistrationState::Registering
                },
            ]
        );
        other
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut packet = [0u8; 4096];
        let len = other
            .recv(&mut packet)
            .expect("the updated account registers at the new address");
        assert!(packet[..len].starts_with(b"REGISTER "));

        let call = engine
            .call(account, &target(&sink))
            .expect("queued")
            .await
            .expect("calling");
        assert_eq!(
            engine
                .update_account(account, udp_account(&sink))
                .expect("queued")
                .await,
            Err(EngineError::InvalidState)
        );
        engine.hangup(call).expect("queued").await.expect("hung up");
        assert_eq!(
            engine
                .update_account(AccountId(9_999), udp_account(&sink))
                .expect("queued")
                .await,
            Err(EngineError::UnknownAccount)
        );
        engine.shutdown().await;
    });
}

#[test]
fn an_abandoned_hangup_or_unregister_still_runs() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let account = engine
            .register_account(udp_account(&sink))
            .expect("queued")
            .await
            .expect("registered");
        let call = engine
            .call(account, &target(&sink))
            .expect("queued")
            .await
            .expect("calling");
        let (release_tx, release_rx) = mpsc::channel::<()>();
        engine
            .submit_test(Box::new(move || {
                release_rx
                    .recv_timeout(Duration::from_secs(20))
                    .expect("test releases the engine");
            }))
            .expect("stall queued");
        drop(engine.hangup(call).expect("queued"));
        drop(engine.unregister_account(account).expect("queued"));
        release_tx.send(()).expect("engine is stalled");
        let ends: Vec<Seen> = until(&mut events, |event| {
            matches!(seen(event), Seen::Unregistered(_))
        })
        .await
        .iter()
        .map(seen)
        .filter(|event| *event != Seen::Other)
        .collect();
        assert_eq!(
            ends,
            vec![
                Seen::Ended(call, TerminationReason::LocalHangup, None),
                Seen::Unregistered(account),
            ]
        );
        let snapshot = engine.snapshot().expect("queued").await.expect("snapshot");
        assert!(snapshot.calls.is_empty(), "{snapshot:?}");
        assert!(snapshot.accounts.is_empty(), "{snapshot:?}");
        engine.shutdown().await;
    });
}

#[test]
fn a_lost_wakeup_is_recovered_by_the_backstop_timer() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, _events) = start(config(&scratch));
    let (ran_tx, ran_rx) = mpsc::channel();
    crate::engine::lost_wake::arm(1);
    let submitted = Instant::now();
    let first = ran_tx.clone();
    engine
        .submit_test(Box::new(move || {
            first.send(Instant::now()).expect("test is waiting");
        }))
        .expect("queued");
    let ran = ran_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("the backstop ran the command");
    let delay = ran.duration_since(submitted);
    assert!(delay <= Duration::from_millis(1_200), "{delay:?}");
    for _ in 0..3 {
        let next = ran_tx.clone();
        let began = Instant::now();
        engine
            .submit_test(Box::new(move || {
                next.send(Instant::now()).expect("test is waiting");
            }))
            .expect("queued");
        let ran = ran_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("the command ran");
        let delay = ran.duration_since(began);
        assert!(delay < Duration::from_millis(200), "{delay:?}");
    }
    crate::engine::lost_wake::arm(0);
    block_on(engine.shutdown());
}

#[test]
fn the_backstop_never_runs_a_command_twice() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, _events) = start(config(&scratch));
    let runs = std::sync::Arc::new(AtomicUsize::new(0));
    crate::engine::lost_wake::arm(1);
    for _ in 0..2 {
        let counter = std::sync::Arc::clone(&runs);
        engine
            .submit_test(Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }))
            .expect("queued");
        std::thread::sleep(Duration::from_millis(2_500));
    }
    crate::engine::lost_wake::arm(0);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    block_on(engine.shutdown());
}

#[test]
fn unsafe_characters_are_rejected_before_the_queue() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, _events) = start(config(&scratch));
    block_on(engine.shutdown());
    let mut base = AccountConfig::new("sip:1001@example.com", Secret::new(PASSWORD));
    base.transport = Transport::Udp;
    base.srtp = SrtpMode::Off;
    let rejected = |result: Result<(), EngineError>| {
        matches!(
            result,
            Err(EngineError::InvalidArgument(_) | EngineError::LimitExceeded(_))
        )
    };
    for bad in [";", ",", "\"", " ", ">", "<", "\r", "\n", "\0", "%0d%0a"] {
        let mut accounts = Vec::new();
        let mut account = base.clone();
        account.aor = format!("sip:10{bad}01@example.com");
        accounts.push(("aor user", account));
        let mut account = base.clone();
        account.aor = format!("sip:1001@exa{bad}mple.com");
        accounts.push(("aor host", account));
        let mut account = base.clone();
        account.auth_user = Some(format!("10{bad}01"));
        accounts.push(("auth_user", account));
        let mut account = base.clone();
        account.outbound_proxy = Some(format!("pro{bad}xy.example.com:5060"));
        accounts.push(("outbound proxy", account));
        for (field, account) in accounts {
            assert!(
                rejected(engine.register_account(account.clone()).map(drop)),
                "{field} with {bad:?} was queued"
            );
            assert!(
                rejected(engine.update_account(AccountId(1), account).map(drop)),
                "{field} with {bad:?} was queued for update"
            );
        }
        for target in [
            format!("sip:91{bad}96@asterisk.lab"),
            format!("sip:9196@aster{bad}isk.lab"),
        ] {
            assert!(
                rejected(engine.call(AccountId(1), &target).map(drop)),
                "target {target:?} was queued"
            );
        }
    }
}

#[test]
fn an_auth_user_may_contain_an_at_sign_and_stays_out_of_the_account_line() {
    let mut account = AccountConfig::new("sip:1001@example.com", Secret::new(PASSWORD));
    account.auth_user = Some("1001@pbx.example.com".to_owned());
    let prepared = prepare_account(&account).expect("valid account");
    assert_eq!(prepared.auth_user.to_str(), Ok("1001@pbx.example.com"));
    let line = prepared.line.to_str().expect("utf-8");
    assert!(!line.contains("auth_user"), "{line}");
    assert!(!line.contains("pbx.example.com"), "{line}");
}

#[test]
fn srtp_is_refused_on_an_engine_that_does_not_verify_tls() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let closed = closed_tcp_address();
    let mut account = AccountConfig::new(format!("sip:1001@{closed}"), Secret::new(PASSWORD));
    let (insecure, _events) = start(config(&scratch));
    for mode in [SrtpMode::Optional, SrtpMode::Required] {
        account.srtp = mode;
        assert_eq!(
            insecure.register_account(account.clone()).err(),
            Some(EngineError::InsecureTlsWithSrtp)
        );
        assert_eq!(
            insecure.update_account(AccountId(1), account.clone()).err(),
            Some(EngineError::InsecureTlsWithSrtp)
        );
    }
    account.srtp = SrtpMode::Off;
    block_on(async {
        insecure
            .register_account(account.clone())
            .expect("queued")
            .await
            .expect("plain media on an insecure engine");
        insecure.shutdown().await;
    });
    drop(insecure);

    let verified = EngineConfig {
        audio: file_audio(&scratch),
        ..EngineConfig::default()
    };
    let (engine, _events) = start(verified);
    account.srtp = SrtpMode::Required;
    block_on(async {
        engine
            .register_account(account)
            .expect("queued")
            .await
            .expect("SRTP on a verifying engine");
        engine.shutdown().await;
    });
}

#[test]
fn a_snapshot_restores_the_state_after_skipped_events() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    let began = std::time::SystemTime::now();
    let (engine, mut events) = start(EngineConfig {
        event_buffer: 2,
        ..config(&scratch)
    });
    block_on(async {
        let mut accounts = Vec::new();
        for _ in 0..3 {
            accounts.push(
                engine
                    .register_account(udp_account(&sink))
                    .expect("queued")
                    .await
                    .expect("registered"),
            );
        }
        let mut calls = Vec::new();
        for account in [accounts[0], accounts[0], accounts[1], accounts[2]] {
            calls.push(
                engine
                    .call(account, &target(&sink))
                    .expect("queued")
                    .await
                    .expect("calling"),
            );
        }
        engine
            .hangup(calls[0])
            .expect("queued")
            .await
            .expect("hung up");
        engine
            .unregister_account(accounts[2])
            .expect("queued")
            .await
            .expect("unregistered");
        assert!(matches!(
            next_event(&mut events).await,
            Some(EngineEvent::EventsSkipped { .. })
        ));
        let snapshot = engine.snapshot().expect("queued").await.expect("snapshot");
        let account_ids: Vec<AccountId> = snapshot.accounts.iter().map(|a| a.account).collect();
        assert_eq!(account_ids, accounts[..2]);
        for summary in &snapshot.accounts {
            assert_eq!(summary.aor, format!("sip:1001@{}", address(&sink)));
            assert_eq!(summary.registration, Some(RegistrationState::Registering));
        }
        let call_ids: Vec<CallId> = snapshot.calls.iter().map(|c| c.call).collect();
        assert_eq!(call_ids, calls[1..3]);
        for (summary, owner) in snapshot.calls.iter().zip([accounts[0], accounts[1]]) {
            assert_eq!(summary.account, owner);
            assert_eq!(summary.direction, CallDirection::Outgoing);
            assert_eq!(summary.phase, CallPhase::Calling);
            assert_eq!(summary.peer, target(&sink));
            assert!(summary.started >= began);
        }
        let shown = format!("{snapshot:?}");
        assert!(!shown.contains(PASSWORD));
        engine.shutdown().await;
    });
}

#[test]
fn failure_texts_map_to_typed_reasons() {
    use crate::reason::{registration_failure, termination};
    let errno = |text: &str, code: i32| format!("{text} [{code}]");
    let registrations = [
        (
            "401 Unauthorized".to_owned(),
            true,
            RegistrationFailure::AuthRejected,
        ),
        (
            "403 Forbidden".to_owned(),
            false,
            RegistrationFailure::AuthRejected,
        ),
        (
            "407 Proxy Authentication Required".to_owned(),
            false,
            RegistrationFailure::AuthRejected,
        ),
        (
            "408 Request Timeout".to_owned(),
            false,
            RegistrationFailure::Timeout,
        ),
        (
            errno("Protocol error", libc::EPROTO),
            true,
            RegistrationFailure::TlsVerification,
        ),
        (
            errno("Connection timed out", libc::ETIMEDOUT),
            true,
            RegistrationFailure::Timeout,
        ),
        (
            errno("Connection refused", libc::ECONNREFUSED),
            false,
            RegistrationFailure::Network,
        ),
        (
            errno("No such file or directory", libc::ENOENT),
            false,
            RegistrationFailure::Network,
        ),
        (
            errno("Protocol not supported", libc::EPROTONOSUPPORT),
            false,
            RegistrationFailure::Network,
        ),
    ];
    for (text, tls, expected) in registrations {
        assert_eq!(registration_failure(&text, tls), expected, "{text}");
    }
    let plain_protocol_error = errno("Protocol error", libc::EPROTO);
    assert_eq!(
        registration_failure(&plain_protocol_error, false),
        RegistrationFailure::Other(plain_protocol_error.clone())
    );
    assert_eq!(
        registration_failure("503 Service Unavailable", false),
        RegistrationFailure::Other("503 Service Unavailable".to_owned())
    );

    let reset = errno("Connection reset by peer", libc::ECONNRESET);
    let terminations = [
        (reset.clone(), None, TerminationReason::RemoteHangup),
        (
            format!("{reset},SIP;cause=200"),
            None,
            TerminationReason::RemoteHangup,
        ),
        (
            "486 Busy Here".to_owned(),
            Some(486),
            TerminationReason::Busy,
        ),
        (
            "600 Busy Everywhere".to_owned(),
            None,
            TerminationReason::Busy,
        ),
        (
            "480 Temporarily Unavailable".to_owned(),
            Some(480),
            TerminationReason::NoAnswer,
        ),
        (
            "408 Request Timeout".to_owned(),
            Some(408),
            TerminationReason::NoAnswer,
        ),
        (
            "487 Request Terminated".to_owned(),
            Some(487),
            TerminationReason::NoAnswer,
        ),
        (
            "404 Not Found".to_owned(),
            Some(404),
            TerminationReason::Rejected { status: 404 },
        ),
        (
            "603 Decline".to_owned(),
            Some(603),
            TerminationReason::Rejected { status: 603 },
        ),
        (
            "Local timeout".to_owned(),
            None,
            TerminationReason::NoAnswer,
        ),
        (
            "rtp stream error".to_owned(),
            Some(701),
            TerminationReason::Failed,
        ),
        (
            errno("Connection timed out", libc::ETIMEDOUT),
            None,
            TerminationReason::Network,
        ),
        (plain_protocol_error, None, TerminationReason::Network),
        (
            "something odd".to_owned(),
            None,
            TerminationReason::Other("something odd".to_owned()),
        ),
    ];
    for (text, status, expected) in terminations {
        assert_eq!(termination(&text, status), expected, "{text} {status:?}");
    }
}

#[test]
fn an_outbound_account_registers_with_the_instance_id_from_the_data_directory() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = exclusive();
    let scratch = Scratch::new();
    let sink = sink();
    sink.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let uuid = Uuid::from_u128(0x0123_4567_89ab_4cde_8f01_2345_6789_abcd);
    let data_dir = scratch.0.join("data");
    let mut with_instance = config(&scratch);
    with_instance.data_dir = data_dir.clone();
    with_instance.instance_uuid = Some(uuid);
    let (engine, _events) = start(with_instance);
    let file = data_dir.join("uuid");
    assert_eq!(
        std::fs::read_to_string(&file).expect("uuid file"),
        uuid.hyphenated().to_string()
    );
    assert_eq!(
        std::fs::metadata(&file)
            .expect("uuid metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let mut outbound = udp_account(&sink);
    outbound.outbound = true;
    block_on(async {
        engine
            .register_account(outbound.clone())
            .expect("queued")
            .await
            .expect("registered");
        let mut packet = [0u8; 4096];
        let len = sink.recv(&mut packet).expect("REGISTER");
        let register = String::from_utf8_lossy(&packet[..len]).into_owned();
        assert!(register.starts_with("REGISTER "), "{register}");
        assert!(
            register.contains(&format!("+sip.instance=\"<urn:uuid:{uuid}>\"")),
            "{register}"
        );
        assert!(register.contains("reg-id=1"), "{register}");
        engine.shutdown().await;
    });
    drop(engine);

    let quiet = self::sink();
    quiet
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let (engine, _events) = start(config(&scratch));
    assert_eq!(
        engine.register_account(outbound).err(),
        Some(EngineError::InvalidConfig(
            "outbound needs an engine instance_uuid"
        ))
    );
    block_on(async {
        engine
            .register_account(udp_account(&quiet))
            .expect("queued")
            .await
            .expect("registered");
        let mut packet = [0u8; 4096];
        let len = quiet.recv(&mut packet).expect("REGISTER");
        let register = String::from_utf8_lossy(&packet[..len]).into_owned();
        assert!(register.starts_with("REGISTER "), "{register}");
        assert!(!register.contains("sip.instance"), "{register}");
        engine.shutdown().await;
    });

    let mut relative = config(&scratch);
    relative.data_dir = "data".into();
    relative.instance_uuid = Some(uuid);
    assert_eq!(
        SipEngine::start(relative).err(),
        Some(EngineError::InvalidConfig(
            "data_dir must be an absolute path when instance_uuid is set"
        ))
    );
}

#[test]
fn an_engine_waits_for_a_running_probe_instead_of_failing() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let probing = std::sync::Arc::clone(&stop);
    let prober = std::thread::spawn(move || {
        let mut probes = 0;
        while !probing.load(Ordering::SeqCst) && probes < 200 {
            hail_sip_sys::engine_probe().expect("probe");
            probes += 1;
        }
        probes
    });
    for _ in 0..5 {
        let (engine, _events) = SipEngine::start(config(&scratch)).expect("start while probes run");
        block_on(engine.shutdown());
    }
    stop.store(true, Ordering::SeqCst);
    assert!(prober.join().expect("prober") > 0);
}

#[test]
fn dropping_the_engine_on_its_own_thread_does_not_wait_for_itself() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, mut events) = start(config(&scratch));
    let engine = std::sync::Arc::new(engine);
    let last = std::sync::Arc::clone(&engine);
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (dropped_tx, dropped_rx) = mpsc::channel();
    engine
        .submit_test(Box::new(move || {
            release_rx
                .recv_timeout(Duration::from_secs(10))
                .expect("test releases the engine");
            let began = Instant::now();
            drop(last);
            dropped_tx.send(began.elapsed()).expect("test is waiting");
        }))
        .expect("queued");
    drop(engine);
    release_tx.send(()).expect("engine is stalled");
    let elapsed = dropped_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the drop returned");
    assert!(elapsed < Duration::from_millis(500), "{elapsed:?}");
    block_on(async {
        let seen = until(&mut events, stopped).await;
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::EngineStopped {
                reason: StopReason::Dropped
            })
        );
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while hail_sip_sys::EngineLease::try_acquire().is_none() {
        assert!(
            Instant::now() < deadline,
            "the engine thread kept the lease"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_abandoned_shutdown_still_stops_the_engine() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, mut events) = start(config(&scratch));
    drop(engine.shutdown());
    block_on(async {
        let seen = until(&mut events, stopped).await;
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::EngineStopped {
                reason: StopReason::Requested
            })
        );
    });
    assert!(engine.is_stopped());
}
