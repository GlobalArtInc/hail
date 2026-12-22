use std::collections::HashMap;
use std::fmt;

use sqlx::{PgConnection, PgExecutor};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{OrgScope, StoreError};

macro_rules! email_sha256 {
    () => {
        concat!(
            "encode(sha256(convert_to(translate(btrim(u.email, ",
            "' ' || chr(9) || chr(10) || chr(11) || chr(12) || chr(13)), ",
            "'ABCDEFGHIJKLMNOPQRSTUVWXYZ', 'abcdefghijklmnopqrstuvwxyz'), 'UTF8')), 'hex')"
        )
    };
}

macro_rules! gravatar_version {
    ($hash:literal) => {
        concat!("'g' || left(", $hash, ", 16)")
    };
}

macro_rules! no_upload {
    () => {
        concat!(
            "not exists (select 1 from user_avatar up where up.org_id = u.org_id ",
            "and up.user_id = u.id and up.source = 'upload')"
        )
    };
}

macro_rules! chosen {
    () => {
        concat!(
            "from app_user u ",
            "left join user_avatar up on up.org_id = u.org_id and up.user_id = u.id ",
            "and up.source = 'upload' ",
            "left join user_avatar g on $3::boolean and up.user_id is null ",
            "and g.org_id = u.org_id and g.user_id = u.id and g.source = 'gravatar' ",
            "and g.image is not null and g.email_sha256 = ",
            email_sha256!(),
            " "
        )
    };
}

macro_rules! picked {
    () => {
        "(up.user_id is not null or g.user_id is not null)"
    };
}

macro_rules! chosen_tag {
    () => {
        concat!(
            "select coalesce(up.version, g.version) as version, ",
            "up.user_id is not null as uploaded, ",
            "coalesce(up.version, g.etag, g.version) as etag"
        )
    };
}

macro_rules! chosen_picture {
    () => {
        concat!(chosen_tag!(), ", coalesce(up.image, g.image) as image ")
    };
}

