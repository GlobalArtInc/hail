use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use hail_sip::{
    EngineError, EngineEvent, RegistrationFailure, RegistrationState, Secret, SipEngine, SrtpMode,
    TlsPolicy, TlsTrust, Transport, Uuid,
};

use crate::events::{
    bindings, failed, failure, register, registered, registration, unregistered, until,
};
use crate::support::{Lab, OWNER, block_on, exclusive, lab_address};

const SPARE: &str = "1002";
const SPARE_PASSWORD: &str = "test-1002";

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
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
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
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

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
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

#[test]
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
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
#[ignore = "needs the interop lab: run scripts/sip-lab-tests.sh"]
fn a_network_change_registers_every_line_again_over_udp_tcp_and_tls() {
    let _guard = exclusive();
    let lab = Lab::new();
    let (engine, mut events) = SipEngine::start(lab.trusted()).expect("engine start");
    block_on(async {
        for transport in [Transport::Udp, Transport::Tcp, Transport::Tls] {
            let mut config = lab.account(transport);
            config.aor = config.aor.replacen(OWNER, SPARE, 1);
            config.password = Secret::new(SPARE_PASSWORD);
            let account = register(&engine, &mut events, config).await;
            engine
                .network_changed()
                .expect("queued")
                .await
                .expect("applied");
            until(
                &mut events,
                registration(account, |state| *state == RegistrationState::Registering),
            )
            .await;
            let seen = until(
                &mut events,
                registration(account, |state| registered(state) || failed(state)),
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
                "{transport:?}: {seen:?}"
            );
            engine
                .unregister_account(account)
                .expect("queued")
                .await
                .expect("unregistered");
            until(&mut events, registration(account, unregistered)).await;
        }
        engine.shutdown().await;
    });
}
