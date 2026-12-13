use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::auth::address::ServerAddress;
use crate::auth::client::Transport;
use crate::auth::discovery::{DEADLINE, resolve};
use crate::auth::error::{AuthError, TransportKind};
use crate::auth::http::Http;
use crate::auth::srv::{SrvFuture, SrvLookup, SrvTarget};

struct Certificate {
    der: CertificateDer<'static>,
    key: Vec<u8>,
}

impl Certificate {
    fn localhost() -> Certificate {
        Certificate::for_name("localhost")
    }

    fn for_name(name: &str) -> Certificate {
        let certified = rcgen::generate_simple_self_signed(vec![name.to_owned()]).unwrap();
        Certificate {
            der: certified.cert.der().clone(),
            key: certified.signing_key.serialize_der(),
        }
    }
}

struct DocumentServer {
    port: u16,
    hits: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for DocumentServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn answer(port: u16, serves_document: bool) -> Vec<u8> {
    if !serves_document {
        return b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            .to_vec();
    }
    let document = json!({
        "issuer": format!("https://localhost:{port}"),
        "name": format!("server {port}"),
        "api": [1],
        "min_client_version": "1.0.0",
        "dev_mode": false,
        "auth_methods": [{ "id": "local", "type": "password", "label": "Local", "flow": "challenge" }],
        "endpoints": {
            "authorize": "/oauth/authorize",
            "token": "/oauth/token",
            "challenge": "/oauth/challenge",
            "revoke": "/oauth/revoke"
        }
    })
    .to_string();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{document}",
        document.len()
    )
    .into_bytes()
}

impl DocumentServer {
    async fn start(certificate: &Certificate, serves_document: bool) -> DocumentServer {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let key = PrivateKeyDer::Pkcs8(certificate.key.clone().into());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.der.clone()], key)
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        let reply = answer(port, serves_document);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let acceptor = acceptor.clone();
                let counter = Arc::clone(&counter);
                let reply = reply.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(stream).await else {
                        return;
                    };
                    let mut buffer = [0u8; 4096];
                    if tls.read(&mut buffer).await.unwrap_or(0) == 0 {
                        return;
                    }
                    counter.fetch_add(1, Ordering::SeqCst);
                    tls.write_all(&reply).await.unwrap();
                    tls.shutdown().await.unwrap();
                });
            }
        });
        DocumentServer { port, hits, task }
    }

    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    fn target(&self, priority: u16, weight: u16) -> SrvTarget {
        SrvTarget {
            priority,
            weight,
            port: self.port,
            target: "localhost.".to_owned(),
        }
    }
}

struct FixedSrv(Vec<SrvTarget>);

impl SrvLookup for FixedSrv {
    fn lookup<'a>(&'a self, _name: &'a str) -> SrvFuture<'a> {
        let targets = self.0.clone();
        Box::pin(async move { Ok(targets) })
    }
}

fn client_info() -> ClientInfo {
    ClientInfo {
        app: "hail-desktop".to_owned(),
        version: "1.0.0".to_owned(),
        core: "1.0.0".to_owned(),
        platform: Platform::Macos,
        caps: Vec::new(),
    }
}

fn email() -> ServerAddress {
    ServerAddress::Email {
        domain: "localhost".to_owned(),
    }
}

fn trusting(certificate: &Certificate) -> Http {
    Http::with_roots(
        Transport::Tls,
        &client_info(),
        vec![certificate.der.clone()],
    )
    .unwrap()
}

#[tokio::test]
async fn srv_targets_are_tried_by_priority_then_weight_over_trusted_tls() {
    let certificate = Certificate::localhost();
    let low_priority = DocumentServer::start(&certificate, true).await;
    let light = DocumentServer::start(&certificate, true).await;
    let heavy = DocumentServer::start(&certificate, true).await;
    let srv = FixedSrv(vec![
        low_priority.target(20, 100),
        light.target(10, 1),
        heavy.target(10, 5),
    ]);
    let server = resolve(&trusting(&certificate), &srv, &email(), DEADLINE)
        .await
        .unwrap();
    assert_eq!(
        server.issuer().as_str(),
        format!("https://localhost:{}", heavy.port)
    );
    assert_eq!((low_priority.hits(), light.hits(), heavy.hits()), (0, 0, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trusted_extra_root_still_needs_the_right_host_name() {
    let certificate = Certificate::for_name("other.example");
    let server = DocumentServer::start(&certificate, true).await;
    let outcome = resolve(
        &trusting(&certificate),
        &FixedSrv(vec![server.target(10, 0)]),
        &email(),
        DEADLINE,
    )
    .await;
    assert_eq!(
        outcome.err(),
        Some(AuthError::Transport {
            endpoint: "discovery",
            kind: TransportKind::Tls
        })
    );
    assert_eq!(server.hits(), 0);
}

#[tokio::test]
async fn at_most_three_srv_targets_are_tried() {
    let certificate = Certificate::localhost();
    let mut missing = Vec::new();
    for _ in 0..3 {
        missing.push(DocumentServer::start(&certificate, false).await);
    }
    let fourth = DocumentServer::start(&certificate, true).await;
    let mut targets: Vec<SrvTarget> = missing
        .iter()
        .zip(1..)
        .map(|(server, priority)| server.target(priority, 0))
        .collect();
    targets.push(fourth.target(4, 0));
    let outcome = resolve(
        &trusting(&certificate),
        &FixedSrv(targets),
        &email(),
        DEADLINE,
    )
    .await;
    assert_eq!(
        outcome.err(),
        Some(AuthError::UnexpectedStatus {
            endpoint: "discovery",
            status: 404
        })
    );
    assert!(missing.iter().all(|server| server.hits() == 1));
    assert_eq!(fourth.hits(), 0);
}

#[tokio::test]
async fn discovery_gives_up_at_its_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let held = tokio::spawn(async move {
        let mut streams = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            streams.push(stream);
        }
    });
    let http = Http::new(Transport::TlsOrLoopbackHttp, &client_info()).unwrap();
    let address = ServerAddress::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let outcome = tokio::time::timeout(
        Duration::from_secs(10),
        resolve(
            &http,
            &FixedSrv(Vec::new()),
            &address,
            Duration::from_millis(300),
        ),
    )
    .await
    .expect("discovery outlived its deadline");
    held.abort();
    assert_eq!(
        outcome.err(),
        Some(AuthError::Transport {
            endpoint: "discovery",
            kind: TransportKind::Timeout
        })
    );
}
