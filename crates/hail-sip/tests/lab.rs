use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hail_sip::{
    AccountConfig, AccountId, AudioConfig, CallId, CallState, DtmfMode, EngineConfig, EngineError,
    EngineEvent, EventStream, Limit, MAX_PENDING_TRANSFERS, RegistrationFailure, RegistrationState,
    Secret, SipEngine, SrtpMode, StopReason, TerminationReason, TlsPolicy, TlsTrust, TransferId,
    TransferState, Transport, Uuid,
};

static LAB: Mutex<()> = Mutex::new(());
static UNIQUE: AtomicUsize = AtomicUsize::new(0);

const OWNER: &str = "1001";
const OWNER_PASSWORD: &str = "test-1001";
const EVENT_WAIT: Duration = Duration::from_secs(40);
const SIPP_PORT: &str = "15060";
const UAS_PORT: u16 = 15070;
const FAR_END: &str = "1003";
const UAS_START: Duration = Duration::from_secs(10);

struct Lab {
    host: String,
    container: String,
    ca: PathBuf,
    sipp: String,
    scenarios: PathBuf,
    fixtures: PathBuf,
    work: PathBuf,
}

impl Lab {
    fn new() -> Lab {
        let setting =
            |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
        let work = std::env::temp_dir().join(format!(
            "hail-sip-lab-{}-{}",
            std::process::id(),
            UNIQUE.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&work).expect("work directory");
        Lab {
            host: setting("HAIL_SIP_LAB_HOST", "asterisk.lab"),
            container: setting("HAIL_SIP_LAB_CONTAINER", "hail-interop-asterisk"),
            ca: setting("HAIL_SIP_LAB_CA", "/certs/ca.pem").into(),
            sipp: setting("HAIL_SIP_LAB_SIPP", "sipp"),
            scenarios: setting("HAIL_SIP_LAB_SCENARIOS", "/scenarios").into(),
            fixtures: setting("HAIL_SIP_LAB_FIXTURES", "/fixtures").into(),
            work,
        }
    }

    fn config(&self, trust: TlsTrust, policy: TlsPolicy) -> EngineConfig {
        let source = self.work.join("source.wav");
        write_tone(&source);
        let mut config = EngineConfig::default();
        config.user_agent = "Hail-Lab-Test".to_owned();
        config.tls_trust = trust;
        config.tls_policy = policy;
        config.audio = AudioConfig::Files {
            source,
            sink: self.sink(),
        };
        config
    }

    fn trusted(&self) -> EngineConfig {
        self.config(
            TlsTrust::CaFiles(vec![self.ca.clone()]),
            TlsPolicy::VerifyServer,
        )
    }

    fn sink(&self) -> PathBuf {
        self.work.join("sink.wav")
    }

    fn account(&self, transport: Transport) -> AccountConfig {
        let mut account = AccountConfig::new(
            format!("sip:{OWNER}@{}", self.host),
            Secret::new(OWNER_PASSWORD),
        );
        account.transport = transport;
        account.register_expires = 120;
        match transport {
            Transport::Tls => account.port = Some(5061),
            _ => {
                account.port = Some(5060);
                account.srtp = SrtpMode::Off;
            }
        }
        account
    }

    fn target(&self, extension: &str, transport: Transport) -> String {
        let port = if transport == Transport::Tls {
            5061
        } else {
            5060
        };
        format!("sip:{extension}@{}:{port}", self.host)
    }

    fn sipp(&self, scenario: &Path, users: &str, service: &str) -> Sipp {
        let run = self
            .work
            .join(format!("sipp-{}", UNIQUE.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&run).expect("sipp directory");
        let mut command = Command::new(&self.sipp);
        command
            .current_dir(&run)
            .arg(format!("{}:5060", self.host))
            .arg("-sf")
            .arg(scenario)
            .arg("-inf")
            .arg(self.fixtures.join(users))
            .args(["-key", "domain", &self.host, "-s", service])
            .args(["-m", "1", "-t", "u1", "-p", SIPP_PORT])
            .args([
                "-timeout",
                "45s",
                "-timeout_error",
                "-nostdin",
                "-trace_err",
                "-trace_msg",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().expect("sipp starts");
        Sipp {
            handle: std::thread::spawn(move || child.wait_with_output()),
            run,
        }
    }

    fn sipp_uas(&self, scenario: &str, calls: usize, keys: &[(&str, &str)]) -> FarEnd {
        let run = self
            .work
            .join(format!("sipp-{}", UNIQUE.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&run).expect("sipp directory");
        let ip = runner_ip(self);
        let mut command = Command::new(&self.sipp);
        command
            .current_dir(&run)
            .arg("-sf")
            .arg(self.fixture(scenario))
            .args(["-s", "far", "-i", &ip.to_string(), "-mi", &ip.to_string()])
            .args(["-p", &UAS_PORT.to_string(), "-t", "u1"])
            .args(["-m", &calls.to_string()])
            .args([
                "-timeout",
                "90s",
                "-timeout_error",
                "-nostdin",
                "-trace_err",
                "-trace_msg",
            ]);
        for (key, value) in keys {
            command.args(["-key", key, value]);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().expect("sipp starts");
        let sipp = Sipp {
            handle: std::thread::spawn(move || child.wait_with_output()),
            run,
        };
        let deadline = Instant::now() + UAS_START;
        while !udp_listening(UAS_PORT) {
            if sipp.handle.is_finished() || Instant::now() >= deadline {
                let report = sipp.finish().err().unwrap_or_default();
                panic!("the SIPp far end did not start listening: {report}");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        FarEnd {
            sipp,
            uri: format!("sip:far@{ip}:{UAS_PORT}"),
        }
    }

    fn scenario(&self, name: &str) -> PathBuf {
        self.scenarios.join(name)
    }

    fn fixture(&self, name: &str) -> PathBuf {
        self.fixtures.join(name)
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if std::fs::remove_dir_all(&self.work).is_err() {
            eprintln!("could not remove {}", self.work.display());
        }
    }
}

struct Sipp {
    handle: JoinHandle<std::io::Result<Output>>,
    run: PathBuf,
}

struct FarEnd {
    sipp: Sipp,
    uri: String,
}

impl FarEnd {
    fn trace(self) -> (Result<(), String>, String) {
        let run = self.sipp.run.clone();
        let outcome = self.sipp.finish();
        (outcome, messages(&run))
    }

    fn complete(self) -> String {
        let (outcome, trace) = self.trace();
        outcome.unwrap_or_else(|report| panic!("the SIPp far end failed: {report}"));
        trace
    }
}

fn udp_listening(port: u16) -> bool {
    let suffix = format!(":{port:04X}");
    ["/proc/net/udp", "/proc/net/udp6"].iter().any(|table| {
        std::fs::read_to_string(table).is_ok_and(|text| {
            text.lines().skip(1).any(|line| {
                line.split_whitespace()
                    .nth(1)
                    .is_some_and(|local| local.ends_with(&suffix))
            })
        })
    })
}

fn messages(run: &Path) -> String {
    std::fs::read_dir(run)
        .expect("sipp directory")
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with("_messages.log")
        })
        .map(|entry| std::fs::read_to_string(entry.path()).expect("sipp message log"))
        .collect()
}

impl Sipp {
    fn finish(self) -> Result<(), String> {
        let output = self
            .handle
            .join()
            .expect("sipp waiter thread")
            .expect("sipp output");
        if output.status.success() {
            return Ok(());
        }
        let mut report = format!("sipp exited with {}\n", output.status);
        for entry in std::fs::read_dir(&self.run)
            .expect("sipp directory")
            .flatten()
        {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with("_errors.log") {
                report.push_str(&text);
            } else if name.ends_with("_messages.log") {
                for line in text.lines().filter(|line| line.starts_with("SIP/2.0")) {
                    report.push_str(line);
                    report.push('\n');
                }
            }
        }
        Err(report)
    }
}

fn exclusive() -> MutexGuard<'static, ()> {
    LAB.lock().unwrap_or_else(PoisonError::into_inner)
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_time()
        .build()
        .expect("tokio runtime")
        .block_on(future)
}

fn write_tone(path: &Path) {
    let rate = 8_000u32;
    let samples = rate * 60;
    let data_len = samples * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for n in 0..samples {
        let phase = 2.0 * std::f64::consts::PI * 440.0 * f64::from(n) / f64::from(rate);
        let sample = (phase.sin() * 8_000.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(path, wav).expect("write tone");
}

fn loud_samples(path: &Path) -> usize {
    let wav = std::fs::read(path).expect("sink file");
    let start = wav
        .windows(4)
        .position(|window| window == b"data")
        .map(|at| at + 8)
        .expect("data chunk");
    let (samples, _) = wav[start..].as_chunks::<2>();
    samples
        .iter()
        .filter(|pair| i16::from_le_bytes(**pair).unsigned_abs() > 2_000)
        .count()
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
        let event = tokio::time::timeout(EVENT_WAIT, events.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for an engine event; saw {seen:?}"))
            .unwrap_or_else(|| panic!("event stream ended; saw {seen:?}"));
        let done = wanted(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn registration(
    account: AccountId,
    wanted: fn(&RegistrationState) -> bool,
) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::Registration { account: id, state } if *id == account && wanted(state))
}

fn registered(state: &RegistrationState) -> bool {
    *state == RegistrationState::Registered
}

fn failed(state: &RegistrationState) -> bool {
    matches!(state, RegistrationState::Failed { .. })
}

fn unregistered(state: &RegistrationState) -> bool {
    *state == RegistrationState::Unregistered
}

fn call_state(call: CallId, wanted: fn(&CallState) -> bool) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::CallState { call: id, state } if *id == call && wanted(state))
}

fn established(state: &CallState) -> bool {
    *state == CallState::Established
}

fn terminated(state: &CallState) -> bool {
    matches!(state, CallState::Terminated { .. })
}

fn termination(events: &[EngineEvent], call: CallId) -> (TerminationReason, Option<u16>) {
    events
        .iter()
        .find_map(|event| match event {
            EngineEvent::CallState {
                call: id,
                state:
                    CallState::Terminated {
                        reason, sip_status, ..
                    },
            } if *id == call => Some((reason.clone(), *sip_status)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no termination of {call} in {events:?}"))
}

async fn register(
    engine: &SipEngine,
    events: &mut EventStream,
    account: AccountConfig,
) -> AccountId {
    let id = engine
        .register_account(account)
        .expect("queued")
        .await
        .expect("account created");
    let seen = until(
        events,
        registration(id, |state| registered(state) || failed(state)),
    )
    .await;
    assert!(
        matches!(
            seen.last(),
            Some(EngineEvent::Registration {
                state: RegistrationState::Registered,
                ..
            })
        ),
        "{seen:?}"
    );
    id
}

async fn incoming(events: &mut EventStream, account: AccountId) -> (CallId, String) {
    let seen = until(events, |event| {
        matches!(event, EngineEvent::IncomingCall { .. })
    })
    .await;
    match seen.last() {
        Some(EngineEvent::IncomingCall {
            call,
            account: owner,
            peer,
            ..
        }) => {
            assert_eq!(*owner, account);
            (*call, peer.clone())
        }
        other => panic!("{other:?}"),
    }
}

async fn bindings(lab: &Lab, scenario: &str) -> Result<(), String> {
    let mut last = Err(String::new());
    for _ in 0..10 {
        last = lab
            .sipp(&lab.fixture(scenario), "owner.csv", OWNER)
            .finish();
        if last.is_ok() {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    last
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn registers_and_unregisters_over_udp_tcp_and_tls() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        for transport in [Transport::Udp, Transport::Tcp, Transport::Tls] {
            let account = register(&engine, &mut events, lab.account(transport)).await;
            bindings(&lab, "bindings_present.xml")
                .await
                .unwrap_or_else(|report| panic!("{transport:?} binding missing: {report}"));
            engine
                .unregister_account(account)
                .expect("queued")
                .await
                .expect("unregistered");
            until(&mut events, registration(account, unregistered)).await;
            bindings(&lab, "bindings_absent.xml")
                .await
                .unwrap_or_else(|report| panic!("{transport:?} binding left behind: {report}"));
            assert_eq!(
                engine.unregister_account(account).expect("queued").await,
                Err(EngineError::UnknownAccount)
            );
        }
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn tls_registration_is_refused_unless_the_server_is_verified() {
    let _guard = exclusive();
    let lab = Lab::new();
    let untrusted = lab.config(TlsTrust::SystemRoots, TlsPolicy::VerifyServer);
    let (engine, mut events) = SipEngine::start(untrusted).expect("engine start");
    block_on(async {
        let failure = failure(&engine, &mut events, lab.account(Transport::Tls)).await;
        assert_eq!(failure, RegistrationFailure::TlsVerification);
        engine.shutdown().await;
    });
    drop(engine);

    let address = lab_address(&lab, 5061);
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        for host in [lab.container.clone(), address.ip().to_string()] {
            let mut account = lab.account(Transport::Tls);
            account.aor = format!("sip:{OWNER}@{host}");
            let failure = failure(&engine, &mut events, account).await;
            assert_eq!(failure, RegistrationFailure::TlsVerification, "{host}");
        }
        engine.shutdown().await;
    });
    drop(engine);

    let insecure = lab.config(TlsTrust::SystemRoots, TlsPolicy::AllowInsecureTls);
    let (engine, mut events) = SipEngine::start(insecure).expect("engine start");
    block_on(async {
        let mut account = lab.account(Transport::Tls);
        assert_eq!(
            engine.register_account(account.clone()).err(),
            Some(EngineError::InsecureTlsWithSrtp)
        );
        account.srtp = SrtpMode::Off;
        account.aor = format!("sip:{OWNER}@{}", lab.container);
        register(&engine, &mut events, account).await;
        engine.shutdown().await;
    });
}

async fn failure(
    engine: &SipEngine,
    events: &mut EventStream,
    account: AccountConfig,
) -> RegistrationFailure {
    let id = engine
        .register_account(account)
        .expect("queued")
        .await
        .expect("account created");
    let seen = until(
        events,
        registration(id, |state| registered(state) || failed(state)),
    )
    .await;
    engine
        .unregister_account(id)
        .expect("queued")
        .await
        .expect("removed");
    match seen.last() {
        Some(EngineEvent::Registration {
            state: RegistrationState::Failed { reason, detail, .. },
            ..
        }) => {
            assert!(!detail.is_empty());
            reason.clone()
        }
        other => panic!("registration did not fail: {other:?}"),
    }
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_outbound_account_registers_with_an_instance_id() {
    let _guard = exclusive();
    let lab = Lab::new();
    let upstream = lab_address(&lab, 5060);
    let relay = Relay::start(upstream);
    let uuid = Uuid::from_u128(0x7d3e_51a0_92c4_4b7e_9f10_3c5d_2e8a_6b41);
    let mut config = lab.trusted();
    config.data_dir = lab.work.join("data");
    config.instance_uuid = Some(uuid);
    let (engine, mut events) = SipEngine::start(config).expect("engine start");
    block_on(async {
        let mut account = lab.account(Transport::Udp);
        account.outbound = true;
        account.outbound_proxy = Some(relay.address.to_string());
        register(&engine, &mut events, account).await;
        engine.shutdown().await;
    });
    let forwarded = relay.stop();
    let registers: Vec<&String> = forwarded
        .iter()
        .filter(|message| message.starts_with("REGISTER "))
        .collect();
    assert!(!registers.is_empty(), "nothing went through the relay");
    let instance = format!("+sip.instance=\"<urn:uuid:{uuid}>\"");
    for register in registers {
        assert!(register.contains(&instance), "{register}");
        assert!(register.contains("reg-id=1"), "{register}");
    }
}

fn runner_ip(lab: &Lab) -> IpAddr {
    let probe = UdpSocket::bind("0.0.0.0:0").expect("probe socket");
    probe
        .connect(lab_address(lab, 5060))
        .expect("route to the lab");
    probe.local_addr().expect("local address").ip()
}

fn lab_address(lab: &Lab, port: u16) -> SocketAddr {
    (lab.host.as_str(), port)
        .to_socket_addrs()
        .expect("resolve the lab host")
        .find(SocketAddr::is_ipv4)
        .expect("an IPv4 address for the lab host")
}

struct Relay {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Vec<String>>,
}

impl Relay {
    fn start(upstream: SocketAddr) -> Relay {
        let probe = UdpSocket::bind("0.0.0.0:0").expect("probe socket");
        probe.connect(upstream).expect("route to the lab");
        let local = probe.local_addr().expect("local address").ip();
        let socket = UdpSocket::bind((local, 0)).expect("relay socket");
        socket
            .set_read_timeout(Some(Duration::from_millis(100)))
            .expect("relay timeout");
        let address = socket.local_addr().expect("relay address");
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            let mut forwarded = Vec::new();
            let mut client = None;
            let mut buffer = [0u8; 65_535];
            while !running.load(Ordering::SeqCst) {
                let Ok((len, from)) = socket.recv_from(&mut buffer) else {
                    continue;
                };
                let packet = &buffer[..len];
                if from == upstream {
                    if let Some(client) = client {
                        socket.send_to(packet, client).expect("relay to the engine");
                    }
                } else {
                    client = Some(from);
                    forwarded.push(String::from_utf8_lossy(packet).into_owned());
                    socket.send_to(packet, upstream).expect("relay to the lab");
                }
            }
            forwarded
        });
        Relay {
            address,
            stop,
            thread,
        }
    }

    fn stop(self) -> Vec<String> {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.join().expect("relay thread")
    }
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn a_wrong_password_fails_registration() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    let mut account = lab.account(Transport::Tls);
    account.password = Secret::new("not-the-password");
    block_on(async {
        let id = engine
            .register_account(account)
            .expect("queued")
            .await
            .expect("account created");
        let seen = until(
            &mut events,
            registration(id, |state| registered(state) || failed(state)),
        )
        .await;
        let Some(EngineEvent::Registration {
            state: RegistrationState::Failed { reason, detail, .. },
            ..
        }) = seen.last()
        else {
            panic!("a wrong password registered: {seen:?}");
        };
        assert_eq!(*reason, RegistrationFailure::AuthRejected, "{detail}");
        assert!(!detail.contains("not-the-password"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_outgoing_call_to_the_echo_test_carries_file_audio() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let call = engine
            .call(account, &lab.target("9196", Transport::Tls))
            .expect("queued")
            .await
            .expect("calling");
        let seen = until(
            &mut events,
            call_state(call, |state| established(state) || terminated(state)),
        )
        .await;
        let states: Vec<&CallState> = seen
            .iter()
            .filter_map(|event| match event {
                EngineEvent::CallState { call: id, state } if *id == call => Some(state),
                _ => None,
            })
            .collect();
        assert_eq!(states.first(), Some(&&CallState::Calling), "{seen:?}");
        assert_eq!(states.last(), Some(&&CallState::Established), "{seen:?}");
        assert!(
            states[1..states.len() - 1]
                .iter()
                .all(|state| matches!(state, CallState::Ringing | CallState::EarlyMedia))
        );
        tokio::time::sleep(Duration::from_secs(3)).await;
        engine.hangup(call).expect("queued").await.expect("hung up");
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::LocalHangup, None)
        );
        assert_eq!(
            engine.hangup(call).expect("queued").await,
            Err(EngineError::UnknownCall)
        );
        engine.shutdown().await;
    });
    let loud = loud_samples(&lab.sink());
    assert!(
        loud > 1_000,
        "the echoed tone did not come back ({loud} loud samples)"
    );
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_incoming_call_is_answered_and_ended_by_the_caller() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let caller = lab.sipp(&lab.scenario("call.xml"), "caller.csv", OWNER);
        let (call, peer) = incoming(&mut events, account).await;
        assert!(peer.contains("1002"), "{peer}");
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        let seen = until(&mut events, call_state(call, terminated)).await;
        let (reason, _) = termination(&seen, call);
        assert_eq!(reason, TerminationReason::RemoteHangup);
        caller.finish().unwrap_or_else(|report| panic!("{report}"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_incoming_call_is_answered_and_ended_locally() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let caller = lab.sipp(&lab.fixture("uac_wait_bye.xml"), "caller.csv", OWNER);
        let (call, _) = incoming(&mut events, account).await;
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        assert_eq!(
            engine.answer(call).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        engine.hangup(call).expect("queued").await.expect("hung up");
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::LocalHangup, None)
        );
        caller
            .finish()
            .unwrap_or_else(|report| panic!("the BYE did not reach the caller: {report}"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn incoming_calls_are_rejected_with_486_and_603() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        for status in [486, 603] {
            let caller = lab.sipp(&lab.fixture("uac_rejected.xml"), "caller.csv", OWNER);
            let (call, _) = incoming(&mut events, account).await;
            engine
                .reject(call, status)
                .expect("queued")
                .await
                .expect("rejected");
            let seen = until(&mut events, call_state(call, terminated)).await;
            assert_eq!(
                termination(&seen, call),
                (TerminationReason::LocalReject, Some(status))
            );
            caller
                .finish()
                .unwrap_or_else(|report| panic!("{status}: {report}"));
        }
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn shutdown_with_a_live_call_sends_bye_and_releases_everything() {
    let _guard = exclusive();
    let lab = Lab::new();
    #[cfg(debug_assertions)]
    let blocks = || {
        let lease = hail_sip_sys::EngineLease::try_acquire().expect("no engine is running");
        hail_sip_sys::allocated_blocks(&lease)
    };
    #[cfg(debug_assertions)]
    let baseline = blocks();

    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    let call = block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let caller = lab.sipp(&lab.fixture("uac_wait_bye.xml"), "caller.csv", OWNER);
        let (call, _) = incoming(&mut events, account).await;
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        engine.shutdown().await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::EngineStopped { .. })
        })
        .await;
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::EngineShutdown, None)
        );
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::EngineStopped {
                reason: StopReason::Requested
            })
        );
        assert_eq!(next_event(&mut events).await, None);
        caller
            .finish()
            .unwrap_or_else(|report| panic!("the BYE did not reach the caller: {report}"));
        call
    });
    assert!(engine.is_stopped());
    assert_eq!(engine.hangup(call).err(), Some(EngineError::Stopped));
    assert_eq!(
        engine.register_account(lab.account(Transport::Tls)).err(),
        Some(EngineError::Stopped)
    );
    drop(engine);
    #[cfg(debug_assertions)]
    assert_eq!(blocks(), baseline);
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn parallel_calls_and_hangups_leave_the_engine_healthy() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    let engine = Arc::new(engine);
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let target = lab.target("9198", Transport::Tls);
        let tasks: Vec<_> = (0..20)
            .map(|_| {
                let engine = Arc::clone(&engine);
                let target = target.clone();
                tokio::spawn(async move {
                    let call = match engine.call(account, &target) {
                        Ok(reply) => reply.await,
                        Err(error) => Err(error),
                    };
                    match call {
                        Ok(call) => {
                            tokio::time::sleep(Duration::from_millis(1_500)).await;
                            engine
                                .hangup(call)
                                .expect("queued")
                                .await
                                .map(|()| Some(call))
                        }
                        Err(EngineError::LimitExceeded(Limit::Calls) | EngineError::Busy) => {
                            Ok(None)
                        }
                        Err(other) => Err(other),
                    }
                })
            })
            .collect();
        let mut placed = Vec::new();
        for task in tasks {
            if let Some(call) = task.await.expect("task").expect("call or hangup failed") {
                placed.push(call);
            }
        }
        assert!(!placed.is_empty());
        let mut pending: BTreeSet<CallId> = placed.iter().copied().collect();
        while !pending.is_empty() {
            match next_event(&mut events).await {
                Some(EngineEvent::CallState {
                    call,
                    state: CallState::Terminated { .. },
                }) => {
                    pending.remove(&call);
                }
                Some(_) => {}
                None => panic!("event stream ended with calls left: {pending:?}"),
            }
        }
        let check = engine
            .call(account, &lab.target("9196", Transport::Tls))
            .expect("queued")
            .await
            .expect("calling");
        until(
            &mut events,
            call_state(check, |state| established(state) || terminated(state)),
        )
        .await;
        engine
            .hangup(check)
            .expect("queued")
            .await
            .expect("hung up");
        let seen = until(&mut events, call_state(check, terminated)).await;
        assert_eq!(
            termination(&seen, check),
            (TerminationReason::LocalHangup, None)
        );
        engine.shutdown().await;
    });
}

fn held(call: CallId, local: bool, remote: bool) -> impl Fn(&EngineEvent) -> bool {
    move |event| {
        matches!(
            event,
            EngineEvent::CallState {
                call: id,
                state: CallState::Held { local: l, remote: r, .. },
            } if *id == call && *l == local && *r == remote
        )
    }
}

async fn change_hold(engine: &SipEngine, call: CallId, hold: bool) {
    let deadline = Instant::now() + EVENT_WAIT;
    loop {
        let reply = if hold {
            engine.hold(call)
        } else {
            engine.resume(call)
        };
        match reply.expect("queued").await {
            Ok(()) => return,
            Err(EngineError::InvalidState) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(error) => panic!("hold {hold}: {error}"),
        }
    }
}

fn transfer_progress(events: &[EngineEvent], call: CallId) -> Vec<TransferState> {
    events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::TransferProgress {
                call: id, state, ..
            } if *id == call => Some(*state),
            _ => None,
        })
        .collect()
}

