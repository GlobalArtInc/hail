use hail_proto::client::ClientInfo;
use hail_proto::device::Platform;

use crate::auth::address::ServerAddress;
use crate::auth::client::Transport;
use crate::auth::discovery::{DEADLINE, resolve};
use crate::auth::error::{AuthError, TransportKind};
use crate::auth::http::Http;
use crate::auth::srv::SystemSrv;

fn client_info() -> ClientInfo {
    ClientInfo {
        app: "hail-ios".to_owned(),
        version: "1.0.0".to_owned(),
        core: "1.0.0".to_owned(),
        platform: Platform::Ios,
        caps: Vec::new(),
    }
}

async fn discover(address: &str) -> Result<(), AuthError> {
    let http = Http::new(Transport::Tls, &client_info())?;
    let address = ServerAddress::parse(address)?;
    resolve(&http, &SystemSrv, &address, DEADLINE)
        .await
        .map(|_| ())
}

#[tokio::test]
#[ignore = "needs internet access and an iOS simulator; see apps/ios/README.md"]
async fn a_public_certificate_passes_the_platform_verifier() {
    let outcome = discover("example.com").await;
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
}

#[tokio::test]
#[ignore = "needs internet access and an iOS simulator; see apps/ios/README.md"]
async fn an_expired_certificate_is_refused_by_the_platform_verifier() {
    assert_eq!(
        discover("expired.badssl.com").await,
        Err(AuthError::Transport {
            endpoint: "discovery",
            kind: TransportKind::Tls
        })
    );
}
