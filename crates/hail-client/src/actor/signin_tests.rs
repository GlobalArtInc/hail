use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use hail_core::auth::{
    ChallengeProgress, SecretKey, SecretKind, SecretStore, SecretStoreError, Session,
};
use hail_core::history::HistoryAccount;
use hail_proto::Secret;
use hail_proto::discovery::Issuer;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use super::session_end::end_signed_in;
use super::session_end_tests::{calls, record};
use super::signin::Outcome;
use super::tests::{Harness, WAIT};
use super::{SessionState, Work};
use crate::error::ErrorCode;
use crate::session::{self, Stored};
use crate::wire::ServerWire;

pub(super) struct Fake {
    pub(super) issuer: String,
    pub(super) revokes: AtomicUsize,
    pub(super) revoke_delay_ms: AtomicU64,
    pub(super) ended: AtomicBool,
}

async fn document(State(fake): State<Arc<Fake>>) -> axum::Json<Value> {
    axum::Json(json!({
        "issuer": fake.issuer,
        "name": "Fake Org",
        "api": [1],
        "min_client_version": "1.0.0",
        "auth_methods": [
            { "id": "local", "type": "password", "label": "Password", "flow": "challenge" }
        ],
        "endpoints": {
            "authorize": "/oauth/authorize",
            "token": "/oauth/token",
            "challenge": "/oauth/challenge",
            "revoke": "/oauth/revoke"
        }
    }))
}

async fn challenge() -> axum::Json<Value> {
    axum::Json(json!({ "status": "code", "authorization_code": "code-1" }))
}

async fn token(State(fake): State<Arc<Fake>>, body: String) -> Response {
    if fake.ended.load(Ordering::SeqCst) && body.contains("grant_type=refresh_token") {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "invalid_grant" })),
        )
            .into_response();
    }
    axum::Json(json!({
        "access_token": "access-1",
        "token_type": "Bearer",
        "expires_in": 600,
        "refresh_token": "refresh-abandoned",
        "device_id": "device-1"
    }))
    .into_response()
}

async fn profile(State(fake): State<Arc<Fake>>) -> StatusCode {
    if fake.ended.load(Ordering::SeqCst) {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn revoke(State(fake): State<Arc<Fake>>) -> StatusCode {
    fake.revokes.fetch_add(1, Ordering::SeqCst);
    let delay = fake.revoke_delay_ms.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(delay)).await;
    StatusCode::OK
}

pub(super) async fn serve() -> Arc<Fake> {
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .unwrap();
    let fake = Arc::new(Fake {
        issuer: format!("http://{}", listener.local_addr().unwrap()),
        revokes: AtomicUsize::new(0),
        revoke_delay_ms: AtomicU64::new(0),
        ended: AtomicBool::new(false),
    });
    let app = Router::new()
        .route("/.well-known/hail", get(document))
        .route("/oauth/challenge", post(challenge))
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke))
        .route("/api/v1/me/profile", get(profile))
        .with_state(Arc::clone(&fake));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    fake
}

pub(super) async fn finished_sign_in(harness: &Harness, issuer: &str) -> Session {
    let server = harness.actor.auth.discover(issuer).await.unwrap();
    let mut signin = harness.actor.auth.challenge(&server, "local").unwrap();
    match signin.begin().await.unwrap() {
        ChallengeProgress::SignedIn(session) => session,
        other => panic!("the fake server did not sign in: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_sign_in_that_finished_is_signed_out_unless_a_session_runs() {
    let fake = serve().await;
    let mut harness = Harness::start().await;
    let issuer: Issuer = fake.issuer.parse().unwrap();
    let key = SecretKey::new(SecretKind::RefreshToken, &issuer);

    harness.actor.session = SessionState::SignedIn {
        server: ServerWire {
            domain: "127.0.0.1".to_owned(),
            name: "Fake Org".to_owned(),
            dev_mode: false,
        },
        issuer: issuer.clone(),
    };
    let kept = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.discard(Outcome::Browsed(Ok(kept)));
    assert!(harness.actor.work.is_empty());
    assert!(harness.secrets.load(&key).unwrap().is_some());

    harness.actor.session = SessionState::None;
    let abandoned = finished_sign_in(&harness, &fake.issuer).await;
    harness.actor.discard(Outcome::Browsed(Ok(abandoned)));
    let joined = tokio::time::timeout(WAIT, harness.actor.work.join_next())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(joined, Ok(Work::Ended)));
    assert_eq!(fake.revokes.load(Ordering::SeqCst), 1);
    assert!(harness.secrets.load(&key).unwrap().is_none());
    harness.stop().await;
}

struct Locked;

impl SecretStore for Locked {
    fn load(&self, _: &SecretKey) -> Result<Option<Secret>, SecretStoreError> {
        Ok(None)
    }

    fn save(&self, _: &SecretKey, _: &Secret) -> Result<(), SecretStoreError> {
        Ok(())
    }

    fn delete(&self, _: &SecretKey) -> Result<(), SecretStoreError> {
        Err(SecretStoreError::Locked)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_out_that_cannot_delete_the_token_keeps_the_stored_session() {
    let harness = Harness::start().await;
    let core = Arc::clone(&harness.actor.core);
    let settings = core.settings();
    let issuer: Issuer = "https://hail.example".parse().unwrap();
    session::remember(&settings, &issuer).await.unwrap();

    let failed = end_signed_in(None, Arc::clone(&core), Arc::new(Locked), issuer.clone()).await;
    assert!(matches!(
        failed,
        Work::SignedOut {
            outcome: Err(ErrorCode::Failed),
            kept: true,
            ..
        }
    ));
    assert!(matches!(
        session::stored(&settings).await,
        Stored::Issuer(stored) if stored == issuer
    ));

    record(
        &harness,
        1,
        HistoryAccount::provisioned(issuer.as_str(), "first"),
    )
    .await;
    let store: Arc<dyn SecretStore> = harness.secrets.clone();
    let ended = end_signed_in(None, core, store, issuer).await;
    assert!(matches!(
        ended,
        Work::SignedOut {
            outcome: Ok(_),
            kept: false,
            ..
        }
    ));
    assert!(matches!(session::stored(&settings).await, Stored::None));
    assert!(calls(&harness).await.is_empty());
    harness.stop().await;
}
