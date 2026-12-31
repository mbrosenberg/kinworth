//! Schema version 17 adds annual Pillar 2 certificate values.
//!
//! A version 16 ledger upgrades in place. No existing table is rewritten or emptied.

use kinworth_core::{
    create_account, list_account_cash, list_manual_items, list_pillar2_entries, open_path,
    set_account_cash, upsert_pillar2_entry, AccountInput, CASH_ACCOUNT_KIND,
};
use rusqlite::Connection;
use rust_decimal::Decimal;
use std::str::FromStr;

#[test]
fn fresh_database_is_schema_17_with_empty_pillar2_entries() {
    let path = tempfile_dir("fresh").join("fresh.db");
    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);
    assert_eq!(count(&conn, "pillar2_annual_entries"), 0);
    assert_eq!(count(&conn, "accounts"), 0);
}

#[test]
fn migrates_schema_v16_without_losing_rows() {
    let path = tempfile_dir("upgrade").join("ledger-v16.db");
    {
        let conn = open_path(&path).unwrap();
        create_account(
            &conn,
            AccountInput {
                name: "Vested benefits".to_string(),
                kind: CASH_ACCOUNT_KIND.to_string(),
                category: Some("pillar2".to_string()),
                owner_id: None,
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap();
        set_account_cash(
            &conn,
            "Vested benefits",
            "CHF",
            Decimal::from_str("30000").unwrap(),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('kept_setting', 'kept')",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "DROP TABLE pillar2_annual_entries;
             PRAGMA user_version = 16;",
        )
        .unwrap();
    }

    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);
    assert_eq!(count(&conn, "accounts"), 1);
    assert_eq!(count(&conn, "account_cash_balances"), 1);
    assert_eq!(count(&conn, "pillar2_annual_entries"), 0);
    assert_eq!(
        list_account_cash(&conn, Some("Vested benefits")).unwrap()[0]
            .amount
            .to_string(),
        "30000"
    );
    let kept: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'kept_setting'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, "kept");
    assert!(list_manual_items(&conn).unwrap().is_empty());

    upsert_pillar2_entry(&conn, "Vested benefits", 2026, "32100").unwrap();
    conn.execute_batch("PRAGMA user_version = 16;").unwrap();
    drop(conn);

    let reopened = open_path(&path).unwrap();
    assert_eq!(schema_version(&reopened), 24);
    assert_eq!(count(&reopened, "pillar2_annual_entries"), 1);
    assert_eq!(
        list_pillar2_entries(&reopened, "Vested benefits").unwrap()[0]
            .value_chf
            .to_string(),
        "32100"
    );
    assert_eq!(count(&reopened, "account_cash_balances"), 1);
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

fn tempfile_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v17-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
