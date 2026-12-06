mod common;
mod isolation_support;

use common::TestDb;
use hail_server::store::idempotency::RequestKey;
use hail_server::store::{
    StoreError, admin_devices, admin_groups, admin_users, audit_query, groups, idempotency,
};
use isolation_support::{FOREIGN_FAILURE_KEY, fingerprint, foreign_organisation, own_organisation};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn admin_store_functions_ignore_another_organisation() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, own_user) = own_organisation(&pool).await;
    let own_group = groups::create(&pool, &scope, "own staff", groups::GroupSource::Local)
        .await
        .unwrap();
    let f = foreign_organisation(&pool).await;
    let key = Uuid::now_v7();
    sqlx::query(
        "insert into idempotency_record (org_id, session_id, route, key, fingerprint, status, \
         response, created_at) values ($1, $2, 'POST /users', $3, decode(repeat('0f', 32), 'hex'), \
         201, '{}', now())",
    )
    .bind(f.org)
    .bind(f.session)
    .bind(key)
    .execute(&pool)
    .await
    .unwrap();
    let before = fingerprint(&pool, f.org).await;
    let s = &scope;
    let now = OffsetDateTime::now_utc();
    let filter = admin_users::UserFilter::default();
    let mut c = pool.acquire().await.unwrap();

    assert!(admin_users::find(&pool, s, f.user).await.unwrap().is_none());
    let listed = admin_users::list(&pool, s, &filter, None, 100)
        .await
        .unwrap();
    assert!(listed.iter().all(|user| user.id == own_user.id));
    assert_eq!(admin_users::count(&pool, s, &filter).await.unwrap(), 1);
    assert!(
        admin_users::groups_of(&pool, s, &[f.user])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        admin_users::accounts(&pool, s, f.user)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        admin_users::lock(&mut c, s, f.user)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        admin_users::lock_admins(&mut c, s)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        admin_users::lock_password(&mut c, s, f.user)
            .await
            .unwrap()
            .is_none()
    );
    admin_users::set_password_must_change(&mut c, s, f.user, true)
        .await
        .unwrap();
    assert!(matches!(
        admin_users::set_status(
            &mut c,
            s,
            f.user,
            hail_server::store::users::UserStatus::Disabled
        )
        .await,
        Err(StoreError::NotFound)
    ));
    let signed_out = admin_users::sign_out_everywhere(&mut c, s, f.user, own_user.id)
        .await
        .unwrap();
    assert_eq!((signed_out.devices, signed_out.sessions), (0, 0));
    assert!(
        admin_users::counters(&pool, s, &[FOREIGN_FAILURE_KEY])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        admin_users::locked_counters(&pool, s, now - Duration::days(30))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        admin_users::emails(&pool, s)
            .await
            .unwrap()
            .iter()
            .all(|(id, _)| *id == own_user.id)
    );

    let devices = admin_devices::DeviceFilter::default();
    assert!(
        admin_devices::find(&pool, s, f.device)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        admin_devices::list(&pool, s, &devices, None, 100)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(admin_devices::count(&pool, s, &devices).await.unwrap(), 0);
    assert!(
        admin_devices::of_user(&pool, s, f.user)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        admin_devices::revoke(&mut c, s, f.device, own_user.id)
            .await
            .unwrap(),
        admin_devices::Revocation::Missing
    );

    assert!(
        admin_groups::find(&pool, s, f.group)
            .await
            .unwrap()
            .is_none()
    );
    let listed = admin_groups::list(&pool, s, None, None, 100).await.unwrap();
    assert!(listed.iter().all(|group| group.id == own_group.id));
    assert!(
        admin_groups::lock(&mut c, s, f.group)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        admin_groups::lines(&pool, s, f.group)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        admin_groups::members(&pool, s, f.group, None, None, 100)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        admin_groups::count_members(&pool, s, f.group, None)
            .await
            .unwrap(),
        0
    );
    assert!(
        admin_groups::add_member(&mut c, s, f.group, own_user.id)
            .await
            .is_err()
    );
    assert!(
        admin_groups::add_member(&mut c, s, own_group.id, f.user)
            .await
            .is_err()
    );
    assert!(
        !admin_groups::remove_member(&mut c, s, f.group, f.user)
            .await
            .unwrap()
    );
    assert!(!admin_groups::user_exists(&pool, s, f.user).await.unwrap());

    let events = audit_query::page(&pool, s, &audit_query::AuditFilter::default(), None, 100)
        .await
        .unwrap();
    assert!(events.iter().all(|event| event.action != "other.event"));
    audit_query::purge_older_than(&pool, s, std::time::Duration::from_secs(31 * 86_400))
        .await
        .unwrap();

    let request = RequestKey {
        session_id: f.session,
        route: "POST /users",
        key,
    };
    assert!(
        idempotency::find(&pool, s, request, now - Duration::days(1))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        idempotency::claim(&mut c, s, request, &[1; 32], now, now - Duration::days(1))
            .await
            .is_err()
    );
    assert!(
        idempotency::complete(&mut c, s, request, 201, &json!({}))
            .await
            .is_err()
    );
    idempotency::purge_before(&pool, s, now + Duration::days(1))
        .await
        .unwrap();

    drop(c);
    assert_eq!(fingerprint(&pool, f.org).await, before);
    pool.close().await;
    database.drop_database().await;
}
