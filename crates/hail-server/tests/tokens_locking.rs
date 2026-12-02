mod common;
mod tokens_support;

use std::time::Duration;

use hail_proto::Secret;
use hail_proto::auth::{AuthorizationCodeGrant, ClientId, RefreshTokenGrant};
use hail_proto::client::ClientInfo;
use hail_server::store::{StoreError, devices};
use hail_server::tokens::{GrantError, TokenError};
use tokens_support::{DESKTOP_CLIENT, Harness};
use uuid::Uuid;

const ROUNDS: usize = 300;
const LIMIT: Duration = Duration::from_secs(20);

fn deadlocked(error: &StoreError) -> bool {
    matches!(error, StoreError::Rejected { code } if code == "40P01")
}

fn check_grant<T>(
    round: usize,
    what: &str,
    result: Result<Result<T, GrantError>, tokio::time::error::Elapsed>,
) {
    match result {
        Err(_) => panic!("round {round}: {what} hung"),
        Ok(Ok(_)) | Ok(Err(GrantError::Rejected(_))) => {}
        Ok(Err(GrantError::Failed(TokenError::Store(error)))) if deadlocked(&error) => {
            panic!("round {round}: {what} deadlocked")
        }
        Ok(Err(error)) => panic!("round {round}: {what} failed: {error}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn refresh_relogin_and_device_revocation_never_deadlock() {
    let harness = Harness::new(16).await;
    let ada = harness.user("ada@own.test").await;
    let info = ClientInfo::parse(DESKTOP_CLIENT).unwrap();
    for round in 0..ROUNDS {
        let signed_in = harness.sign_in(ada, None).await;
        let device = signed_in.device_id.clone().unwrap();
        let device_id = Uuid::parse_str(&device).unwrap();
        let (code, verifier) = harness.code(ada, "hail-desktop", Some(&device), None).await;
        let relogin = AuthorizationCodeGrant {
            client_id: ClientId::Desktop,
            code,
            code_verifier: Secret::new(verifier),
            redirect_uri: None,
        };
        let refresh = RefreshTokenGrant {
            client_id: ClientId::Desktop,
            refresh_token: Secret::new(signed_in.refresh),
        };
        let (refreshed, relogged, revoked) = tokio::join!(
            tokio::time::timeout(LIMIT, harness.tokens.refresh(&refresh, Some(&info))),
            tokio::time::timeout(LIMIT, harness.tokens.exchange_code(&relogin, Some(&info))),
            tokio::time::timeout(
                LIMIT,
                devices::revoke(&harness.pool, &harness.scope, device_id)
            ),
        );
        check_grant(round, "refresh", refreshed);
        check_grant(round, "re-login", relogged);
        match revoked {
            Err(_) => panic!("round {round}: device revocation hung"),
            Ok(Err(error)) if deadlocked(&error) => {
                panic!("round {round}: device revocation deadlocked")
            }
            Ok(result) => {
                result.unwrap();
            }
        }
    }
    harness.finish().await;
}
