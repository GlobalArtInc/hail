mod common;
mod isolation_support;

use common::TestDb;
use hail_proto::profile::CredentialMode;
use hail_server::store::assignments::AssignmentTarget;
use hail_server::store::sip_admin_accounts::{AccountChange, AccountFilter};
use hail_server::store::{
    StoreError, admin_idempotency, sip_admin_accounts, sip_admin_assignments, sip_admin_servers,
};
use isolation_support::{fingerprint, foreign_organisation, own_organisation, sip_server};

macro_rules! not_found {
    ($call:expr) => {
        let result = $call;
        assert!(
            matches!(result, Err(StoreError::NotFound)),
            "{}: {result:?}",
            stringify!($call)
        );
    };
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn admin_sip_statements_never_reach_another_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, own_user) = own_organisation(&pool).await;
    let f = foreign_organisation(&pool).await;
    let before = fingerprint(&pool, f.org).await;
    let mode = CredentialMode::Static;
    let server = sip_server("pbx.own.test");

    assert!(
        sip_admin_servers::find(&pool, &scope, f.server)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        sip_admin_servers::lock(&pool, &scope, f.server, true)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        sip_admin_servers::lock(&pool, &scope, f.server, false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        sip_admin_servers::page(&pool, &scope, None, 100)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(sip_admin_servers::count(&pool, &scope).await.unwrap(), 0);
    not_found!(sip_admin_servers::replace(&pool, &scope, f.server, &server, mode).await);
    assert_eq!(
        sip_admin_servers::readdress_accounts(&pool, &scope, f.server, "x.test")
            .await
            .unwrap(),
        0
    );
    not_found!(sip_admin_servers::delete(&pool, &scope, f.server).await);

    let filter = AccountFilter::default();
    assert!(
        sip_admin_accounts::find(&pool, &scope, f.account)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        sip_admin_accounts::revision(&pool, &scope, f.account)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        sip_admin_accounts::lock(&pool, &scope, f.account)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        sip_admin_accounts::page(&pool, &scope, &filter, None, 100)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        sip_admin_accounts::count(&pool, &scope, &filter)
            .await
            .unwrap(),
        0
    );
    let change = AccountChange {
        sip_server_id: f.server,
        aor: "sip:1@x.test".to_owned(),
        auth_user: "1".to_owned(),
        display_name: "x".to_owned(),
        call_display: None,
        credential_mode: mode,
    };
    not_found!(sip_admin_accounts::change(&pool, &scope, f.account, &change, Some("x")).await);
    not_found!(sip_admin_accounts::bump(&pool, &scope, f.account).await);
    not_found!(sip_admin_accounts::delete(&pool, &scope, f.account).await);
    assert!(matches!(
        sip_admin_accounts::insert(&pool, &scope, &change, "x").await,
        Err(StoreError::Reference { .. })
    ));

    let own_target = AssignmentTarget::User(own_user.id);
    assert!(
        sip_admin_assignments::account_of(&pool, &scope, f.assignment)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        sip_admin_assignments::lock(&pool, &scope, f.assignment, f.account)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        sip_admin_assignments::views_for_accounts(&pool, &scope, &[f.account])
            .await
            .unwrap()
            .is_empty()
    );
    not_found!(sip_admin_assignments::view(&pool, &scope, f.assignment).await);
    not_found!(sip_admin_assignments::set_position(&pool, &scope, f.assignment, 9).await);
    not_found!(sip_admin_assignments::delete(&pool, &scope, f.assignment).await);
    assert_eq!(
        sip_admin_assignments::next_position(&pool, &scope, AssignmentTarget::User(f.user))
            .await
            .unwrap(),
        1
    );
    assert!(matches!(
        sip_admin_assignments::insert(&pool, &scope, f.account, own_target, 1).await,
        Err(StoreError::Reference { .. })
    ));
    assert!(matches!(
        admin_idempotency::purge_expired(&pool, &scope, 100).await,
        Ok(0)
    ));

    assert_eq!(fingerprint(&pool, f.org).await, before);
    pool.close().await;
    database.drop_database().await;
}
