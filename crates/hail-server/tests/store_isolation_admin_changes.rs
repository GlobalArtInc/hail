mod common;
mod isolation_support;

use common::TestDb;
use hail_server::store::{StoreError, admin_account_order, admin_user_changes, sessions};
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
