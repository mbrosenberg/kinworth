//! Schema version 20 adds `users` and `app_settings`.
//!
//! A version 19 ledger upgrades in place. Existing cash-flow rows stay intact.

mod common;

use common::{count, schema_version, temp_dir};
use kinworth_core::{
    bootstrap_users, list_recurring_expenses, list_users, load_or_seed_app_settings, open_path,
    AppSettings,
};

#[test]
fn fresh_database_is_schema_20_with_users_and_settings_tables() {
    let path = temp_dir("schema-v20-fresh").join("fresh.db");
    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 26);
    assert_eq!(count(&conn, "users"), 0);
    assert_eq!(count(&conn, "app_settings"), 0);
    let admin = bootstrap_users(&conn, Some("household-secret")).unwrap();
    assert_eq!(admin.username, "admin");
    assert_eq!(list_users(&conn).unwrap().len(), 1);
    let settings = load_or_seed_app_settings(&conn, &AppSettings::default()).unwrap();
    assert_eq!(settings.snapshot_time, "22:30");
    assert_eq!(count(&conn, "app_settings"), 6);
}

#[test]
fn migrates_schema_v19_without_losing_cashflow_rows() {
    let path = temp_dir("schema-v20-upgrade").join("ledger-v19.db");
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
    assert_eq!(schema_version(&conn), 26);
    assert_eq!(count(&conn, "users"), 0);
    assert_eq!(count(&conn, "app_settings"), 0);
    assert!(list_recurring_expenses(&conn).unwrap().is_empty());
    bootstrap_users(&conn, None).unwrap();
    assert_eq!(list_users(&conn).unwrap()[0].username, "admin");
}
