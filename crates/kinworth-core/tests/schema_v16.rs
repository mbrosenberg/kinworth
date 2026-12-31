//! Schema version 16 adds historical price and FX cache tables.
//!
//! A version 15 ledger upgrades in place. No existing table is rewritten or emptied.

use kinworth_core::{
    create_account, list_transactions, open_path, AccountInput, BROKER_ACCOUNT_KIND,
};
use rusqlite::{params, Connection};

#[test]
fn fresh_database_is_schema_16_with_empty_history_tables() {
    let path = tempfile_dir("fresh").join("fresh.db");
    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);
    assert_eq!(count(&conn, "historical_security_prices"), 0);
    assert_eq!(count(&conn, "historical_fx_rates"), 0);
    assert_eq!(count(&conn, "transactions"), 0);
}

#[test]
fn migrates_schema_v15_without_losing_rows_or_cached_history() {
    let path = tempfile_dir("upgrade").join("ledger-v15.db");
    {
        let conn = open_path(&path).unwrap();
        create_account(
            &conn,
            AccountInput {
                name: "Sample Depot".to_string(),
                kind: BROKER_ACCOUNT_KIND.to_string(),
                category: Some("free_assets".to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        let account_id: i64 = conn
            .query_row(
                "SELECT id FROM accounts WHERE label = 'Sample Depot'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO securities (isin, name, as_of) VALUES ('IE00SYNTH001', 'Synthetic Equity', '2024-06-01')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                isin, value, value_currency, security_name, raw_type, imported_at
             ) VALUES (?1, 'hash-v15', '2024-06-03', 'Buy', 'CHF', '10', '2', '20',
                'IE00SYNTH001', '20', 'CHF', 'Synthetic Equity', 'Buy', '2024-06-03T00:00:00Z')",
            params![account_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('kept_setting', 'kept')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO market_prices (isin, as_of_date, price, currency, source, fetched_at)
             VALUES ('IE00SYNTH001', '2024-06-03', '11', 'CHF', 'yahoo', '2024-06-03T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "DROP TABLE historical_security_prices;
             DROP TABLE historical_fx_rates;
             PRAGMA user_version = 15;",
        )
        .unwrap();
    }

    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);
    assert_eq!(list_transactions(&conn).unwrap().len(), 1);
    assert_eq!(count(&conn, "market_prices"), 1);
    assert_eq!(count(&conn, "securities"), 1);
    assert_eq!(count(&conn, "historical_security_prices"), 0);
    assert_eq!(count(&conn, "historical_fx_rates"), 0);
    let kept: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'kept_setting'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, "kept");

    conn.execute(
        "INSERT INTO historical_security_prices (
            isin, price_date, price, currency, source, fetched_at
         ) VALUES ('IE00SYNTH001', '2024-06-07', '12', 'CHF', 'yahoo', '2024-06-07T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO historical_fx_rates (
            base_currency, quote_currency, rate_date, rate, source, fetched_at
         ) VALUES ('USD', 'CHF', '2024-06-07', '0.90', 'frankfurter', '2024-06-07T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA user_version = 15;").unwrap();
    drop(conn);

    let reopened = open_path(&path).unwrap();
    assert_eq!(schema_version(&reopened), 24);
    assert_eq!(count(&reopened, "historical_security_prices"), 1);
    assert_eq!(count(&reopened, "historical_fx_rates"), 1);
    assert_eq!(count(&reopened, "transactions"), 1);
    assert_eq!(count(&reopened, "market_prices"), 1);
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
        "kinworth-schema-v16-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
