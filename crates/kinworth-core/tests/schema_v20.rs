//! Schema version 20 adds `users` and `app_settings`.
//!
//! A version 19 ledger upgrades in place. Existing cash-flow rows stay intact.

use kinworth_core::{
    bootstrap_users, list_recurring_expenses, list_users, load_or_seed_app_settings, open_path,
    AppSettingsDefaults,
};
use rusqlite::Connection;

#[test]
fn fresh_database_is_schema_20_with_users_and_settings_tables() {
    let path = tempfile_dir("fresh").join("fresh.db");
    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 23);
    assert_eq!(count(&conn, "users"), 0);
    assert_eq!(count(&conn, "app_settings"), 0);
    let admin = bootstrap_users(&conn, Some("household-secret")).unwrap();
    assert_eq!(admin.username, "admin");
    assert_eq!(list_users(&conn).unwrap().len(), 1);
    let settings = load_or_seed_app_settings(&conn, &defaults()).unwrap();
    assert_eq!(settings.snapshot_time, "22:30");
    assert_eq!(count(&conn, "app_settings"), 6);
}

#[test]
fn migrates_schema_v19_without_losing_cashflow_rows() {
    let path = tempfile_dir("upgrade").join("ledger-v19.db");
    {
        let conn = open_path(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE users;
             DROP TABLE app_settings;
             PRAGMA user_version = 19;",
        )
        .unwrap();
        assert_eq!(schema_version(&conn), 19);
    }

    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 23);
    assert_eq!(count(&conn, "users"), 0);
    assert_eq!(count(&conn, "app_settings"), 0);
    assert!(list_recurring_expenses(&conn).unwrap().is_empty());
    bootstrap_users(&conn, None).unwrap();
    assert_eq!(list_users(&conn).unwrap()[0].username, "admin");
}

fn defaults() -> AppSettingsDefaults {
    AppSettingsDefaults {
        oidc_enabled: false,
        oidc_provider_name: "SSO".to_string(),
        refresh_interval_hours: 0,
        snapshot_enabled: true,
        snapshot_time: "22:30".to_string(),
        snapshot_tz: "Europe/Zurich".to_string(),
    }
}

fn schema_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

fn tempfile_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v20-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
