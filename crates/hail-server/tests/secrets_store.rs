mod common;

use common::TestDb;
use common::secrets::{
    KEK_A, KEK_B, KEK_C, assert_no_key_material, flip_byte, kek_id, scope, store, two_scopes,
};
use hail_server::secrets::{
    FailedRow, KekUsage, PURPOSE_SIGNING_KEY as KEY, PURPOSE_SIP_ACCOUNT as SIP, RowProblem,
    SecretError, SecretRef, SecretStore,
};
use sqlx::{AssertSqlSafe, PgPool};
use uuid::Uuid;

const PASSWORD: &[u8] = b"pbx-password-4d1e";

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
    let reference = secrets.put(&scope, SIP, PASSWORD).await.unwrap();
    assert_eq!(
        &*secrets.get(&scope, SIP, &reference).await.unwrap(),
        PASSWORD
    );
    for column in columns(&pool, &reference).await {
        assert!(!column.windows(PASSWORD.len()).any(|part| part == PASSWORD));
    }
    secrets
        .replace(&scope, SIP, &reference, b"changed at the pbx")
        .await
        .unwrap();
    assert_eq!(
        &*secrets.get(&scope, SIP, &reference).await.unwrap(),
        b"changed at the pbx"
    );
    secrets.delete(&scope, SIP, &reference).await.unwrap();
    assert!(not_found(secrets.get(&scope, SIP, &reference).await));
    assert!(not_found(
        secrets.replace(&scope, SIP, &reference, PASSWORD).await
    ));
    assert!(not_found(secrets.delete(&scope, SIP, &reference).await));
    let unknown: SecretRef = Uuid::now_v7().to_string().parse().unwrap();
    assert!(not_found(secrets.get(&scope, SIP, &unknown).await));
    for bad in ["SIP account", ""] {
        assert!(matches!(
            secrets.put(&scope, bad, PASSWORD).await,
            Err(SecretError::InvalidPurpose)
        ));
        assert!(matches!(
            secrets.get(&scope, bad, &unknown).await,
            Err(SecretError::InvalidPurpose)
        ));
    }
    assert!(matches!(
        secrets.put(&scope, SIP, &vec![7; 64 * 1024 + 1]).await,
        Err(SecretError::TooLarge)
    ));
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_secret_is_reachable_only_under_its_own_purpose() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    let secrets = store(&pool, KEK_A, &[]);
    let signing = secrets.put(&scope, KEY, PASSWORD).await.unwrap();
    let before = columns(&pool, &signing).await;
    assert!(not_found(secrets.get(&scope, SIP, &signing).await));
    assert!(not_found(
        secrets.replace(&scope, SIP, &signing, b"x").await
    ));
    assert!(not_found(secrets.delete(&scope, SIP, &signing).await));
    assert_eq!(columns(&pool, &signing).await, before);
    assert_eq!(
        &*secrets.get(&scope, KEY, &signing).await.unwrap(),
        PASSWORD
    );
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn another_organisation_neither_sees_nor_can_adopt_a_secret() {
    let (database, pool) = TestDb::migrated().await;
    let (own, other) = two_scopes(&pool).await;
    let secrets = store(&pool, KEK_A, &[]);
    let reference = secrets.put(&own, SIP, PASSWORD).await.unwrap();
    assert!(not_found(secrets.get(&other, SIP, &reference).await));
    assert!(not_found(
        secrets.replace(&other, SIP, &reference, b"x").await
    ));
    assert!(not_found(secrets.delete(&other, SIP, &reference).await));
    sqlx::query(
        "insert into secret (org_id, id, purpose, kek_id, wrapped_dek, dek_nonce, ciphertext, nonce) \
         select $1, id, purpose, kek_id, wrapped_dek, dek_nonce, ciphertext, nonce from secret where id = $2",
    )
    .bind(other.org_id())
    .bind(reference.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    assert!(unauthentic(secrets.get(&other, SIP, &reference).await));
    assert_eq!(
        &*secrets.get(&own, SIP, &reference).await.unwrap(),
        PASSWORD
    );
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn altered_relabelled_or_swapped_rows_fail_authentication() {
    let (database, pool) = TestDb::migrated().await;
    let scope = scope(&pool).await;
    let secrets = store(&pool, KEK_A, &[KEK_B]);
    let first = secrets.put(&scope, SIP, PASSWORD).await.unwrap();
    let second = secrets.put(&scope, SIP, b"other").await.unwrap();
    let id = first.as_uuid();
    for column in ["wrapped_dek", "dek_nonce", "ciphertext", "nonce"] {
        for index in ["0", &format!("octet_length({column}) - 1")] {
            flip_byte(&pool, id, column, index).await;
            assert!(
                unauthentic(secrets.get(&scope, SIP, &first).await),
                "{column}"
            );
            flip_byte(&pool, id, column, index).await;
        }
    }
    assert_eq!(&*secrets.get(&scope, SIP, &first).await.unwrap(), PASSWORD);
    let other = second.as_uuid();
    let edits = [
        ("purpose = 'signing_key'".to_owned(), KEY),
        (format!("kek_id = '{}'", kek_id(KEK_B)), SIP),
        (
            format!(
                "(ciphertext, nonce) = (select ciphertext, nonce from secret where id = '{other}')"
            ),
            SIP,
        ),
        (
            format!(
                "(kek_id, wrapped_dek, dek_nonce, ciphertext, nonce) = (select kek_id, wrapped_dek, \
                 dek_nonce, ciphertext, nonce from secret where id = '{other}')"
            ),
            SIP,
        ),
    ];
    sqlx::query("create table original as select * from secret")
        .execute(&pool)
        .await
        .unwrap();
    for (edit, purpose) in edits {
        sqlx::query(AssertSqlSafe(format!(
            "update secret set {edit} where id = $1"
        )))
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
        assert!(
            unauthentic(secrets.get(&scope, purpose, &first).await),
            "{edit}"
        );
        sqlx::query(
            "update secret s set purpose = o.purpose, kek_id = o.kek_id, wrapped_dek = o.wrapped_dek, \
             dek_nonce = o.dek_nonce, ciphertext = o.ciphertext, nonce = o.nonce \
             from original o where s.org_id = o.org_id and s.id = o.id",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(&*secrets.get(&scope, SIP, &first).await.unwrap(), PASSWORD);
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
    let first = secrets.put(&scope, SIP, PASSWORD).await.unwrap();
    let second = secrets.put(&scope, SIP, PASSWORD).await.unwrap();
    let [wrapped, dek_nonce, ciphertext, nonce] = columns(&pool, &first).await;
    let other = columns(&pool, &second).await;
    assert_ne!(nonce, dek_nonce);
    for (left, right) in [&wrapped, &dek_nonce, &ciphertext, &nonce]
        .into_iter()
        .zip(other.iter())
    {
        assert_ne!(left, right);
    }
    secrets
        .replace(&scope, SIP, &first, PASSWORD)
        .await
        .unwrap();
    let replaced = columns(&pool, &first).await;
    for (left, right) in [&wrapped, &dek_nonce, &ciphertext, &nonce]
        .into_iter()
        .zip(replaced.iter())
    {
        assert_ne!(left, right);
    }
    assert_eq!(&*secrets.get(&scope, SIP, &first).await.unwrap(), PASSWORD);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_start_check_fails_closed_and_names_damaged_rows() {
    let (database, pool) = TestDb::migrated().await;
    assert_eq!(store(&pool, KEK_B, &[]).verify().await.unwrap(), Vec::new());
    let scope = scope(&pool).await;
    let old = store(&pool, KEK_A, &[]);
    let mut references = Vec::new();
    for _ in 0..4 {
        references.push(old.put(&scope, KEY, PASSWORD).await.unwrap());
    }
    store(&pool, KEK_C, &[])
        .put(&scope, SIP, PASSWORD)
        .await
        .unwrap();
    let error = store(&pool, KEK_B, &[]).verify().await.unwrap_err();
    let printed = format!("{error} {error:?}");
    assert!(printed.contains(&kek_id(KEK_A)) && printed.contains(&kek_id(KEK_C)));
    assert_no_key_material(&printed);
    assert!(matches!(error, SecretError::KeyUnavailable { .. }));
    let mut expected: Vec<KekUsage> = [(KEK_A, 4), (KEK_C, 1)]
        .iter()
        .map(|(key, secrets)| KekUsage {
            kek_id: kek_id(key).parse().unwrap(),
            secrets: *secrets,
        })
        .collect();
    expected.sort_by(|left, right| left.kek_id.cmp(&right.kek_id));
    let both = store(&pool, KEK_B, &[KEK_A, KEK_C]);
    assert_eq!(both.verify().await.unwrap(), expected);

    let mut ordered: Vec<Uuid> = references.iter().map(SecretRef::as_uuid).collect();
    ordered.sort();
    flip_byte(&pool, ordered[2], "ciphertext", "3").await;
    let error = both.verify().await.unwrap_err();
    let printed = error.to_string();
    assert_eq!(
        error_rows(error),
        vec![FailedRow {
            org_id: scope.org_id(),
            secret_id: ordered[2],
            problem: RowProblem::Damaged(kek_id(KEK_A).parse().unwrap()),
        }]
    );
    assert!(printed.contains(&format!("{}/{}", scope.org_id(), ordered[2])));
    assert!(printed.contains("damaged") && !printed.contains("does not open"));
    pool.close().await;
    database.drop_database().await;
}

fn error_rows(error: SecretError) -> Vec<FailedRow> {
    match error {
        SecretError::FailedRows { rows } => rows,
        other => panic!("expected failed rows, got {other}"),
    }
}
