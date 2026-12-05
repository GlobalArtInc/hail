mod auth_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use auth_support::tls::SelfSignedServer;
use auth_support::{FakeSrv, Harness, NoBrowser, Script, lock, method};
use hail_core::auth::{
    AuthError, Availability, ServerAddress, SignInFlow, SrvLookup, SrvTarget, SystemSrv, Transport,
    TransportKind,
};
use url::Url;

fn origin(text: &str) -> ServerAddress {
    ServerAddress::Origin(Url::parse(text).unwrap())
}

#[test]
fn addresses_resolve_to_origins_or_email_domains() {
    let cases = [
        ("hail.example.com", origin("https://hail.example.com/")),
        (
            "  HAIL.Example.com:8443 ",
            origin("https://hail.example.com:8443/"),
        ),
        (
            "https://hail.example.com/console?x=1",
            origin("https://hail.example.com/"),
        ),
        ("http://127.0.0.1:9000", origin("http://127.0.0.1:9000/")),
        (
            "ada@Example.com",
            ServerAddress::Email {
                domain: "example.com".to_owned(),
            },
        ),
    ];
    for (input, expected) in cases {
        assert_eq!(ServerAddress::parse(input).unwrap(), expected, "{input}");
    }
    for refused in [
        "",
        "hail example.com",
        "https://user@evil.example",
        "ftp://hail.example.com",
        "hail.example.com/path",
        "@example.com",
        "ada@example.com:443",
        "ada@[::1]",
        "a..b",
        "hail.example.com:0",
    ] {
        assert_eq!(
            ServerAddress::parse(refused),
            Err(AuthError::InvalidAddress),
            "{refused}"
        );
    }
}

#[tokio::test]
async fn discovery_greys_out_flows_this_client_does_not_implement() {
    let script = Script {
        methods: vec![
            method("local", "challenge"),
            method("sso", "browser"),
            method("ad", "negotiate"),
            method("future", "quantum"),
        ],
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let server = harness
        .client
        .discover(&harness.server.url())
        .await
        .unwrap();
    assert_eq!(server.domain(), "127.0.0.1");
    assert!(server.dev_mode());
    let methods = server.methods();
    let summary: Vec<(Option<&str>, Availability)> = methods
        .iter()
        .map(|choice| (choice.id.as_deref(), choice.availability))
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                Some("local"),
                Availability::Available(SignInFlow::Challenge)
            ),
            (Some("sso"), Availability::Available(SignInFlow::Browser)),
            (Some("ad"), Availability::NeedsNewerVersion),
            (Some("future"), Availability::NeedsNewerVersion),
        ]
    );
    assert_eq!(methods[3].label.as_deref(), Some("future label"));
    assert_eq!(
        harness.client.challenge(&server, "future").err(),
        Some(AuthError::UnknownMethod)
    );
    assert_eq!(
        harness.client.challenge(&server, "ad").err(),
        Some(AuthError::WrongFlow)
    );
    assert_eq!(
        harness.client.browser(&server, "ad").await.err(),
        Some(AuthError::WrongFlow)
    );
}

#[tokio::test]
async fn plain_http_is_refused_unless_loopback_is_allowed_explicitly() {
    let strict = Harness::build(
        Script::default(),
        Arc::new(NoBrowser),
        FakeSrv::default(),
        Transport::Tls,
    )
    .await;
    assert_eq!(
        strict.client.discover(&strict.server.url()).await.err(),
        Some(AuthError::InsecureUrl)
    );
    assert_eq!(strict.server.fake.discovery_hits.load(Ordering::SeqCst), 0);
    let loopback = Harness::new(Script::default()).await;
    assert_eq!(
        loopback.client.discover("http://192.0.2.1").await.err(),
        Some(AuthError::InsecureUrl)
    );
}

