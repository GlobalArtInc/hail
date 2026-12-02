mod common;

use common::TestDb;
use hail_server::store::refresh_families::{RotateOutcome, TokenHash};
use hail_server::store::{self, OrgScope, StoreError, devices, refresh_families, sessions, users};
use serde_json::json;
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

const ROUNDS: u8 = 60;

struct Fixture {
    database: TestDb,
    pool: PgPool,
    scope: OrgScope,
}

impl Fixture {
    async fn new(connections: u32) -> Fixture {
        let (database, setup) = TestDb::migrated().await;
        setup.close().await;
        let pool = database.wide_pool(connections).await;
        let scope = store::ensure_single_organisation(&pool, "Own", "own")
            .await
            .unwrap();
        Fixture {
            database,
            pool,
            scope,
        }
    }

    async fn user(&self, round: u8) -> Uuid {
        let user = users::NewUser {
            email: format!("user{round}@own.test"),
            display_name: None,
            attributes: json!({}),
            must_change_password: false,
            dev_seeded: false,
        };
        users::create(&self.pool, &self.scope, &user)
            .await
            .unwrap()
            .id
    }

    async fn device(&self, user_id: Uuid) -> Uuid {
        let device = devices::NewDevice {
            user_id,
            client_id: "hail-desktop".to_owned(),
            platform: "macos".to_owned(),
            app_version: "1.0.0".to_owned(),
            core_version: "1.0.0".to_owned(),
            model: None,
            os_version: None,
        };
        devices::create(&self.pool, &self.scope, &device)
            .await
            .unwrap()
            .id
    }

