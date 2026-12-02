#![allow(dead_code)]

pub mod secrets;

use std::sync::atomic::{AtomicU32, Ordering};

use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub const TEST_KEK: &str = "3SU/yjSTHuyZxnKYIE6OhX7kdk9MpJJzFaUF7/QFN88=";

pub fn admin_url() -> String {
    std::env::var("HAIL_TEST_DATABASE_URL")
        .expect("HAIL_TEST_DATABASE_URL must point at a disposable postgres server")
}

pub struct TestDb {
    pub name: String,
    pub url: String,
}

impl TestDb {
    pub async fn create() -> TestDb {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let name = format!("hail_test_{}_{id}", std::process::id());
        let mut admin = PgConnection::connect(&admin_url()).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("create database \"{name}\"")))
            .execute(&mut admin)
            .await
            .unwrap();
        let mut url = url::Url::parse(&admin_url()).unwrap();
        url.set_path(&name);
        TestDb {
            name,
            url: url.to_string(),
        }
    }

    pub async fn migrated() -> (TestDb, PgPool) {
        let database = TestDb::create().await;
        let pool = database.pool().await;
        hail_server::db::migrator().run(&pool).await.unwrap();
        (database, pool)
    }

    pub async fn connection(&self) -> PgConnection {
        PgConnection::connect(&self.url).await.unwrap()
    }

    pub async fn pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(2)
            .connect(&self.url)
            .await
            .unwrap()
    }

    pub async fn wide_pool(&self, connections: u32) -> PgPool {
        PgPoolOptions::new()
            .max_connections(connections)
            .connect(&self.url)
            .await
            .unwrap()
    }

    pub async fn drop_database(&self) {
        let mut admin = PgConnection::connect(&admin_url()).await.unwrap();
        sqlx::query(AssertSqlSafe(format!(
            "drop database if exists \"{}\" with (force)",
            self.name
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }
}
