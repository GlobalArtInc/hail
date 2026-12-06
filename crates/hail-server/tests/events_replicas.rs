mod common;
mod events_support;
mod server_support;
mod tokens_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use hail_proto::auth::ClientId;
use hail_proto::events::{CLOSE_SESSION_REVOKED, EventType};
use hail_server::config::TokenConfig;
use hail_server::events::EventSettings;
use hail_server::store::{OrgScope, events, users};
use hail_server::tokens::codes::s256_challenge;
use hail_server::tokens::{CodeParams, SystemClock, TokenService, TokenSettings};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use common::TestDb;
use common::secrets::store;
use events_support::{
    Replica, close_code, connect, kinds, next_event, publish, refused_with, silent,
};
use server_support::Server;
use tokens_support::{DESKTOP_CLIENT, Harness, form_request, revoke_form, send, verifier};

const PUBLIC_URL: &str = "http://127.0.0.1:9";

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_change_on_one_replica_reaches_a_client_on_another() {
    let h = Harness::new(4).await;
    let a = Replica::start(&h, EventSettings::default()).await;
    let b = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let bob = h.user("bob@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = b.connect(&signed.access, "").await;

    publish(&a.pool, &h.scope, EventType::DirectoryChanged, &[bob]).await;
    publish(&a.pool, &h.scope, EventType::ProfileChanged, &[ada]).await;
    let changed = next_event(&mut client).await;
    assert_eq!(changed.r#type, EventType::ProfileChanged);
    assert_eq!(changed.id, "1");
    assert!(silent(&mut client).await);

    let started = Instant::now();
    let revoke = form_request(
        "/oauth/revoke",
        &revoke_form("hail-desktop", &signed.refresh),
        Some(DESKTOP_CLIENT),
    );
    assert_eq!(send(&a.router, revoke).await.status, StatusCode::OK);
    let revoked = next_event(&mut client).await;
    assert_eq!(revoked.r#type, EventType::SessionRevoked);
    assert_eq!(revoked.id, "2");
    assert_eq!(close_code(&mut client).await, Some(CLOSE_SESSION_REVOKED));
    assert!(started.elapsed() < Duration::from_secs(5));
    refused_with(
        connect(b.address, &signed.access, "", &[], None).await,
        401,
        "invalid_token",
    );

    a.stop().await;
    b.stop().await;
    h.finish().await;
}

async fn allow_connections(database: &TestDb, allowed: bool) {
    let mut admin = PgConnection::connect(&common::admin_url()).await.unwrap();
    let name = &database.name;
    let statement = format!("alter database \"{name}\" allow_connections {allowed}");
    sqlx::query(AssertSqlSafe(statement))
        .execute(&mut admin)
        .await
        .unwrap();
    admin.close().await.unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn events_written_while_the_listener_is_down_arrive_once_it_listens_again() {
    let h = Harness::new(4).await;
    let r = Replica::start(&h, EventSettings::default()).await;
    let ada = h.user("ada@example.test").await;
    let signed = h.sign_in(ada, None).await;
    let mut client = r.connect(&signed.access, "").await;
    let mut writer = h.pool.acquire().await.unwrap();

    allow_connections(&h.database, false).await;
    let terminated: Vec<bool> = sqlx::query_scalar(
        "select pg_terminate_backend(pid, 5000) from pg_stat_activity \
         where datname = current_database() and query ilike 'listen %'",
    )
    .fetch_all(&mut *writer)
    .await
    .unwrap();
    assert_eq!(terminated, [true]);
    for kind in [EventType::ProfileChanged, EventType::DirectoryChanged] {
        events::users_changed(&mut writer, &h.scope, kind, &[ada])
            .await
            .unwrap();
    }
    allow_connections(&h.database, true).await;

    let arrived = [next_event(&mut client).await, next_event(&mut client).await];
    assert_eq!(kinds(&arrived), ["profile_changed", "directory_changed"]);
    assert!(silent(&mut client).await);
    drop(writer);
    r.stop().await;
    h.finish().await;
}

async fn post_form(port: u16, path: &str, form: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nhost: localhost\r\n\
         content-type: application/x-www-form-urlencoded\r\nhail-client: {DESKTOP_CLIENT}\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{form}",
        form.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    let status = response.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = response.split_once("\r\n\r\n").unwrap().1;
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

async fn sign_in(tokens: &TokenService, user_id: uuid::Uuid, port: u16) -> (String, String) {
    let verifier = verifier();
    let code = tokens
        .issue_code(&CodeParams {
            client_id: ClientId::from("hail-desktop"),
            user_id,
            code_challenge: s256_challenge(&verifier),
            device_id: None,
            redirect_uri: None,
        })
        .await
        .unwrap();
    let form = tokens_support::code_form("hail-desktop", &code, &verifier, None);
    let (status, body) = post_form(port, "/oauth/token", &form).await;
    assert_eq!(status, 200, "{}", body["error"]);
    let text = |name: &str| body[name].as_str().unwrap().to_owned();
    (text("access_token"), text("refresh_token"))
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn two_server_processes_share_events_and_close_streams_on_shutdown() {
    let database = TestDb::create().await;
    let env = [("HAIL_SERVER_PUBLIC_URL", PUBLIC_URL)];
    let mut a = Server::spawn(&database.url, &env);
    a.wait_until_ready().await;
    let mut b = Server::spawn(&database.url, &env);
    b.wait_until_ready().await;
    let pool = database.pool().await;
    let scope = OrgScope::single(&pool).await.unwrap();
    let tokens = TokenService::new(
        pool.clone(),
        TokenSettings::new(&PUBLIC_URL.parse().unwrap(), &TokenConfig::default()),
        Arc::new(SystemClock),
        Arc::new(store(&pool, common::TEST_KEK, &[])),
    )
    .unwrap();
    let ada = users::create(
        &pool,
        &scope,
        &users::NewUser {
            email: "ada@example.test".to_owned(),
            display_name: None,
            attributes: json!({}),
            must_change_password: false,
            dev_seeded: false,
        },
    )
    .await
    .unwrap()
    .id;
    let b_address = format!("127.0.0.1:{}", b.port).parse().unwrap();

    let (access, refresh) = sign_in(&tokens, ada, a.port).await;
    let mut revoked = connect(b_address, &access, "", &[], None).await.unwrap();
    let form = revoke_form("hail-desktop", &refresh);
    assert_eq!(post_form(a.port, "/oauth/revoke", &form).await.0, 200);
    assert_eq!(
        next_event(&mut revoked).await.r#type,
        EventType::SessionRevoked
    );
    assert_eq!(close_code(&mut revoked).await, Some(CLOSE_SESSION_REVOKED));

    let (access, _) = sign_in(&tokens, ada, a.port).await;
    let mut open = connect(b_address, &access, "", &[], None).await.unwrap();
    b.terminate();
    assert_eq!(close_code(&mut open).await, Some(1001));
    assert!(b.wait_for_exit().await.success(), "{}", b.output());

    a.terminate();
    assert!(a.wait_for_exit().await.success(), "{}", a.output());
    drop(tokens);
    pool.close().await;
    database.drop_database().await;
}
