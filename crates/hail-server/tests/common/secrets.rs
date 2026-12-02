use std::sync::Arc;
use std::time::{Duration, Instant};

use hail_server::secrets::{Kek, Keyring, PgSecretStore};
use hail_server::store::{self, OrgScope};
use sqlx::{AssertSqlSafe, PgPool};
use uuid::Uuid;

pub const KEK_A: &str = "DV0e12R8UHGgK1RvX5gYx0QkciY76HlvVR+DiZSgWPE=";
pub const KEK_B: &str = "66B3ClnaGhPsq0H30kWS8TR8Hc20el9HaS/dM+Qsy2Y=";
pub const KEK_C: &str = "RhMc9s9JYlQJb+ns2Xjcmnju2wzsx2cRsGnbGdvuCdI=";
const KEK_HEX: [&str; 3] = [
    "0d5d1ed7647c5071a02b546f5f9818c7442472263be8796f551f838994a058f1",
    "eba0770a59da1a13ecab41f7d24592f1347c1dcdb47a5f47692fdd33e42ccb66",
    "46131cf6cf496254096fe9ecd978dc9a78eedb0cecc76711b069db19dbee09d2",
];

pub fn keyring(current: &str, previous: &[&str]) -> Arc<Keyring> {
    Arc::new(Keyring::new(
        Kek::from_base64(current).unwrap(),
        previous
            .iter()
            .map(|text| Kek::from_base64(text).unwrap())
            .collect(),
    ))
}

pub fn store(pool: &PgPool, current: &str, previous: &[&str]) -> PgSecretStore {
    PgSecretStore::new(pool.clone(), keyring(current, previous))
}

pub async fn scope(pool: &PgPool) -> OrgScope {
    store::ensure_single_organisation(pool, "Own", "own")
        .await
        .unwrap()
}

pub async fn two_scopes(pool: &PgPool) -> (OrgScope, OrgScope) {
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

pub fn kek_id(text: &str) -> String {
    Kek::from_base64(text).unwrap().id().to_string()
}

pub fn assert_no_key_material(text: &str) {
    for key in [KEK_A, KEK_B, KEK_C] {
        assert!(!text.contains(key) && !text.contains(&key[4..24]), "{text}");
    }
    for hex in KEK_HEX {
        assert!(!text.contains(&hex[8..40]), "{text}");
    }
}

pub async fn flip_byte(pool: &PgPool, id: Uuid, column: &str, index: &str) {
    sqlx::query(AssertSqlSafe(format!(
        "update secret set {column} = set_byte({column}, {index}, get_byte({column}, {index}) # 1) where id = $1"
    )))
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
}

pub async fn kek_ids(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("select kek_id from secret order by org_id, id")
        .fetch_all(pool)
        .await
        .unwrap()
}

pub async fn wait_for_backends(pool: &PgPool, filter: &str, expected: i64) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "select count(*) from pg_stat_activity where datname = current_database() and pid <> pg_backend_pid() and {filter}"
        )))
        .fetch_one(pool)
        .await
        .unwrap();
        if count == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{count} backends match `{filter}`, expected {expected}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
