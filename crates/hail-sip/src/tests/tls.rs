use std::io::{ErrorKind, Read};
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::{Arc, mpsc};
use std::thread;

use hail_sip_sys::{EngineLease, ffi};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{AlertDescription, ServerConfig, ServerConnection};

use crate::runtime::{Verifier, install_trust};
use crate::tests::{
    EVENT_WAIT, PASSWORD, Scratch, block_on, exclusive, file_audio, host_ip, until,
};
use crate::*;

#[derive(Debug, PartialEq)]
enum ServerSaw {
    Request(Vec<u8>),
    Refused(rustls::Error),
    Io(ErrorKind),
}

struct Identity {
    authority: PathBuf,
    config: Arc<ServerConfig>,
}

impl Identity {
    fn new(scratch: &Scratch, ip: IpAddr) -> Identity {
        let mut authority = CertificateParams::new(Vec::<String>::new()).expect("authority");
        authority.distinguished_name = named("Hail test authority");
        authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let authority_key = KeyPair::generate().expect("authority key");
        let authority_pem = authority
            .self_signed(&authority_key)
            .expect("authority certificate")
            .pem();
        let issuer = Issuer::from_params(&authority, &authority_key);
        let mut leaf = CertificateParams::new(vec![ip.to_string()]).expect("leaf");
        leaf.distinguished_name = named("Hail test server");
        let leaf_key = KeyPair::generate().expect("leaf key");
        let chain: Vec<CertificateDer<'static>> = vec![
            leaf.signed_by(&leaf_key, &issuer)
                .expect("leaf certificate")
                .der()
                .clone(),
        ];
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("protocol versions")
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .expect("server identity");
        let path = scratch.0.join("authority.pem");
        std::fs::write(&path, authority_pem).expect("authority file");
        Identity {
            authority: path,
            config: Arc::new(config),
        }
    }

    fn serve(&self, ip: IpAddr) -> (SocketAddr, mpsc::Receiver<ServerSaw>) {
        let listener = TcpListener::bind((ip, 0)).expect("tls listener");
        let address = listener.local_addr().expect("listener address");
        let config = Arc::clone(&self.config);
        let (sender, saw) = mpsc::channel();
        thread::spawn(move || {
            let (mut tcp, _) = listener.accept().expect("accept");
            tcp.set_read_timeout(Some(EVENT_WAIT))
                .expect("read timeout");
            let mut connection = ServerConnection::new(config).expect("server connection");
            let mut stream = rustls::Stream::new(&mut connection, &mut tcp);
            let mut buffer = [0u8; 1024];
            let outcome = match stream.read(&mut buffer) {
                Ok(read) => ServerSaw::Request(buffer[..read].to_vec()),
                Err(error) => {
                    let kind = error.kind();
                    match error
                        .into_inner()
                        .and_then(|inner| inner.downcast::<rustls::Error>().ok())
                    {
                        Some(tls) => ServerSaw::Refused(*tls),
                        None => ServerSaw::Io(kind),
                    }
                }
            };
            sender.send(outcome).expect("the test waits for the server");
        });
        (address, saw)
    }
}

fn named(common_name: &str) -> DistinguishedName {
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, common_name);
    name
}

fn verifying(scratch: &Scratch, trust: TlsTrust) -> EngineConfig {
    EngineConfig {
        audio: file_audio(scratch),
        tls_trust: trust,
        tls_policy: TlsPolicy::VerifyServer,
        ..EngineConfig::default()
    }
}

fn tls_account(server: SocketAddr) -> AccountConfig {
    let mut account = AccountConfig::new(format!("sip:1001@{server}"), Secret::new(PASSWORD));
    account.transport = Transport::Tls;
    account.srtp = SrtpMode::Off;
    account
}

fn first(saw: &mpsc::Receiver<ServerSaw>) -> ServerSaw {
    saw.recv_timeout(EVENT_WAIT)
        .expect("the TLS server saw no connection")
}

#[test]
fn ca_files_without_a_tls_transport_are_refused() {
    let _guard = exclusive();
    let _lease = EngineLease::try_acquire().expect("no engine is running");
    for platform_roots in [false, true] {
        assert_eq!(
            install_trust(
                &TlsTrust::CaFiles(vec![PathBuf::from("ca.pem")]),
                platform_roots
            ),
            Err(EngineError::TlsTrust("the TLS transport is not available"))
        );
    }
}

