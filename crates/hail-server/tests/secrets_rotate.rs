mod common;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use common::TestDb;
use common::secrets::{
    KEK_A, KEK_B, KEK_C, flip_byte, kek_id, kek_ids, scope, store, two_scopes, wait_for_backends,
};
use hail_server::secrets::{
    FailedRow, PURPOSE_SIP_ACCOUNT as SIP, PgSecretStore, ROTATE_LOCK, RotateReport, RowProblem,
    SecretError, SecretRef, SecretStore,
};
use hail_server::store::OrgScope;
use sqlx::{Connection, PgExecutor, PgPool};
use uuid::Uuid;

const BATCH: NonZeroU32 = NonZeroU32::new(2).unwrap();

type Stored = (String, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>);

async fn rotate(secrets: &PgSecretStore) -> Result<RotateReport, SecretError> {
    tokio::time::timeout(Duration::from_secs(30), secrets.rotate(BATCH))
        .await
        .expect("rotation did not finish in time")
}

fn clean(rewrapped: u64) -> RotateReport {
    RotateReport {
        rewrapped,
        failed: Vec::new(),
        remaining: 0,
    }
}

async fn seed(secrets: &PgSecretStore, scope: &OrgScope, count: u8) -> Vec<SecretRef> {
    let mut references = Vec::new();
    for index in 0..count {
        references.push(secrets.put(scope, SIP, &[index; 20]).await.unwrap());
    }
    references
}

async fn assert_readable(secrets: &PgSecretStore, scope: &OrgScope, references: &[SecretRef]) {
    for (index, reference) in (0_u8..).zip(references) {
        assert_eq!(
            &*secrets.get(scope, SIP, reference).await.unwrap(),
            &[index; 20]
        );
    }
}

