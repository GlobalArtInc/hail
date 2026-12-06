mod common;
mod isolation_support;

use common::TestDb;
use hail_server::store::{
    StoreError, admin_account_order, admin_groups, admin_user_changes, sessions,
};
use isolation_support::{fingerprint, foreign_organisation, own_organisation};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn account_order_and_role_statements_never_reach_another_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, own_user) = own_organisation(&pool).await;
    let f = foreign_organisation(&pool).await;
    sqlx::query(
        "insert into session (id, org_id, user_id, client_id, expires_at) \
         values ($1, $2, $3, 'hail-console', now() + interval '1 day')",
    )
    .bind(Uuid::now_v7())
    .bind(f.org)
    .bind(f.user)
    .execute(&pool)
    .await
    .unwrap();
    let before = fingerprint(&pool, f.org).await;
    let s = &scope;
    let mut c = pool.acquire().await.unwrap();

    assert!(
        admin_account_order::lock_user(&mut c, s, f.user)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        admin_account_order::lock_accounts(&mut c, s, &[f.account])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        admin_account_order::lock_assignments(&mut c, s, &[f.assignment])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        admin_user_changes::bump_user(&mut c, s, f.user).await,
        Err(StoreError::NotFound)
    ));
    assert!(
        admin_user_changes::current_admins(&mut c, s)
            .await
            .unwrap()
            .iter()
            .all(|(id, _)| *id == own_user.id)
    );
    assert_eq!(
        admin_user_changes::end_console_sessions(&mut c, s, f.user)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        sessions::revoke_for_user_except(&pool, s, f.user, Some(f.session))
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        sessions::revoke_for_user_except(&pool, s, f.user, None)
            .await
            .unwrap(),
        0
    );

    drop(c);
    assert_eq!(fingerprint(&pool, f.org).await, before);
    pool.close().await;
    database.drop_database().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn locking_a_group_s_lines_never_locks_another_organisation_s_lines() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, _) = own_organisation(&pool).await;
    let f = foreign_organisation(&pool).await;
    let line = Uuid::now_v7();
    sqlx::query(
        "insert into assignment (id, org_id, account_id, group_id) values ($1, $2, $3, $4)",
    )
    .bind(line)
    .bind(f.org)
    .bind(f.account)
    .bind(f.group)
    .execute(&pool)
    .await
    .unwrap();
    let before = fingerprint(&pool, f.org).await;
    let mut tx = pool.begin().await.unwrap();

    admin_groups::lock_assignments(&mut tx, &scope, f.group)
        .await
        .unwrap();
    let free: Option<Uuid> =
        sqlx::query_scalar("select id from assignment where id = $1 for update nowait")
            .bind(line)
            .fetch_optional(&pool)
            .await
            .unwrap();

    assert_eq!(free, Some(line));
    tx.rollback().await.unwrap();
    assert_eq!(fingerprint(&pool, f.org).await, before);
    pool.close().await;
    database.drop_database().await;
}