fn requests(events: &[EngineEvent]) -> Vec<(CallId, TransferId, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::TransferRequested {
                call, id, target, ..
            } => Some((*call, *id, target.clone())),
            _ => None,
        })
        .collect()
}

fn declined(state: &TransferState) -> bool {
    matches!(
        state,
        TransferState::Failed {
            status: Some(603),
            ..
        }
    )
}

async fn connect(
    engine: &SipEngine,
    events: &mut EventStream,
    account: AccountId,
    uri: &str,
) -> (CallId, Vec<EngineEvent>) {
    let call = engine
        .call(account, uri)
        .expect("queued")
        .await
        .expect("calling");
    let seen = until(
        events,
        call_state(call, |state| established(state) || terminated(state)),
    )
    .await;
    assert!(
        matches!(
            seen.last(),
            Some(EngineEvent::CallState {
                state: CallState::Established,
                ..
            })
        ),
        "{seen:?}"
    );
    (call, seen)
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn hold_resume_and_dtmf_reach_a_sipp_far_end_and_come_back() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let far = lab.sipp_uas("uas_hold_dtmf.xml", 1, &[]);
        let (call, _) = connect(&engine, &mut events, account, &far.uri).await;
        change_hold(&engine, call, true).await;
        until(&mut events, held(call, true, false)).await;
        change_hold(&engine, call, false).await;
        until(&mut events, call_state(call, established)).await;
        engine
            .send_dtmf(call, "5", DtmfMode::SipInfo)
            .expect("queued")
            .await
            .expect("digits queued");
        let seen = until(
            &mut events,
            |event| matches!(event, EngineEvent::DtmfReceived { call: id, .. } if *id == call),
        )
        .await;
        let remote_hold = seen
            .iter()
            .position(held(call, false, true))
            .unwrap_or_else(|| panic!("no remote hold in {seen:?}"));
        assert!(
            seen[remote_hold..]
                .iter()
                .any(call_state(call, established)),
            "{seen:?}"
        );
        assert!(
            matches!(
                seen.last(),
                Some(EngineEvent::DtmfReceived { digit: '9', .. })
            ),
            "{seen:?}"
        );
        engine.hangup(call).expect("queued").await.expect("hung up");
        let trace = far.complete();
        assert!(trace.contains("a=sendonly"), "{trace}");
        assert!(trace.contains("Signal=5"), "{trace}");
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn dtmf_in_every_mode_is_echoed_back_by_asterisk() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let (call, _) = connect(
            &engine,
            &mut events,
            account,
            &lab.target("9196", Transport::Tls),
        )
        .await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        for (digits, mode) in [
            ("12", DtmfMode::Rfc4733),
            ("34", DtmfMode::SipInfo),
            ("56", DtmfMode::Auto),
        ] {
            engine
                .send_dtmf(call, digits, mode)
                .expect("queued")
                .await
                .expect("digits queued");
            let mut echoed = String::new();
            while echoed.len() < digits.len() {
                match next_event(&mut events).await {
                    Some(EngineEvent::DtmfReceived {
                        call: id, digit, ..
                    }) if id == call => {
                        echoed.push(digit);
                    }
                    Some(EngineEvent::CallState {
                        state: CallState::Terminated { .. },
                        ..
                    }) => panic!("the echo call ended while waiting for {digits} ({mode:?})"),
                    Some(_) => {}
                    None => panic!("event stream ended"),
                }
            }
            assert_eq!(echoed, digits, "{mode:?}");
        }
        engine.hangup(call).expect("queued").await.expect("hung up");
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn a_blind_transfer_through_asterisk_ends_the_call_as_transferred() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let caller = lab.sipp(&lab.fixture("uac_long_call.xml"), "caller.csv", OWNER);
        let (call, _) = incoming(&mut events, account).await;
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        engine
            .transfer_blind(call, &lab.target(FAR_END, Transport::Tls))
            .expect("queued")
            .await
            .expect("referred");
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            transfer_progress(&seen, call),
            [TransferState::Trying, TransferState::Succeeded],
            "{seen:?}"
        );
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::Transferred, None)
        );
        caller
            .finish()
            .unwrap_or_else(|report| panic!("the transferred caller failed: {report}"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_attended_transfer_through_asterisk_replaces_the_consultation_call() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let caller = lab.sipp(&lab.fixture("uac_long_call.xml"), "caller.csv", OWNER);
        let (call, _) = incoming(&mut events, account).await;
        engine
            .answer(call)
            .expect("queued")
            .await
            .expect("answered");
        until(&mut events, call_state(call, established)).await;
        change_hold(&engine, call, true).await;
        let (consultation, _) = connect(
            &engine,
            &mut events,
            account,
            &lab.target("9198", Transport::Tls),
        )
        .await;
        engine
            .transfer_attended(call, consultation)
            .expect("queued")
            .await
            .expect("referred");
        let mut seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            transfer_progress(&seen, call),
            [TransferState::Trying, TransferState::Succeeded],
            "{seen:?}"
        );
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::Transferred, None)
        );
        if !seen.iter().any(call_state(consultation, terminated)) {
            seen = until(&mut events, call_state(consultation, terminated)).await;
        }
        let (reason, _) = termination(&seen, consultation);
        assert_eq!(reason, TerminationReason::RemoteHangup);
        caller
            .finish()
            .unwrap_or_else(|report| panic!("the transferred caller failed: {report}"));
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_incoming_refer_from_sipp_is_accepted_and_the_target_is_called() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let target = lab.target("9196", Transport::Udp);
        let far = lab.sipp_uas("uas_refer.xml", 1, &[("target", &target)]);
        let (call, _) = connect(&engine, &mut events, account, &far.uri).await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::TransferRequested { .. })
        })
        .await;
        let found = requests(&seen);
        let [(asked, id, ref requested)] = found[..] else {
            panic!("{seen:?}");
        };
        assert_eq!((asked, requested.as_str()), (call, target.as_str()));
        let replacement = engine
            .accept_transfer(id)
            .expect("queued")
            .await
            .expect("calling the target");
        assert_eq!(
            engine.accept_transfer(id).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert!(
            seen.iter().any(call_state(replacement, established)),
            "{seen:?}"
        );
        assert_eq!(
            transfer_progress(&seen, call).last(),
            Some(&TransferState::Succeeded),
            "{seen:?}"
        );
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::Transferred, None)
        );
        let trace = far.complete();
        assert!(trace.contains("message/sipfrag"), "{trace}");
        assert!(trace.contains("Subscription-State: terminated"), "{trace}");
        engine
            .hangup(replacement)
            .expect("queued")
            .await
            .expect("hung up");
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn an_incoming_refer_is_declined_on_request_and_after_the_timeout() {
    let _guard = exclusive();
    let lab = Lab::new();
    let mut config = lab.trusted();
    config.transfer_request_timeout = Duration::from_secs(2);
    let (engine, mut events) = SipEngine::start(config).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let target = lab.target("9196", Transport::Udp);
        let far = lab.sipp_uas("uas_refer.xml", 2, &[("target", &target)]);

        let (call, _) = connect(&engine, &mut events, account, &far.uri).await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::TransferRequested { .. })
        })
        .await;
        let [(_, id, _)] = requests(&seen)[..] else {
            panic!("{seen:?}");
        };
        engine
            .reject_transfer(id, 603)
            .expect("queued")
            .await
            .expect("declined");
        assert_eq!(
            engine.reject_transfer(id, 603).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
        engine.hangup(call).expect("queued").await.expect("hung up");

        let (call, _) = connect(&engine, &mut events, account, &far.uri).await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::TransferRequested { .. })
        })
        .await;
        let [(_, id, _)] = requests(&seen)[..] else {
            panic!("{seen:?}");
        };
        let asked = Instant::now();
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::TransferProgress { call: c, state, .. } if *c == call && declined(state))
        })
        .await;
        let waited = asked.elapsed();
        assert!(
            (Duration::from_millis(1_800)..Duration::from_secs(4)).contains(&waited),
            "{waited:?} {seen:?}"
        );
        assert_eq!(
            engine.accept_transfer(id).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
        engine.hangup(call).expect("queued").await.expect("hung up");
        let trace = far.complete();
        assert_eq!(trace.matches("SIP/2.0 603 Decline").count(), 2, "{trace}");
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn a_refer_flood_from_five_calls_leaves_four_requests_pending() {
    let _guard = exclusive();
    let lab = Lab::new();
    let mut config = lab.trusted();
    config.transfer_request_timeout = Duration::from_secs(5);
    let (engine, mut events) = SipEngine::start(config).expect("engine start");
    let flood = MAX_PENDING_TRANSFERS + 1;
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let target = lab.target("9196", Transport::Udp);
        let far = lab.sipp_uas("uas_refer.xml", flood, &[("target", &target)]);
        let mut log = Vec::new();
        let mut calls = Vec::new();
        for _ in 0..flood {
            let (call, seen) = connect(&engine, &mut events, account, &far.uri).await;
            log.extend(seen);
            calls.push(call);
        }
        while requests(&log).len() < MAX_PENDING_TRANSFERS {
            log.extend(next_event(&mut events).await);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let snapshot = engine.snapshot().expect("queued").await.expect("snapshot");
        assert_eq!(snapshot.transfer_requests.len(), MAX_PENDING_TRANSFERS);
        let declined_count = |log: &[EngineEvent]| {
            calls
                .iter()
                .filter(|call| transfer_progress(log, **call).iter().any(declined))
                .count()
        };
        while declined_count(&log) < MAX_PENDING_TRANSFERS {
            log.extend(next_event(&mut events).await);
        }
        assert_eq!(requests(&log).len(), MAX_PENDING_TRANSFERS, "{log:?}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        for call in calls {
            engine.hangup(call).expect("queued").await.expect("hung up");
        }
        let trace = far.complete();
        assert_eq!(
            trace.matches("SIP/2.0 503 Service Unavailable").count(),
            1,
            "{trace}"
        );
        assert_eq!(
            trace.matches("SIP/2.0 603 Decline").count(),
            MAX_PENDING_TRANSFERS,
            "{trace}"
        );
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn twenty_parallel_hold_and_resume_requests_leave_the_call_consistent() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    let engine = Arc::new(engine);
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Tls)).await;
        let (call, _) = connect(
            &engine,
            &mut events,
            account,
            &lab.target("9198", Transport::Tls),
        )
        .await;
        let tasks: Vec<_> = (0..20u64)
            .map(|n| {
                let engine = Arc::clone(&engine);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(n * 30)).await;
                    let reply = if n % 2 == 0 {
                        engine.hold(call)
                    } else {
                        engine.resume(call)
                    };
                    match reply {
                        Ok(reply) => reply.await,
                        Err(error) => Err(error),
                    }
                })
            })
            .collect();
        let mut applied = 0;
        for task in tasks {
            match task.await.expect("task") {
                Ok(()) => applied += 1,
                Err(EngineError::InvalidState | EngineError::Busy) => {}
                Err(other) => panic!("{other}"),
            }
        }
        assert!(applied >= 1);
        change_hold(&engine, call, false).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let snapshot = engine.snapshot().expect("queued").await.expect("snapshot");
        let summary = snapshot
            .calls
            .iter()
            .find(|summary| summary.call == call)
            .expect("the call survived");
        assert!(!summary.local_hold && !summary.remote_hold, "{summary:?}");
        change_hold(&engine, call, true).await;
        engine.hangup(call).expect("queued").await.expect("hung up");
        let seen = until(&mut events, call_state(call, terminated)).await;
        assert_eq!(
            termination(&seen, call),
            (TerminationReason::LocalHangup, None)
        );
        engine.shutdown().await;
    });
}

