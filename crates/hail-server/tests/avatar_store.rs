mod common;
mod isolation_support;

use common::TestDb;
use hail_server::store::StoreError;
use hail_server::store::avatars::{self, NewUpload};
use isolation_support::own_organisation;

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_table_refuses_bad_versions_and_uploads_without_an_image() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, user) = own_organisation(&pool).await;
    let insert = |source: &'static str, image: Option<Vec<u8>>, version: &'static str| {
        sqlx::query(
            "insert into user_avatar (org_id, user_id, source, image, version) \
             values ($1, $2, $3, $4, $5)",
        )
        .bind(scope.org_id())
        .bind(user.id)
        .bind(source)
        .bind(image)
        .bind(version)
        .execute(&pool)
    };
    let picture = Some(b"\xff\xd8\xff\xd9".to_vec());
    for (source, image, version) in [
        ("upload", picture.clone(), "H0123456789abcdef"),
        ("upload", picture.clone(), "h0123456789ABCDEF"),
        ("upload", picture.clone(), "h0123456789abcde"),
        ("upload", picture.clone(), "h0123456789abcdef0"),
        ("upload", picture.clone(), "x0123456789abcdef"),
        ("upload", None, "h0123456789abcdef"),
        ("upload", Some(vec![0; 262_145]), "h0123456789abcdef"),
        ("selfie", picture.clone(), "h0123456789abcdef"),
    ] {
        let error = insert(source, image, version).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23514"),
            "{source} {version}"
        );
    }
    insert("upload", Some(vec![0; 262_144]), "h0123456789abcdef")
        .await
        .unwrap();
    insert("gravatar", None, "g0123456789abcdef").await.unwrap();

    let mut connection = pool.acquire().await.unwrap();
    let refused = avatars::set_upload(
        &mut connection,
        &scope,
        user.id,
        &NewUpload {
            image: b"\xff\xd8\xff\xd9",
            version: "h123",
            updated_by: user.id,
        },
    )
    .await;
    assert!(
        matches!(refused, Err(StoreError::Invalid { .. })),
        "{refused:?}"
    );
    drop(connection);
    pool.close().await;
    database.drop_database().await;
}
