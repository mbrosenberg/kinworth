//! Schema version 21 makes tax a first-class cash-flow kind.
//!
//! A version 20 ledger upgrades in place. Existing `Steuern` categories and
//! their entries keep amounts, owners, frequency, notes, and ids.

use kinworth_core::{
    create_recurring_saving, list_cashflow_categories, list_recurring_savings,
    list_recurring_taxes, open_path, RecurringSavingInput, CATEGORY_TAXES, FREQUENCY_MONTHLY,
    KIND_SAVING, KIND_TAX,
};
use rusqlite::{params, Connection};

#[test]
fn fresh_database_is_schema_21_with_tax_kind() {
    let path = tempfile_dir("fresh").join("fresh.db");
    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 23);
    let taxes = list_cashflow_categories(&conn, KIND_TAX).unwrap();
    assert_eq!(taxes.len(), 1);
    assert_eq!(taxes[0].slug, CATEGORY_TAXES);
    assert_eq!(count(&conn, "recurring_taxes"), 0);
}

#[test]
fn migrates_steuern_savings_to_tax_without_losing_rows() {
    let path = tempfile_dir("upgrade").join("ledger-v20.db");
    {
        let conn = open_path(&path).unwrap();
        let members = kinworth_core::list_family_members(&conn).unwrap();
        let person = members[0].id;
        conn.execute_batch(
            "CREATE TABLE cashflow_categories_legacy (
                slug TEXT PRIMARY KEY,
                kind TEXT NOT NULL CHECK (kind IN ('expense', 'saving')),
                name TEXT NOT NULL,
                color TEXT NOT NULL,
                is_default INTEGER NOT NULL DEFAULT 0,
                sort_order INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
             );
             INSERT INTO cashflow_categories_legacy
             SELECT slug, CASE WHEN slug = 'taxes' THEN 'expense' ELSE kind END, name, color,
                    is_default, sort_order, created_at
             FROM cashflow_categories;
             DROP TABLE cashflow_categories;
             ALTER TABLE cashflow_categories_legacy RENAME TO cashflow_categories;
             DROP TABLE recurring_tax_splits;
             DROP TABLE recurring_taxes;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cashflow_categories
                (slug, kind, name, color, is_default, sort_order, created_at)
             VALUES ('steuern_pot', ?1, 'Steuern', '#d97706', 0, 90, '2024-01-01T00:00:00Z')",
            params![KIND_SAVING],
        )
        .unwrap();
        create_recurring_saving(
            &conn,
            RecurringSavingInput {
                name: "Tax reserve".to_string(),
                category: "steuern_pot".to_string(),
                amount: "450".parse().unwrap(),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person),
                notes: Some("kept".to_string()),
                splits: Vec::new(),
            },
        )
        .unwrap();
        conn.execute(
            "UPDATE recurring_savings SET id = 42 WHERE name = 'Tax reserve'",
            [],
        )
        .unwrap();
        conn.execute_batch("PRAGMA user_version = 20;").unwrap();
        assert_eq!(schema_version(&conn), 20);
    }

    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 23);
    let category = list_cashflow_categories(&conn, KIND_TAX)
        .unwrap()
        .into_iter()
        .find(|row| row.slug == "steuern_pot")
        .unwrap();
    assert_eq!(category.kind, KIND_TAX);
    assert!(list_recurring_savings(&conn).unwrap().is_empty());
    let taxes = list_recurring_taxes(&conn).unwrap();
    assert_eq!(taxes.len(), 1);
    assert_eq!(taxes[0].id, 42);
    assert_eq!(taxes[0].name, "Tax reserve");
    assert_eq!(taxes[0].amount.to_string(), "450");
    assert_eq!(taxes[0].frequency, FREQUENCY_MONTHLY);
    assert_eq!(taxes[0].notes.as_deref(), Some("kept"));
    assert_eq!(
        taxes[0].owner_id,
        kinworth_core::list_family_members(&conn).unwrap()[0].id
    );

    let reopened = open_path(&path).unwrap();
    assert_eq!(schema_version(&reopened), 23);
    assert_eq!(list_recurring_taxes(&reopened).unwrap().len(), 1);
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
        "kinworth-schema-v21-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
