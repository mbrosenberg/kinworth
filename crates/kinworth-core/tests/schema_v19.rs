//! Schema version 19 adds cash-flow categories, savings, and monthly allowances.
//!
//! A version 18 ledger with the old nine-category CHECK constraint upgrades in
//! place. Existing income and expense rows keep their ids and values.

use kinworth_core::{
    create_cashflow_category, create_recurring_expense, list_member_incomes,
    list_recurring_expenses, open_path, CashflowCategoryInput, RecurringExpenseInput,
    FREQUENCY_MONTHLY, KIND_EXPENSE,
};
use rusqlite::{params, Connection};

#[test]
fn fresh_database_is_schema_19_with_seeded_categories() {
    let path = tempfile_dir("fresh").join("fresh.db");
    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 23);
    assert_eq!(count(&conn, "cashflow_categories"), 14);
    assert_eq!(count(&conn, "recurring_savings"), 0);
    assert!(column_exists(&conn, "member_incomes", "monthly_allowance"));
}

#[test]
fn migrates_schema_v18_without_losing_cashflow_rows() {
    let path = tempfile_dir("upgrade").join("ledger-v18.db");
    {
        let conn = open_path(&path).unwrap();
        let members = kinworth_core::list_family_members(&conn).unwrap();
        let person = members[0].id;
        conn.execute(
            "INSERT INTO member_incomes (
                member_id, monthly_gross, monthly_net, salary_months,
                annual_bonus_gross, annual_bonus_net, currency, updated_at, monthly_allowance
             ) VALUES (?1, '8000', '6000', 12, '0', '0', 'CHF', '2024-01-01T00:00:00Z', '0')",
            params![person],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO recurring_expenses (
                id, name, category, amount, currency, frequency, owner_id, notes, updated_at
             ) VALUES (7, 'Rent', 'housing', '1800', 'CHF', 'monthly', ?1, 'kept', '2024-01-01T00:00:00Z')",
            params![person],
        )
        .unwrap();
        conn.execute_batch(
            "CREATE TABLE recurring_expenses_legacy (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                category TEXT NOT NULL CHECK (category IN (
                    'housing', 'health', 'taxes', 'groceries', 'mobility',
                    'utilities', 'subscriptions', 'leisure', 'other'
                )),
                amount TEXT NOT NULL,
                currency TEXT NOT NULL DEFAULT 'CHF',
                frequency TEXT NOT NULL CHECK (frequency IN ('monthly', 'quarterly', 'yearly')),
                owner_id INTEGER NOT NULL REFERENCES family_members(id),
                notes TEXT,
                updated_at TEXT NOT NULL
             );
             INSERT INTO recurring_expenses_legacy
             SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
             FROM recurring_expenses;
             DROP TABLE recurring_expenses;
             ALTER TABLE recurring_expenses_legacy RENAME TO recurring_expenses;
             DROP TABLE cashflow_categories;
             DROP TABLE recurring_saving_splits;
             DROP TABLE recurring_savings;
             ALTER TABLE member_incomes RENAME TO member_incomes_new;
             CREATE TABLE member_incomes (
                member_id INTEGER PRIMARY KEY REFERENCES family_members(id),
                monthly_gross TEXT NOT NULL,
                monthly_net TEXT NOT NULL,
                salary_months INTEGER NOT NULL DEFAULT 12 CHECK (salary_months IN (12, 13)),
                annual_bonus_gross TEXT NOT NULL DEFAULT '0',
                annual_bonus_net TEXT NOT NULL DEFAULT '0',
                currency TEXT NOT NULL DEFAULT 'CHF',
                updated_at TEXT NOT NULL
             );
             INSERT INTO member_incomes (
                member_id, monthly_gross, monthly_net, salary_months,
                annual_bonus_gross, annual_bonus_net, currency, updated_at
             )
             SELECT member_id, monthly_gross, monthly_net, salary_months,
                    annual_bonus_gross, annual_bonus_net, currency, updated_at
             FROM member_incomes_new;
             DROP TABLE member_incomes_new;
             PRAGMA user_version = 18;",
        )
        .unwrap();
    }

    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 23);
    let expenses = list_recurring_expenses(&conn).unwrap();
    assert_eq!(expenses.len(), 1);
    assert_eq!(expenses[0].id, 7);
    assert_eq!(expenses[0].name, "Rent");
    assert_eq!(expenses[0].category, "housing");
    assert_eq!(expenses[0].notes.as_deref(), Some("kept"));
    let incomes = list_member_incomes(&conn).unwrap();
    assert_eq!(incomes.len(), 1);
    assert_eq!(incomes[0].monthly_net.to_string(), "6000");
    assert_eq!(incomes[0].monthly_allowance.to_string(), "0");

    let custom = create_cashflow_category(
        &conn,
        CashflowCategoryInput {
            kind: KIND_EXPENSE.to_string(),
            name: "Pets".to_string(),
            color: "#6b8a86".to_string(),
        },
    )
    .unwrap();
    create_recurring_expense(
        &conn,
        RecurringExpenseInput {
            name: "Vet".to_string(),
            category: custom.slug,
            amount: "40".parse().unwrap(),
            currency: "CHF".to_string(),
            frequency: FREQUENCY_MONTHLY.to_string(),
            owner_id: Some(expenses[0].owner_id),
            notes: None,
        },
    )
    .unwrap();
    assert_eq!(list_recurring_expenses(&conn).unwrap().len(), 2);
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

fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    let rows = stmt.query_map([], |row| row.get::<_, String>(1)).unwrap();
    for row in rows {
        if row.unwrap() == column {
            return true;
        }
    }
    false
}

fn tempfile_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v19-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
