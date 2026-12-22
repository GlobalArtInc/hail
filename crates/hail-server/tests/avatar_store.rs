mod common;
mod isolation_support;

use common::TestDb;
use hail_server::store::StoreError;
use hail_server::store::avatars::{self, NewUpload, Sources};
use isolation_support::own_organisation;
use sqlx::PgPool;
use uuid::Uuid;

const GRAVATAR: &str = "g0123456789abcdef";
const UPLOADED: &str = "h0123456789abcdef";
const PICTURE: &[u8] = b"\xff\xd8\xffuploaded\xff\xd9";

async fn rows(pool: &PgPool, user: Uuid) -> Vec<(String, String)> {
    sqlx::query_as("select source, version from user_avatar where user_id = $1 order by source")
        .bind(user)
        .fetch_all(pool)
        .await
        .unwrap()
}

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

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn only_the_uploaded_picture_is_read_written_and_cleared() {
    let (database, pool) = TestDb::migrated().await;
    let (scope, user) = own_organisation(&pool).await;
    sqlx::query(
        "insert into user_avatar (org_id, user_id, source, image, version) \
         values ($1, $2, 'gravatar', $3, $4)",
    )
    .bind(scope.org_id())
    .bind(user.id)
    .bind(b"\xff\xd8\xffgravatar\xff\xd9".to_vec())
    .bind(GRAVATAR)
    .execute(&pool)
    .await
    .unwrap();
    let mut connection = pool.acquire().await.unwrap();
    let ids = [user.id];
    assert!(
        avatars::tokens(&pool, &scope, &ids, Sources::UploadsThenGravatar)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        avatars::token(&pool, &scope, user.id, Sources::UploadsThenGravatar)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        avatars::for_active_user(&pool, &scope, user.id, Sources::UploadsThenGravatar)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        avatars::upload_for_user(&pool, &scope, user.id)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        avatars::tag_for_active_user(&pool, &scope, user.id, Sources::UploadsThenGravatar)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        avatars::upload_tag_for_user(&pool, &scope, user.id)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        avatars::upload_version(&mut connection, &scope, user.id)
            .await
            .unwrap(),
        None
    );
    assert!(
        !avatars::clear_upload(&mut connection, &scope, user.id)
            .await
            .unwrap()
    );

    let upload = NewUpload {
        image: PICTURE,
        version: UPLOADED,
        updated_by: user.id,
    };
    avatars::set_upload(&mut connection, &scope, user.id, &upload)
        .await
        .unwrap();
    let tokens = avatars::tokens(&pool, &scope, &ids, Sources::UploadsThenGravatar)
        .await
        .unwrap();
    assert_eq!(tokens.get(&user.id).map(String::as_str), Some(UPLOADED));
    let stored = avatars::upload_for_user(&pool, &scope, user.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (stored.version.as_str(), stored.image.as_slice()),
        (UPLOADED, PICTURE)
    );
    assert_eq!(
        avatars::upload_tag_for_user(&pool, &scope, user.id)
            .await
            .unwrap()
            .map(|tag| tag.version)
            .as_deref(),
        Some(UPLOADED)
    );
    assert_eq!(
        rows(&pool, user.id).await,
        [
            ("gravatar".to_owned(), GRAVATAR.to_owned()),
            ("upload".to_owned(), UPLOADED.to_owned())
        ]
    );
    assert!(
        avatars::clear_upload(&mut connection, &scope, user.id)
            .await
            .unwrap()
    );
    assert_eq!(
        rows(&pool, user.id).await,
        [("gravatar".to_owned(), GRAVATAR.to_owned())]
    );

    avatars::set_upload(&mut connection, &scope, user.id, &upload)
        .await
        .unwrap();
    sqlx::query("delete from app_user where org_id = $1 and id = $2")
        .bind(scope.org_id())
        .bind(user.id)
        .execute(&mut *connection)
        .await
        .unwrap();
    assert!(rows(&pool, user.id).await.is_empty());
    drop(connection);
    pool.close().await;
    database.drop_database().await;
}
