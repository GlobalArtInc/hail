mod common;

use common::TestDb;
use common::secrets::{KEK_A, KEK_B, KEK_C, assert_no_key_material, flip_byte, kek_id, store};
use hail_server::secrets::{KekUsage, SecretError, SecretRef, SecretStore};
use hail_server::store::{self, OrgScope};
use sqlx::{AssertSqlSafe, PgPool};
use uuid::Uuid;

const PASSWORD: &[u8] = b"pbx-password-4d1e";

async fn scope(pool: &PgPool) -> OrgScope {
    store::ensure_single_organisation(pool, "Own", "own")
        .await
        .unwrap()
}

async fn two_scopes(pool: &PgPool) -> (OrgScope, OrgScope) {
    let first = scope(pool).await;
    sqlx::query("update organisation set id = $1, slug = 'other' where id = $2")
        .bind(Uuid::now_v7())
        .bind(first.org_id())
        .execute(pool)
        .await
        .unwrap();
    let second = OrgScope::single(pool).await.unwrap();
    sqlx::query("insert into organisation (id, name, slug) values ($1, 'Own', 'own')")
        .bind(first.org_id())
        .execute(pool)
        .await
        .unwrap();
    (first, second)
}

fn unauthentic<T>(result: Result<T, SecretError>) -> bool {
    matches!(result, Err(SecretError::Authentication))
}

fn not_found<T>(result: Result<T, SecretError>) -> bool {
    matches!(result, Err(SecretError::NotFound))
}

