use rusqlite::{Connection, TransactionBehavior};

use crate::error::StoreError;

pub(crate) const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_initial.sql"),
    include_str!("../migrations/0002_provisioning.sql"),
    include_str!("../migrations/0003_provisioning_registrar.sql"),
    include_str!("../migrations/0004_manual_accounts.sql"),
    include_str!("../migrations/0005_call_history.sql"),
];

pub(crate) fn apply(conn: &mut Connection, migrations: &[&str]) -> Result<(), StoreError> {
    let supported = u32::try_from(migrations.len()).unwrap_or(u32::MAX);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if found > supported {
        return Err(StoreError::SchemaTooNew { found, supported });
    }
    for sql in migrations.iter().skip(found as usize) {
        tx.execute_batch(sql)?;
    }
    if found < supported {
        tx.pragma_update(None, "user_version", supported)?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(conn: &Connection) -> u32 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    fn table_exists(conn: &Connection, name: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
            == 1
    }

    #[test]
    fn embedded_migrations_build_the_schema_from_an_empty_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, MIGRATIONS).unwrap();
        assert_eq!(version(&conn) as usize, MIGRATIONS.len());
        assert!(table_exists(&conn, "settings"));
        apply(&mut conn, MIGRATIONS).unwrap();
        assert_eq!(version(&conn) as usize, MIGRATIONS.len());
    }

    #[test]
    fn upgrade_applies_only_the_missing_migrations() {
        let first = "CREATE TABLE a (id INTEGER PRIMARY KEY);";
        let second = "CREATE TABLE b (id INTEGER PRIMARY KEY);";
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, &[first]).unwrap();
        assert_eq!(version(&conn), 1);
        apply(&mut conn, &[first, second]).unwrap();
        assert_eq!(version(&conn), 2);
        assert!(table_exists(&conn, "a"));
        assert!(table_exists(&conn, "b"));
    }

    #[test]
    fn failed_migration_leaves_the_database_untouched() {
        let mut conn = Connection::open_in_memory().unwrap();
        let broken = ["CREATE TABLE a (id INTEGER PRIMARY KEY);", "NOT SQL;"];
        assert!(apply(&mut conn, &broken).is_err());
        assert_eq!(version(&conn), 0);
        assert!(!table_exists(&conn, "a"));
    }

    #[test]
    fn database_from_a_newer_build_is_refused() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 99u32).unwrap();
        let error = apply(&mut conn, MIGRATIONS).unwrap_err();
        assert!(matches!(error, StoreError::SchemaTooNew { found: 99, .. }));
    }
}
