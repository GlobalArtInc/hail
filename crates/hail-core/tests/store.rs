mod common;

use common::TempDir;
use hail_core::{Core, CoreConfig};
use rusqlite::Connection;

fn pragma_text(conn: &Connection, name: &str) -> String {
    conn.pragma_query_value(None, name, |row| row.get(0))
        .unwrap()
}

#[tokio::test]
async fn first_start_creates_the_schema_and_restart_keeps_it() {
    let dir = TempDir::new();
    let db = dir.path().join("hail.db");

    Core::start(CoreConfig::new(dir.path()))
        .unwrap()
        .shutdown()
        .await
        .unwrap();
    let conn = Connection::open(&db).unwrap();
    assert_eq!(pragma_text(&conn, "journal_mode"), "wal");
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert!(version >= 1);
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'settings'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 1);
    drop(conn);

    Core::start(CoreConfig::new(dir.path()))
        .unwrap()
        .shutdown()
        .await
        .unwrap();
    let conn = Connection::open(&db).unwrap();
    let after: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(after, version);
}

#[test]
fn database_from_a_newer_build_is_refused() {
    let dir = TempDir::new();
    let conn = Connection::open(dir.path().join("hail.db")).unwrap();
    conn.pragma_update(None, "user_version", 9999u32).unwrap();
    drop(conn);

    let error = Core::start(CoreConfig::new(dir.path())).err().unwrap();
    assert!(error.to_string().contains("newer"));
}