#[tokio::test]
async fn a_document_naming_another_issuer_is_rejected() {
    let script = Script {
        issuer: Some("https://hail.example.com".to_owned()),
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    let refused = harness.client.discover(&harness.server.url()).await;
    assert!(
        matches!(refused, Err(AuthError::InvalidDiscovery(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn discovery_follows_redirects_only_within_the_allowed_schemes() {
    let target = Harness::new(Script::default()).await;
    let script = Script {
        discovery_status: 302,
        discovery_location: Some(format!("{}/.well-known/hail", target.server.url())),
        ..Script::default()
    };
    let redirecting = Harness::new(script).await;
    let server = redirecting
        .client
        .discover(&redirecting.server.url())
        .await
        .unwrap();
    assert_eq!(server.issuer().as_str(), target.server.url());

    redirecting.server.script().discovery_location =
        Some("http://hail.example.com/.well-known/hail".to_owned());
    assert_eq!(
        redirecting
            .client
            .discover(&redirecting.server.url())
            .await
            .err(),
        Some(AuthError::InsecureUrl)
    );

    redirecting.server.script().discovery_location = Some("/.well-known/hail".to_owned());
    assert_eq!(
        redirecting
            .client
            .discover(&redirecting.server.url())
            .await
            .err(),
        Some(AuthError::TooManyRedirects)
    );
    assert_eq!(
        redirecting
            .server
            .fake
            .discovery_hits
            .load(Ordering::SeqCst),
        2 + 4
    );
}

#[tokio::test]
async fn an_oversized_document_is_refused() {
    let script = Script {
        discovery_padding: 64 * 1024,
        ..Script::default()
    };
    let harness = Harness::new(script).await;
    assert_eq!(
        harness.client.discover(&harness.server.url()).await.err(),
        Some(AuthError::ResponseTooLarge {
            endpoint: "discovery"
        })
    );
}

#[tokio::test]
async fn a_certificate_the_system_does_not_trust_is_refused() {
    let tls = SelfSignedServer::start().await;
    let harness = Harness::build(
        Script::default(),
        Arc::new(NoBrowser),
        FakeSrv::default(),
        Transport::Tls,
    )
    .await;
    let refused = harness
        .client
        .discover(&format!("https://localhost:{}", tls.port))
        .await;
    assert_eq!(
        refused.err(),
        Some(AuthError::Transport {
            endpoint: "discovery",
            kind: TransportKind::Tls
        })
    );
    assert_eq!(tls.connections.load(Ordering::SeqCst), 1);
    assert_eq!(tls.handshakes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_email_address_falls_back_to_the_srv_record() {
    let tls = SelfSignedServer::start().await;
    let srv = FakeSrv {
        targets: vec![
            SrvTarget {
                priority: 20,
                weight: 0,
                port: 1,
                target: "localhost.".to_owned(),
            },
            SrvTarget {
                priority: 10,
                weight: 5,
                port: tls.port,
                target: "localhost.".to_owned(),
            },
        ],
        ..FakeSrv::default()
    };
    let harness = Harness::build(Script::default(), Arc::new(NoBrowser), srv, Transport::Tls).await;
    let refused = harness.client.discover("ada@localhost").await;
    assert_eq!(
        *lock(&harness.srv.names),
        vec!["_hail._tcp.localhost.".to_owned()]
    );
    assert!(tls.connections.load(Ordering::SeqCst) >= 1);
    assert_eq!(tls.handshakes.load(Ordering::SeqCst), 0);
    assert!(
        matches!(refused, Err(AuthError::Transport { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
#[ignore = "needs internet access: run by hand to check the system trust store and resolver"]
async fn a_public_https_host_passes_the_certificate_check_and_srv_lookups_answer() {
    let harness = Harness::build(
        Script::default(),
        Arc::new(NoBrowser),
        FakeSrv::default(),
        Transport::Tls,
    )
    .await;
    let outcome = harness.client.discover("example.com").await;
    assert!(
        matches!(
            outcome,
            Err(AuthError::UnexpectedStatus {
                endpoint: "discovery",
                ..
            })
        ),
        "{outcome:?}"
    );
    let empty = SystemSrv.lookup("_hail._tcp.example.com.").await;
    assert_eq!(empty, Ok(Vec::new()));
}