async fn data_columns(pool: &PgPool) -> Vec<(Uuid, Vec<u8>, Vec<u8>, Vec<u8>)> {
    sqlx::query_as("select id, ciphertext, nonce, dek_nonce from secret order by org_id, id")
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn stored(pool: &PgPool, id: Uuid) -> Stored {
    sqlx::query_as(
        "select kek_id, wrapped_dek, dek_nonce, ciphertext, nonce from secret where id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn restore<'c>(db: impl PgExecutor<'c>, id: Uuid, row: &Stored) {
    sqlx::query(
        "update secret set kek_id = $2, wrapped_dek = $3, dek_nonce = $4, ciphertext = $5, nonce = $6 \
         where id = $1",
    )
    .bind(id)
    .bind(&row.0)
    .bind(&row.1)
    .bind(&row.2)
    .bind(&row.3)
    .bind(&row.4)
    .execute(db)
    .await
    .unwrap();
}

async fn prepared_write(
    pool: &PgPool,
    writer: &PgSecretStore,
    scope: &OrgScope,
    reference: &SecretRef,
    plaintext: &[u8],
) -> Stored {
    let original = stored(pool, reference.as_uuid()).await;
    writer
        .replace(scope, SIP, reference, plaintext)
        .await
        .unwrap();
    let written = stored(pool, reference.as_uuid()).await;
    restore(pool, reference.as_uuid(), &original).await;
    written
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn rotate_rewraps_every_row_once_and_the_old_key_is_then_unneeded() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    let references = seed(&store(&pool, KEK_A, &[]), &scope, 5).await;
    let before = data_columns(&pool).await;
    let both = store(&pool, KEK_B, &[KEK_A]);
    assert_eq!(rotate(&both).await.unwrap(), clean(5));
    assert_eq!(kek_ids(&pool).await, vec![kek_id(KEK_B); 5]);
    for (old, new) in before.iter().zip(data_columns(&pool).await) {
        assert_eq!((&old.0, &old.1, &old.2), (&new.0, &new.1, &new.2));
        assert_ne!(old.3, new.3);
    }
    let new_only = store(&pool, KEK_B, &[]);
    new_only.verify().await.unwrap();
    assert_readable(&new_only, &scope, &references).await;
    assert_eq!(rotate(&both).await.unwrap(), clean(0));
    assert_eq!(rotate(&new_only).await.unwrap(), clean(0));
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn rotate_changes_nothing_when_an_old_key_is_missing() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    seed(&store(&pool, KEK_A, &[]), &scope, 3).await;
    seed(&store(&pool, KEK_C, &[]), &scope, 1).await;
    let before = data_columns(&pool).await;
    let ids_before = kek_ids(&pool).await;
    match rotate(&store(&pool, KEK_B, &[KEK_A])).await {
        Err(SecretError::KeyUnavailable { kek_ids }) => {
            assert_eq!(kek_ids, vec![kek_id(KEK_C).parse().unwrap()]);
        }
        other => panic!("expected a missing key, got {other:?}"),
    }
    assert_eq!(kek_ids(&pool).await, ids_before);
    assert_eq!(data_columns(&pool).await, before);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_damaged_row_is_skipped_and_reported_while_the_rest_rotate() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    let references = seed(&store(&pool, KEK_A, &[]), &scope, 6).await;
    let ordered: Vec<Uuid> = data_columns(&pool).await.iter().map(|row| row.0).collect();
    flip_byte(&pool, ordered[3], "wrapped_dek", "0").await;
    let both = store(&pool, KEK_B, &[KEK_A]);
    let report = rotate(&both).await.unwrap();
    assert_eq!(
        report,
        RotateReport {
            rewrapped: 5,
            failed: vec![FailedRow {
                org_id: scope.org_id(),
                secret_id: ordered[3],
                problem: RowProblem::Damaged(kek_id(KEK_A).parse().unwrap()),
            }],
            remaining: 0,
        }
    );
    let (a, b) = (kek_id(KEK_A), kek_id(KEK_B));
    let mut expected = vec![b.clone(); 6];
    expected[3] = a;
    assert_eq!(kek_ids(&pool).await, expected);
    for (index, reference) in (0_u8..).zip(&references) {
        let read = both.get(&scope, SIP, reference).await;
        if reference.as_uuid() == ordered[3] {
            assert!(matches!(read, Err(SecretError::Authentication)));
        } else {
            assert_eq!(&*read.unwrap(), &[index; 20]);
        }
    }
    flip_byte(&pool, ordered[3], "wrapped_dek", "0").await;
    assert_eq!(rotate(&both).await.unwrap(), clean(1));
    assert_eq!(kek_ids(&pool).await, vec![b; 6]);
    assert_readable(&store(&pool, KEK_B, &[]), &scope, &references).await;
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn writers_during_a_rotation_are_neither_lost_nor_reported_missing() {
    let (database, pool) = TestDb::migrated().await;
    let (first, second) = two_scopes(&pool).await;
    assert!(first.org_id() < second.org_id());
    let old = store(&pool, KEK_A, &[]);
    let both = Arc::new(store(&pool, KEK_B, &[KEK_A]));
    seed(&old, &first, 2).await;
    let late_rows = seed(&old, &second, 3).await;
    let (stale, fresh) = (late_rows[1], late_rows[2]);
    let stale_write = prepared_write(&pool, &old, &second, &stale, b"stale replica").await;
    let fresh_write = prepared_write(&pool, &both, &second, &fresh, b"fresh replica").await;

    let mut holder = database.connection().await;
    let mut transaction = holder.begin().await.unwrap();
    sqlx::query("select 1 from secret where id = any($1) for update")
        .bind(vec![stale.as_uuid(), fresh.as_uuid()])
        .execute(&mut *transaction)
        .await
        .unwrap();
    let rotation = {
        let both = both.clone();
        tokio::spawn(async move { rotate(&both).await })
    };
    wait_for_backends(&pool, "wait_event_type = 'Lock'", 1).await;
    let behind = old.put(&first, SIP, b"behind the cursor").await.unwrap();
    restore(&mut *transaction, stale.as_uuid(), &stale_write).await;
    restore(&mut *transaction, fresh.as_uuid(), &fresh_write).await;
    transaction.commit().await.unwrap();

    assert_eq!(rotation.await.unwrap().unwrap(), clean(5));
    assert_eq!(kek_ids(&pool).await, vec![kek_id(KEK_B); 6]);
    let new_only = store(&pool, KEK_B, &[]);
    for (scope, reference, plaintext) in [
        (&second, stale, b"stale replica".as_slice()),
        (&second, fresh, b"fresh replica".as_slice()),
        (&first, behind, b"behind the cursor".as_slice()),
    ] {
        assert_eq!(
            &*new_only.get(scope, SIP, &reference).await.unwrap(),
            plaintext
        );
    }
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn rotations_run_one_at_a_time() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    seed(&store(&pool, KEK_A, &[]), &scope, 4).await;
    let mut holder = database.connection().await;
    sqlx::query("select pg_advisory_lock($1)")
        .bind(ROTATE_LOCK)
        .execute(&mut holder)
        .await
        .unwrap();
    let both = Arc::new(store(&pool, KEK_B, &[KEK_A]));
    let mut runs = Vec::new();
    for _ in 0..2 {
        let both = both.clone();
        runs.push(tokio::spawn(async move { rotate(&both).await }));
    }
    let waiting = "wait_event_type = 'Lock' and query ilike '%pg_advisory_lock%'";
    wait_for_backends(&pool, waiting, 2).await;
    assert_eq!(kek_ids(&pool).await, vec![kek_id(KEK_A); 4]);
    sqlx::query("select pg_advisory_unlock($1)")
        .bind(ROTATE_LOCK)
        .execute(&mut holder)
        .await
        .unwrap();
    let mut rewrapped = Vec::new();
    for run in runs {
        rewrapped.push(run.await.unwrap().unwrap().rewrapped);
    }
    rewrapped.sort_unstable();
    assert_eq!(rewrapped, vec![0, 4]);
    assert_eq!(kek_ids(&pool).await, vec![kek_id(KEK_B); 4]);
    let free: bool = sqlx::query_scalar("select pg_try_advisory_lock($1)")
        .bind(ROTATE_LOCK)
        .fetch_one(&mut holder)
        .await
        .unwrap();
    assert!(free);
    pool.close().await;
    database.drop_database().await;
}