async fn columns(pool: &PgPool, reference: &SecretRef) -> [Vec<u8>; 4] {
    let row: (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) = sqlx::query_as(
        "select wrapped_dek, dek_nonce, ciphertext, nonce from secret where id = $1",
    )
    .bind(reference.as_uuid())
    .fetch_one(pool)
    .await
    .unwrap();
    [row.0, row.1, row.2, row.3]
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn secrets_round_trip_and_disappear_on_delete() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    let secrets = store(&pool, KEK_A, &[]);
    let reference = secrets.put(&scope, "sip_account", PASSWORD).await.unwrap();
    assert_eq!(&*secrets.get(&scope, &reference).await.unwrap(), PASSWORD);
    for column in columns(&pool, &reference).await {
        assert!(!column.windows(PASSWORD.len()).any(|part| part == PASSWORD));
    }
    secrets
        .replace(&scope, &reference, b"changed at the pbx")
        .await
        .unwrap();
    assert_eq!(
        &*secrets.get(&scope, &reference).await.unwrap(),
        b"changed at the pbx"
    );
    secrets.delete(&scope, &reference).await.unwrap();
    assert!(not_found(secrets.get(&scope, &reference).await));
    assert!(not_found(
        secrets.replace(&scope, &reference, PASSWORD).await
    ));
    assert!(not_found(secrets.delete(&scope, &reference).await));
    let unknown: SecretRef = Uuid::now_v7().to_string().parse().unwrap();
    assert!(not_found(secrets.get(&scope, &unknown).await));
    assert!(matches!(
        secrets.put(&scope, "SIP account", PASSWORD).await,
        Err(SecretError::InvalidPurpose)
    ));
    assert!(matches!(
        secrets
            .put(&scope, "sip_account", &vec![7; 64 * 1024 + 1])
            .await,
        Err(SecretError::TooLarge)
    ));
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn another_organisation_neither_sees_nor_can_adopt_a_secret() {
    let (database, pool) = TestDb::migrated().await;
    let (own, other) = two_scopes(&pool).await;
    let secrets = store(&pool, KEK_A, &[]);
    let reference = secrets.put(&own, "sip_account", PASSWORD).await.unwrap();
    assert!(not_found(secrets.get(&other, &reference).await));
    assert!(not_found(secrets.replace(&other, &reference, b"x").await));
    assert!(not_found(secrets.delete(&other, &reference).await));
    sqlx::query(
        "insert into secret (org_id, id, purpose, kek_id, wrapped_dek, dek_nonce, ciphertext, nonce) \
         select $1, id, purpose, kek_id, wrapped_dek, dek_nonce, ciphertext, nonce from secret where id = $2",
    )
    .bind(other.org_id())
    .bind(reference.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    assert!(unauthentic(secrets.get(&other, &reference).await));
    assert_eq!(&*secrets.get(&own, &reference).await.unwrap(), PASSWORD);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn altered_relabelled_or_swapped_rows_fail_authentication() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    let secrets = store(&pool, KEK_A, &[KEK_B]);
    let first = secrets.put(&scope, "sip_account", PASSWORD).await.unwrap();
    let second = secrets.put(&scope, "sip_account", b"other").await.unwrap();
    let id = first.as_uuid();
    for column in ["wrapped_dek", "dek_nonce", "ciphertext", "nonce"] {
        for index in ["0", &format!("octet_length({column}) - 1")] {
            flip_byte(&pool, id, column, index).await;
            assert!(unauthentic(secrets.get(&scope, &first).await), "{column}");
            flip_byte(&pool, id, column, index).await;
        }
    }
    assert_eq!(&*secrets.get(&scope, &first).await.unwrap(), PASSWORD);
    let other = second.as_uuid();
    let edits = [
        "purpose = 'signing_key'".to_owned(),
        format!("kek_id = '{}'", kek_id(KEK_B)),
        format!(
            "(ciphertext, nonce) = (select ciphertext, nonce from secret where id = '{other}')"
        ),
        format!(
            "(kek_id, wrapped_dek, dek_nonce, ciphertext, nonce) = (select kek_id, wrapped_dek, \
             dek_nonce, ciphertext, nonce from secret where id = '{other}')"
        ),
    ];
    sqlx::query("create table original as select * from secret")
        .execute(&pool)
        .await
        .unwrap();
    for edit in edits {
        sqlx::query(AssertSqlSafe(format!(
            "update secret set {edit} where id = $1"
        )))
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
        assert!(unauthentic(secrets.get(&scope, &first).await), "{edit}");
        sqlx::query(
            "update secret s set purpose = o.purpose, kek_id = o.kek_id, wrapped_dek = o.wrapped_dek, \
             dek_nonce = o.dek_nonce, ciphertext = o.ciphertext, nonce = o.nonce \
             from original o where s.org_id = o.org_id and s.id = o.id",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(&*secrets.get(&scope, &first).await.unwrap(), PASSWORD);
    }
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn every_write_draws_fresh_nonces_and_a_fresh_wrapping() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    let secrets = store(&pool, KEK_A, &[]);
    let first = secrets.put(&scope, "sip_account", PASSWORD).await.unwrap();
    let second = secrets.put(&scope, "sip_account", PASSWORD).await.unwrap();
    let [wrapped, dek_nonce, ciphertext, nonce] = columns(&pool, &first).await;
    let other = columns(&pool, &second).await;
    assert_ne!(nonce, dek_nonce);
    for (left, right) in [&wrapped, &dek_nonce, &ciphertext, &nonce]
        .into_iter()
        .zip(other.iter())
    {
        assert_ne!(left, right);
    }
    secrets.replace(&scope, &first, PASSWORD).await.unwrap();
    let replaced = columns(&pool, &first).await;
    for (left, right) in [&wrapped, &dek_nonce, &ciphertext, &nonce]
        .into_iter()
        .zip(replaced.iter())
    {
        assert_ne!(left, right);
    }
    assert_eq!(&*secrets.get(&scope, &first).await.unwrap(), PASSWORD);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_start_check_fails_closed_on_missing_or_mismatched_keys() {
    let (database, pool) = TestDb::migrated().await;
    assert_eq!(store(&pool, KEK_B, &[]).verify().await.unwrap(), Vec::new());
    let scope = scope(&pool).await;
    let reference = store(&pool, KEK_A, &[])
        .put(&scope, "signing_key", PASSWORD)
        .await
        .unwrap();
    store(&pool, KEK_C, &[])
        .put(&scope, "signing_key", PASSWORD)
        .await
        .unwrap();
    let error = store(&pool, KEK_B, &[]).verify().await.unwrap_err();
    let printed = format!("{error} {error:?}");
    assert!(printed.contains(&kek_id(KEK_A)), "{printed}");
    assert!(printed.contains(&kek_id(KEK_C)), "{printed}");
    assert_no_key_material(&printed);
    assert!(matches!(error, SecretError::KeyUnavailable { .. }));
    let mut expected: Vec<KekUsage> = [KEK_A, KEK_C]
        .iter()
        .map(|key| KekUsage {
            kek_id: kek_id(key).parse().unwrap(),
            secrets: 1,
        })
        .collect();
    expected.sort_by(|left, right| left.kek_id.cmp(&right.kek_id));
    let usage = store(&pool, KEK_B, &[KEK_A, KEK_C]).verify().await.unwrap();
    assert_eq!(usage, expected);
    flip_byte(&pool, reference.as_uuid(), "wrapped_dek", "5").await;
    assert!(matches!(
        store(&pool, KEK_A, &[KEK_C]).verify().await,
        Err(SecretError::KeyMismatch { .. })
    ));
    pool.close().await;
    database.drop_database().await;
}