#[test]
fn system_roots_need_a_tls_transport_only_when_anchors_are_loaded() {
    let _guard = exclusive();
    let _lease = EngineLease::try_acquire().expect("no engine is running");
    assert_eq!(
        install_trust(&TlsTrust::SystemRoots, true),
        Ok(Verifier::Platform)
    );
    assert_eq!(
        install_trust(&TlsTrust::SystemRoots, false),
        Err(EngineError::TlsTrust("the TLS transport is not available"))
    );
}

#[test]
fn only_system_roots_on_a_platform_verifier_need_the_callback() {
    let files = TlsTrust::CaFiles(vec![PathBuf::from("ca.pem")]);
    assert_eq!(
        Verifier::for_trust(&TlsTrust::SystemRoots, true),
        Verifier::Platform
    );
    assert_eq!(
        Verifier::for_trust(&TlsTrust::SystemRoots, false),
        Verifier::Anchors
    );
    assert_eq!(Verifier::for_trust(&files, true), Verifier::Anchors);
    assert_eq!(Verifier::for_trust(&files, false), Verifier::Anchors);
}

#[test]
fn the_platform_callback_goes_on_every_tls_context_that_exists() {
    let context = Some(NonNull::<ffi::Tls>::dangling());
    assert_eq!(Verifier::Platform.at_start(context), Ok(context));
    assert_eq!(Verifier::Platform.at_start(None), Ok(None));
    assert_eq!(Verifier::Platform.after_rebuild(context), context);
    assert_eq!(Verifier::Platform.after_rebuild(context), context);
    assert_eq!(Verifier::Platform.after_rebuild(None), None);
}

#[test]
fn loaded_anchors_need_a_context_at_start_and_nothing_after_a_rebuild() {
    let context = Some(NonNull::<ffi::Tls>::dangling());
    assert_eq!(Verifier::Anchors.at_start(context), Ok(context));
    assert_eq!(
        Verifier::Anchors.at_start(None),
        Err(EngineError::TlsTrust("the TLS transport is not available"))
    );
    assert_eq!(Verifier::Anchors.after_rebuild(context), None);
    assert_eq!(Verifier::Anchors.after_rebuild(None), None);
}

#[test]
fn a_tls_server_without_an_installed_anchor_is_refused() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let ip = host_ip();
    let identity = Identity::new(&scratch, ip);

    let (server, saw) = identity.serve(ip);
    let (engine, mut events) =
        SipEngine::start(verifying(&scratch, TlsTrust::SystemRoots)).expect("engine start");
    block_on(async {
        let id = engine
            .register_account(tls_account(server))
            .expect("queued")
            .await
            .expect("created");
        let seen = until(&mut events, |event| {
            matches!(
                event,
                EngineEvent::Registration {
                    state: RegistrationState::Registered | RegistrationState::Failed { .. },
                    ..
                }
            )
        })
        .await;
        let Some(EngineEvent::Registration {
            account,
            state: RegistrationState::Failed { reason, .. },
        }) = seen.last()
        else {
            panic!("{seen:?}");
        };
        assert_eq!(*account, id);
        assert_eq!(*reason, RegistrationFailure::TlsVerification);
        engine.shutdown().await;
    });
    assert_eq!(
        first(&saw),
        ServerSaw::Refused(rustls::Error::AlertReceived(AlertDescription::UnknownCA))
    );
    drop(engine);

    let (server, saw) = identity.serve(ip);
    let trusted = TlsTrust::CaFiles(vec![identity.authority.clone()]);
    let (engine, _events) = SipEngine::start(verifying(&scratch, trusted)).expect("engine start");
    block_on(async {
        engine
            .register_account(tls_account(server))
            .expect("queued")
            .await
            .expect("created");
        let request = first(&saw);
        assert!(
            matches!(&request, ServerSaw::Request(bytes) if bytes.starts_with(b"REGISTER ")),
            "{request:?}"
        );
        engine.shutdown().await;
    });
}