macro_rules! gravatar_due {
    () => {
        concat!(
            "((g.failed_at is not null and g.failed_at <= $3) ",
            "or (g.failed_at is null and (g.checked_at <= $4 ",
            "or g.email_sha256 is distinct from ",
            email_sha256!(),
            ")))"
        )
    };
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sources {
    #[default]
    Uploads,
    UploadsThenGravatar,
}

impl Sources {
    pub fn for_apps(gravatar: bool) -> Sources {
        if gravatar {
            Sources::UploadsThenGravatar
        } else {
            Sources::Uploads
        }
    }

    fn gravatar(self) -> bool {
        self == Sources::UploadsThenGravatar
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarSource {
    Upload,
    Gravatar,
}

impl AvatarSource {
    fn of(uploaded: bool) -> AvatarSource {
        if uploaded {
            AvatarSource::Upload
        } else {
            AvatarSource::Gravatar
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarTag {
    pub version: String,
    pub source: AvatarSource,
    pub etag: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct StoredAvatar {
    pub version: String,
    pub source: AvatarSource,
    pub etag: String,
    pub image: Vec<u8>,
}

impl StoredAvatar {
    pub fn tag(&self) -> AvatarTag {
        AvatarTag {
            version: self.version.clone(),
            source: self.source,
            etag: self.etag.clone(),
        }
    }
}

impl fmt::Debug for StoredAvatar {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredAvatar")
            .field("version", &self.version)
            .field("source", &self.source)
            .field("etag", &self.etag)
            .field("size", &self.image.len())
            .finish()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NewUpload<'a> {
    pub image: &'a [u8],
    pub version: &'a str,
    pub updated_by: Uuid,
}

impl fmt::Debug for NewUpload<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NewUpload")
            .field("version", &self.version)
            .field("size", &self.image.len())
            .field("updated_by", &self.updated_by)
            .finish()
    }
}

pub async fn tokens<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_ids: &[Uuid],
    sources: Sources,
) -> Result<HashMap<Uuid, String>, StoreError> {
    if user_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(Uuid, String)> = sqlx::query_as(concat!(
        "select u.id, coalesce(up.version, g.version) ",
        chosen!(),
        "where u.org_id = $1 and u.id = any($2) and ",
        picked!()
    ))
    .bind(scope.org_id())
    .bind(user_ids)
    .bind(sources.gravatar())
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

pub async fn token<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    sources: Sources,
) -> Result<Option<String>, StoreError> {
    let mut found = tokens(db, scope, std::slice::from_ref(&user_id), sources).await?;
    Ok(found.remove(&user_id))
}

fn tag_of((version, uploaded, etag): (String, bool, String)) -> AvatarTag {
    AvatarTag {
        version,
        source: AvatarSource::of(uploaded),
        etag,
    }
}

fn picture_of((version, uploaded, etag, image): (String, bool, String, Vec<u8>)) -> StoredAvatar {
    StoredAvatar {
        version,
        source: AvatarSource::of(uploaded),
        etag,
        image,
    }
}

pub async fn tag_for_active_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    sources: Sources,
) -> Result<Option<AvatarTag>, StoreError> {
    let row: Option<(String, bool, String)> = sqlx::query_as(concat!(
        chosen_tag!(),
        " ",
        chosen!(),
        "where u.org_id = $1 and u.id = $2 and u.status = 'active' and ",
        picked!()
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .bind(sources.gravatar())
    .fetch_optional(db)
    .await?;
    Ok(row.map(tag_of))
}

pub async fn for_active_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    sources: Sources,
) -> Result<Option<StoredAvatar>, StoreError> {
    let row: Option<(String, bool, String, Vec<u8>)> = sqlx::query_as(concat!(
        chosen_picture!(),
        chosen!(),
        "where u.org_id = $1 and u.id = $2 and u.status = 'active' and ",
        picked!()
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .bind(sources.gravatar())
    .fetch_optional(db)
    .await?;
    Ok(row.map(picture_of))
}

pub async fn tag_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
    sources: Sources,
) -> Result<Option<AvatarTag>, StoreError> {
    let row: Option<(String, bool, String)> = sqlx::query_as(concat!(
        chosen_tag!(),
        " ",
        chosen!(),
        "where u.org_id = $1 and u.id = $2 and ",
        picked!()
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .bind(sources.gravatar())
    .fetch_optional(db)
    .await?;
    Ok(row.map(tag_of))
}

pub async fn upload_tag_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<AvatarTag>, StoreError> {
    tag_for_user(db, scope, user_id, Sources::Uploads).await
}

pub async fn upload_for_user<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<StoredAvatar>, StoreError> {
    let row: Option<(String, bool, String, Vec<u8>)> = sqlx::query_as(concat!(
        chosen_picture!(),
        chosen!(),
        "where u.org_id = $1 and u.id = $2 and ",
        picked!()
    ))
    .bind(scope.org_id())
    .bind(user_id)
    .bind(Sources::Uploads.gravatar())
    .fetch_optional(db)
    .await?;
    Ok(row.map(picture_of))
}

pub async fn upload_version(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar(
        "select version from user_avatar \
         where org_id = $1 and user_id = $2 and source = 'upload'",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .fetch_optional(&mut *connection)
    .await?)
}

pub async fn set_upload(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
    upload: &NewUpload<'_>,
) -> Result<(), StoreError> {
    sqlx::query(
        "insert into user_avatar (org_id, user_id, source, image, version, updated_by, checked_at) \
         values ($1, $2, 'upload', $3, $4, $5, clock_timestamp()) \
         on conflict (org_id, user_id, source) do update set image = excluded.image, \
         version = excluded.version, updated_by = excluded.updated_by, \
         checked_at = excluded.checked_at",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .bind(upload.image)
    .bind(upload.version)
    .bind(upload.updated_by)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

pub async fn clear_upload(
    connection: &mut PgConnection,
    scope: &OrgScope,
    user_id: Uuid,
) -> Result<bool, StoreError> {
    let result = sqlx::query(
        "delete from user_avatar where org_id = $1 and user_id = $2 and source = 'upload'",
    )
    .bind(scope.org_id())
    .bind(user_id)
    .execute(&mut *connection)
    .await?;
    Ok(result.rows_affected() > 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GravatarCutoffs {
    pub retry_failed_until: OffsetDateTime,
    pub refresh_checked_until: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GravatarDue {
    pub user_id: Uuid,
    pub stored: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct GravatarClaim {
    pub user_id: Uuid,
    pub email_sha256: String,
    pub claimed_at: OffsetDateTime,
}

impl fmt::Debug for GravatarClaim {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GravatarClaim")
            .field("user_id", &self.user_id)
            .field("claimed_at", &self.claimed_at)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
pub enum GravatarAnswer<'a> {
    Picture { image: &'a [u8], digest: &'a str },
    Absent,
    Refused,
    Failed,
}

pub async fn gravatar_due<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    cutoffs: &GravatarCutoffs,
    limit: i64,
) -> Result<Vec<GravatarDue>, StoreError> {
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(concat!(
        "select u.id, g.user_id is not null as stored from app_user u ",
        "left join user_avatar g on g.org_id = u.org_id and g.user_id = u.id ",
        "and g.source = 'gravatar' ",
        "where u.org_id = $1 and u.status = 'active' and ",
        no_upload!(),
        " and (g.user_id is null or ",
        gravatar_due!(),
        ") order by g.user_id is not null, u.id limit $2"
    ))
    .bind(scope.org_id())
    .bind(limit)
    .bind(cutoffs.retry_failed_until)
    .bind(cutoffs.refresh_checked_until)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(user_id, stored)| GravatarDue { user_id, stored })
        .collect())
}

pub async fn claim_gravatar<'c>(
    db: impl PgExecutor<'c>,
    scope: &OrgScope,
    due: GravatarDue,
    cutoffs: &GravatarCutoffs,
    now: OffsetDateTime,
) -> Result<Option<GravatarClaim>, StoreError> {
    let row: Option<(Option<String>, Option<OffsetDateTime>)> = if due.stored {
        sqlx::query_as(concat!(
            "update user_avatar g set failed_at = $5 from app_user u ",
            "where g.org_id = $1 and g.user_id = $2 and g.source = 'gravatar' ",
            "and u.org_id = g.org_id and u.id = g.user_id and u.status = 'active' and ",
            no_upload!(),
            " and ",
            gravatar_due!(),
            " returning ",
            email_sha256!(),
            ", g.failed_at"
        ))
        .bind(scope.org_id())
        .bind(due.user_id)
        .bind(cutoffs.retry_failed_until)
        .bind(cutoffs.refresh_checked_until)
        .bind(now)
        .fetch_optional(db)
        .await?
    } else {
        sqlx::query_as(concat!(
            "insert into user_avatar ",
            "(org_id, user_id, source, version, email_sha256, checked_at, failed_at) ",
            "select u.org_id, u.id, 'gravatar', ",
            gravatar_version!("h.hash"),
            ", h.hash, $3, $3 from app_user u cross join lateral (select ",
            email_sha256!(),
            " as hash) h where u.org_id = $1 and u.id = $2 and u.status = 'active' and ",
            no_upload!(),
            " on conflict (org_id, user_id, source) do nothing returning email_sha256, failed_at"
        ))
        .bind(scope.org_id())
        .bind(due.user_id)
        .bind(now)
        .fetch_optional(db)
        .await?
    };
    let Some((email_sha256, claimed_at)) = row else {
        return Ok(None);
    };
    Ok(Some(GravatarClaim {
        user_id: due.user_id,
        email_sha256: email_sha256.ok_or(StoreError::Malformed("email_sha256"))?,
        claimed_at: claimed_at.ok_or(StoreError::Malformed("failed_at"))?,
    }))
}

pub async fn record_gravatar(
    connection: &mut PgConnection,
    scope: &OrgScope,
    claim: &GravatarClaim,
    answer: GravatarAnswer<'_>,
    now: OffsetDateTime,
) -> Result<bool, StoreError> {
    let query = match answer {
        GravatarAnswer::Picture { image, digest } => sqlx::query(concat!(
            "update user_avatar set image = $4, version = ",
            gravatar_version!("$5::text"),
            ", email_sha256 = $5, etag = ",
            gravatar_version!("$5::text"),
            " || '.' || $6::text, checked_at = $7, failed_at = null ",
            "where org_id = $1 and user_id = $2 and source = 'gravatar' and failed_at = $3"
        ))
        .bind(scope.org_id())
        .bind(claim.user_id)
        .bind(claim.claimed_at)
        .bind(image)
        .bind(&claim.email_sha256)
        .bind(digest)
        .bind(now),
        GravatarAnswer::Absent => sqlx::query(concat!(
            "update user_avatar set image = null, version = ",
            gravatar_version!("$4::text"),
            ", email_sha256 = $4, etag = null, checked_at = $5, failed_at = null ",
            "where org_id = $1 and user_id = $2 and source = 'gravatar' and failed_at = $3"
        ))
        .bind(scope.org_id())
        .bind(claim.user_id)
        .bind(claim.claimed_at)
        .bind(&claim.email_sha256)
        .bind(now),
        GravatarAnswer::Refused => sqlx::query(concat!(
            "update user_avatar set image = case when email_sha256 = $4::text then image end, ",
            "etag = case when email_sha256 = $4::text then etag end, ",
            "version = ",
            gravatar_version!("$4::text"),
            ", email_sha256 = $4, checked_at = $5, failed_at = null ",
            "where org_id = $1 and user_id = $2 and source = 'gravatar' and failed_at = $3"
        ))
        .bind(scope.org_id())
        .bind(claim.user_id)
        .bind(claim.claimed_at)
        .bind(&claim.email_sha256)
        .bind(now),
        GravatarAnswer::Failed => sqlx::query(concat!(
            "update user_avatar set image = case when email_sha256 = $4::text then image end, ",
            "etag = case when email_sha256 = $4::text then etag end, ",
            "checked_at = case when email_sha256 = $4::text then checked_at else $5 end, ",
            "version = ",
            gravatar_version!("$4::text"),
            ", email_sha256 = $4, failed_at = $5 ",
            "where org_id = $1 and user_id = $2 and source = 'gravatar' and failed_at = $3"
        ))
        .bind(scope.org_id())
        .bind(claim.user_id)
        .bind(claim.claimed_at)
        .bind(&claim.email_sha256)
        .bind(now),
    };
    Ok(query.execute(&mut *connection).await?.rows_affected() > 0)
}
