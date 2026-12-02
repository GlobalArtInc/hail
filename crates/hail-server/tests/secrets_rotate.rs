mod common;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use common::TestDb;
use common::secrets::{KEK_A, KEK_B, KEK_C, flip_byte, kek_id, kek_ids, store, wait_for_backends};
use hail_server::secrets::{PgSecretStore, ROTATE_LOCK, SecretError, SecretRef, SecretStore};
use hail_server::store::{self, OrgScope};
use sqlx::PgPool;
use uuid::Uuid;

const BATCH: NonZeroU32 = NonZeroU32::new(2).unwrap();

async fn rotate(secrets: &PgSecretStore) -> Result<u64, SecretError> {
    tokio::time::timeout(Duration::from_secs(30), secrets.rotate(BATCH))
        .await
        .expect("rotation did not finish in time")
}

async fn seed(pool: &PgPool, secrets: &PgSecretStore, count: u8) -> (OrgScope, Vec<SecretRef>) {
    let scope = store::ensure_single_organisation(pool, "Own", "own")
        .await
        .unwrap();
    let mut references = Vec::new();
    for index in 0..count {
        references.push(
            secrets
                .put(&scope, "sip_account", &[index; 20])
                .await
                .unwrap(),
        );
    }
    (scope, references)
}

async fn assert_readable(secrets: &PgSecretStore, scope: &OrgScope, references: &[SecretRef]) {
    for (index, reference) in (0_u8..).zip(references) {
        assert_eq!(&*secrets.get(scope, reference).await.unwrap(), &[index; 20]);
    }
}

async fn data_columns(pool: &PgPool) -> Vec<(Uuid, Vec<u8>, Vec<u8>, Vec<u8>)> {
    sqlx::query_as("select id, ciphertext, nonce, dek_nonce from secret order by org_id, id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn rotate_rewraps_every_row_once_and_the_old_key_is_then_unneeded() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, references) = seed(&pool, &store(&pool, KEK_A, &[]), 5).await;
    let before = data_columns(&pool).await;
    let both = store(&pool, KEK_B, &[KEK_A]);
    assert_eq!(rotate(&both).await.unwrap(), 5);
    assert_eq!(kek_ids(&pool).await, vec![kek_id(KEK_B); 5]);
    for (old, new) in before.iter().zip(data_columns(&pool).await) {
        assert_eq!((&old.0, &old.1, &old.2), (&new.0, &new.1, &new.2));
        assert_ne!(old.3, new.3);
    }
    let new_only = store(&pool, KEK_B, &[]);
    new_only.verify().await.unwrap();
    assert_readable(&new_only, &scope, &references).await;
    assert_eq!(rotate(&both).await.unwrap(), 0);
    assert_eq!(rotate(&new_only).await.unwrap(), 0);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn rotate_changes_nothing_when_an_old_key_is_missing() {
    let (database, pool) = TestDb::migrated().await;
    seed(&pool, &store(&pool, KEK_A, &[]), 3).await;
    seed(&pool, &store(&pool, KEK_C, &[]), 1).await;
    let before = data_columns(&pool).await;
    let ids_before = kek_ids(&pool).await;
    let error = rotate(&store(&pool, KEK_B, &[KEK_A])).await.unwrap_err();
    match error {
        SecretError::KeyUnavailable { kek_ids } => {
            assert_eq!(kek_ids, vec![kek_id(KEK_C).parse().unwrap()]);
        }
        other => panic!("expected a missing key, got {other}"),
    }
    assert_eq!(kek_ids(&pool).await, ids_before);
    assert_eq!(data_columns(&pool).await, before);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_interrupted_rotation_stays_readable_and_a_rerun_finishes() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, references) = seed(&pool, &store(&pool, KEK_A, &[]), 6).await;
    let ordered: Vec<Uuid> = data_columns(&pool).await.iter().map(|row| row.0).collect();
    flip_byte(&pool, ordered[3], "wrapped_dek", "0").await;
    let both = store(&pool, KEK_B, &[KEK_A]);
    assert!(matches!(
        rotate(&both).await,
        Err(SecretError::Authentication)
    ));
    let (a, b) = (kek_id(KEK_A), kek_id(KEK_B));
    assert_eq!(
        kek_ids(&pool).await,
        vec![b.clone(), b.clone(), a.clone(), a.clone(), a.clone(), a]
    );
    for (index, reference) in (0_u8..).zip(&references) {
        let read = both.get(&scope, reference).await;
        if reference.as_uuid() == ordered[3] {
            assert!(matches!(read, Err(SecretError::Authentication)));
        } else {
            assert_eq!(&*read.unwrap(), &[index; 20]);
        }
    }
    flip_byte(&pool, ordered[3], "wrapped_dek", "0").await;
    assert_eq!(rotate(&both).await.unwrap(), 4);
    assert_eq!(kek_ids(&pool).await, vec![b; 6]);
    assert_readable(&store(&pool, KEK_B, &[]), &scope, &references).await;
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn rotations_run_one_at_a_time() {
    let (database, pool) = TestDb::migrated().await;
    seed(&pool, &store(&pool, KEK_A, &[]), 4).await;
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
        rewrapped.push(run.await.unwrap().unwrap());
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