    async fn count(&self, sql: &'static str, id: Uuid) -> i64 {
        sqlx::query_scalar(sql)
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn finish(self) {
        self.pool.close().await;
        self.database.drop_database().await;
    }
}

fn app_session(user_id: Uuid, device_id: Uuid) -> sessions::NewSession {
    sessions::NewSession {
        user_id,
        device_id: Some(device_id),
        client_id: "hail-desktop".to_owned(),
        expires_at: OffsetDateTime::now_utc() + Duration::days(30),
    }
}

fn hash(round: u8, kind: u8) -> TokenHash {
    let mut hash = [0; 32];
    hash[0] = round;
    hash[1] = kind;
    hash
}

fn created_or_inactive<T>(result: &Result<T, StoreError>) -> bool {
    matches!(result, Ok(_) | Err(StoreError::Inactive))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn parallel_sessions_on_one_device_leave_exactly_one_live() {
    let fixture = Fixture::new(12).await;
    let user_id = fixture.user(0).await;
    let device_id = fixture.device(user_id).await;
    let mut tasks = Vec::new();
    for _ in 0..12 {
        let pool = fixture.pool.clone();
        let scope = fixture.scope.clone();
        tasks.push(tokio::spawn(async move {
            sessions::create(&pool, &scope, &app_session(user_id, device_id)).await
        }));
    }
    for task in tasks {
        let result = task.await.unwrap();
        assert!(result.is_ok(), "{result:?}");
    }
    let live = fixture
        .count(
            "select count(*) from session where device_id = $1 and revoked_at is null",
            device_id,
        )
        .await;
    assert_eq!(live, 1);
    let second_live = sqlx::query(
        "insert into session (id, org_id, user_id, device_id, client_id, expires_at) \
         values ($1, $2, $3, $4, 'hail-desktop', now() + interval '1 day')",
    )
    .bind(Uuid::now_v7())
    .bind(fixture.scope.org_id())
    .bind(user_id)
    .bind(device_id)
    .execute(&fixture.pool)
    .await
    .unwrap_err();
    assert_eq!(
        second_live
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("23505")
    );
    fixture.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn revoked_devices_keep_no_live_session() {
    let fixture = Fixture::new(4).await;
    let user_id = fixture.user(0).await;
    for _ in 0..ROUNDS {
        let device_id = fixture.device(user_id).await;
        let (pool, scope) = (fixture.pool.clone(), fixture.scope.clone());
        let create = tokio::spawn(async move {
            sessions::create(&pool, &scope, &app_session(user_id, device_id)).await
        });
        let (pool, scope) = (fixture.pool.clone(), fixture.scope.clone());
        let revoke = tokio::spawn(async move { devices::revoke(&pool, &scope, device_id).await });
        let created = create.await.unwrap();
        let revoked = revoke.await.unwrap();
        assert!(created_or_inactive(&created), "{created:?}");
        assert!(revoked.is_ok(), "{revoked:?}");
        let live = fixture
            .count(
                "select count(*) from session where device_id = $1 and revoked_at is null",
                device_id,
            )
            .await;
        assert_eq!(live, 0);
    }
    fixture.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn disabled_users_keep_no_live_session() {
    let fixture = Fixture::new(4).await;
    for round in 0..ROUNDS {
        let user_id = fixture.user(round).await;
        let device_id = fixture.device(user_id).await;
        let (pool, scope) = (fixture.pool.clone(), fixture.scope.clone());
        let create = tokio::spawn(async move {
            sessions::create(&pool, &scope, &app_session(user_id, device_id)).await
        });
        let (pool, scope) = (fixture.pool.clone(), fixture.scope.clone());
        let disable = tokio::spawn(async move { users::disable(&pool, &scope, user_id).await });
        let created = create.await.unwrap();
        let disabled = disable.await.unwrap();
        assert!(created_or_inactive(&created), "{created:?}");
        assert!(disabled.is_ok(), "{disabled:?}");
        let live = fixture
            .count(
                "select count(*) from session where user_id = $1 and revoked_at is null",
                user_id,
            )
            .await;
        assert_eq!(live, 0);
    }
    fixture.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn revoked_sessions_keep_no_live_refresh_family() {
    let fixture = Fixture::new(4).await;
    let user_id = fixture.user(0).await;
    for round in 0..ROUNDS {
        let device_id = fixture.device(user_id).await;
        let session = sessions::create(
            &fixture.pool,
            &fixture.scope,
            &app_session(user_id, device_id),
        )
        .await
        .unwrap();
        let (pool, scope) = (fixture.pool.clone(), fixture.scope.clone());
        let create = tokio::spawn(async move {
            refresh_families::create(&pool, &scope, session.id, &hash(round, 1)).await
        });
        let (pool, scope) = (fixture.pool.clone(), fixture.scope.clone());
        let revoke = tokio::spawn(async move { devices::revoke(&pool, &scope, device_id).await });
        let created = create.await.unwrap();
        let revoked = revoke.await.unwrap();
        assert!(created_or_inactive(&created), "{created:?}");
        assert!(revoked.is_ok(), "{revoked:?}");
        let live = fixture
            .count(
                "select count(*) from refresh_family where session_id = $1 and revoked_at is null",
                session.id,
            )
            .await;
        assert_eq!(live, 0);
    }
    fixture.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn one_refresh_token_rotates_once_under_parallel_use() {
    let fixture = Fixture::new(4).await;
    let user_id = fixture.user(0).await;
    for round in 0..ROUNDS {
        let device_id = fixture.device(user_id).await;
        let session = sessions::create(
            &fixture.pool,
            &fixture.scope,
            &app_session(user_id, device_id),
        )
        .await
        .unwrap();
        refresh_families::create(&fixture.pool, &fixture.scope, session.id, &hash(round, 1))
            .await
            .unwrap();
        let mut tasks = Vec::new();
        for kind in [2, 3] {
            let (pool, scope) = (fixture.pool.clone(), fixture.scope.clone());
            tasks.push(tokio::spawn(async move {
                refresh_families::rotate(&pool, &scope, &hash(round, 1), &hash(round, kind)).await
            }));
        }
        let mut outcomes = Vec::new();
        for task in tasks {
            outcomes.push(task.await.unwrap().unwrap());
        }
        let rotated = outcomes
            .iter()
            .filter(|outcome| matches!(outcome, RotateOutcome::Rotated { .. }))
            .count();
        assert_eq!(rotated, 1, "{outcomes:?}");
        assert!(
            outcomes.iter().all(|outcome| matches!(
                outcome,
                RotateOutcome::Rotated { .. }
                    | RotateOutcome::ReuseDetected { .. }
                    | RotateOutcome::Unknown
            )),
            "{outcomes:?}"
        );
    }
    fixture.finish().await;
}
