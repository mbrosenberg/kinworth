//! Schema version 18 records the Yahoo listing that owns each history series.
//!
//! A version 17 ledger upgrades in place. No existing table is rewritten or emptied.

use kinworth_core::open_path;
use rusqlite::{params, Connection};

#[test]
fn fresh_database_is_schema_18_with_empty_history_series() {
    let path = tempfile_dir("fresh").join("fresh.db");
    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);
    assert_eq!(count(&conn, "historical_security_series"), 0);
    assert_eq!(count(&conn, "historical_security_prices"), 0);
}

#[test]
fn migrates_schema_v17_without_losing_cached_history() {
    let path = tempfile_dir("upgrade").join("ledger-v17.db");
    {
        let conn = open_path(&path).unwrap();
        conn.execute(
            "INSERT INTO historical_security_prices (
                isin, price_date, price, currency, source, fetched_at
             ) VALUES ('XX0000000001', '2024-06-07', '55.80', 'EUR', 'yahoo', '2024-06-07T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('kept_setting', 'kept')",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "DROP TABLE historical_security_series;
             PRAGMA user_version = 17;",
        )
        .unwrap();
    }

    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);
    assert_eq!(count(&conn, "historical_security_prices"), 1);
    assert_eq!(count(&conn, "historical_security_series"), 0);
    let kept: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'kept_setting'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, "kept");
    let price: String = conn
        .query_row(
            "SELECT price FROM historical_security_prices WHERE isin = 'XX0000000001'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(price, "55.80");

    conn.execute(
        "INSERT INTO historical_security_series (isin, symbol, currency, updated_at)
         VALUES ('XX0000000001', 'SYN1.DE', 'EUR', '2024-06-07T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA user_version = 17;").unwrap();
    drop(conn);

    let reopened = open_path(&path).unwrap();
    assert_eq!(schema_version(&reopened), 24);
    assert_eq!(count(&reopened, "historical_security_prices"), 1);
    assert_eq!(count(&reopened, "historical_security_series"), 1);
    let symbol: String = reopened
        .query_row(
            "SELECT symbol FROM historical_security_series WHERE isin = ?1",
            params!["XX0000000001"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(symbol, "SYN1.DE");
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
        "kinworth-schema-v18-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
