//! Schema version 25 keeps the day a Pillar 2 value was first entered.
//!
//! A version 24 ledger upgrades in place. It only knows the last change of
//! each value, so that is where an existing row starts.

mod common;

use common::{schema_version, temp_dir};
use kinworth_core::{
    create_account, list_pillar2_entries, open_path, upsert_pillar2_entry, AccountInput,
    CASH_ACCOUNT_KIND,
};
use rusqlite::Connection;

/// The table as version 17 to 24 created it, with two certificates.
const ENTRIES_V24: &str = "
DROP TABLE pillar2_annual_entries;
CREATE TABLE pillar2_annual_entries (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    year INTEGER NOT NULL CHECK (year >= 1970 AND year <= 2100),
    value_chf TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (account_id, year)
);
INSERT INTO pillar2_annual_entries (id, account_id, year, value_chf, updated_at)
SELECT 7, id, 2023, '50000.10', '2024-02-01T10:00:00Z' FROM accounts
UNION ALL
SELECT 8, id, 2024, '61000', '2024-09-05T10:00:00Z' FROM accounts;
PRAGMA user_version = 24;";

#[test]
fn migrates_the_pillar2_values_of_schema_v24_unchanged() {
    let path = temp_dir("schema-v25").join("ledger-v24.db");
    {
        let conn = open_path(&path).unwrap();
        create_account(
            &conn,
            AccountInput {
                name: "Pension".to_string(),
                kind: CASH_ACCOUNT_KIND.to_string(),
                category: Some("pillar2".to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        conn.execute_batch(ENTRIES_V24).unwrap();
    }

    // The second round opens the upgraded ledger again.
    for _ in 0..2 {
        let conn = open_path(&path).unwrap();
        assert_eq!(schema_version(&conn), 26);
        assert_eq!(
            entries(&conn),
            [
                row(8, 2024, "61000", "2024-09-05T10:00:00Z"),
                row(7, 2023, "50000.10", "2024-02-01T10:00:00Z"),
            ]
        );
    }

    let conn = open_path(&path).unwrap();
    let corrected = upsert_pillar2_entry(&conn, "Pension", 2024, "62000").unwrap();
    assert_eq!(corrected.created_at, "2024-09-05T10:00:00Z");
    assert_ne!(corrected.updated_at, corrected.created_at);
    let added = upsert_pillar2_entry(&conn, "Pension", 2025, "70000").unwrap();
    assert_eq!(added.created_at, added.updated_at);
}

type Entry = (i64, i32, String, String, String);

fn row(id: i64, year: i32, value: &str, changed: &str) -> Entry {
    let changed = changed.to_string();
    (id, year, value.to_string(), changed.clone(), changed)
}

fn entries(conn: &Connection) -> Vec<Entry> {
    list_pillar2_entries(conn, "Pension")
        .unwrap()
        .into_iter()
        .map(|entry| {
            (
                entry.id,
                entry.year,
                entry.value_chf.to_string(),
                entry.created_at,
                entry.updated_at,
            )
        })
        .collect()
}