#[test]
#[ignore = "needs the interop lab: run interop/run.sh up"]
fn shutdown_with_a_held_call_a_pending_transfer_and_queued_digits_releases_everything() {
    let _guard = exclusive();
    let lab = Lab::new();
    #[cfg(debug_assertions)]
    let blocks = || {
        let lease = hail_sip_sys::EngineLease::try_acquire().expect("no engine is running");
        hail_sip_sys::allocated_blocks(&lease)
    };
    #[cfg(debug_assertions)]
    let baseline = blocks();

    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        let account = register(&engine, &mut events, lab.account(Transport::Udp)).await;
        let (held_call, _) = connect(
            &engine,
            &mut events,
            account,
            &lab.target("9198", Transport::Udp),
        )
        .await;
        change_hold(&engine, held_call, true).await;
        engine
            .send_dtmf(held_call, &"1".repeat(32), DtmfMode::SipInfo)
            .expect("queued")
            .await
            .expect("digits queued");
        let target = lab.target("9196", Transport::Udp);
        let far = lab.sipp_uas("uas_refer.xml", 1, &[("target", &target)]);
        let (referred, _) = connect(&engine, &mut events, account, &far.uri).await;
        until(&mut events, |event| {
            matches!(event, EngineEvent::TransferRequested { call, .. } if *call == referred)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        engine.shutdown().await;
        let seen = until(&mut events, |event| {
            matches!(event, EngineEvent::EngineStopped { .. })
        })
        .await;
        for call in [held_call, referred] {
            assert_eq!(
                termination(&seen, call),
                (TerminationReason::EngineShutdown, None)
            );
        }
        let (_, trace) = far.trace();
        let notified = trace
            .find("SIP/2.0 487 Request Terminated")
            .unwrap_or_else(|| panic!("no final NOTIFY: {trace}"));
        assert!(trace[notified..].contains("BYE sip:"), "{trace}");
    });
    drop(engine);
    #[cfg(debug_assertions)]
    assert_eq!(blocks(), baseline);
}
