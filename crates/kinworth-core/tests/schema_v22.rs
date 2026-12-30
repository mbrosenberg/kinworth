//! Schema version 22 adds dated account balances.
//!
//! A version 21 ledger upgrades in place. The current balance becomes the
//! first entry, dated to the day it was last changed.

use std::str::FromStr;

use chrono::NaiveDate;
use kinworth_core::{
    create_account, delete_account, delete_account_cash_entry, list_account_cash,
    list_account_cash_history, open_in_memory, open_path, orphaned_account_row_count,
    set_account_cash, set_account_cash_on, AccountInput, Error, CASH_ACCOUNT_KIND,
};
use rusqlite::Connection;
use rust_decimal::Decimal;

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn savings(conn: &Connection) {
    create_account(
        conn,
        AccountInput {
            name: "Savings".to_string(),
            kind: CASH_ACCOUNT_KIND.to_string(),
            category: None,
            owner_id: None,
            institution: None,
        },
    )
    .unwrap();
}

fn entries(conn: &Connection) -> Vec<(String, String, String)> {
    list_account_cash_history(conn)
        .unwrap()
        .into_iter()
        .map(|entry| {
            (
                entry.currency,
                entry.valid_from.to_string(),
                entry.amount.to_string(),
            )
        })
        .collect()
}

fn row(currency: &str, date: &str, amount: &str) -> (String, String, String) {
    (currency.to_string(), date.to_string(), amount.to_string())
}

#[test]
fn migrates_current_balances_into_dated_entries() {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v22-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ledger-v21.db");
    {
        let conn = open_path(&path).unwrap();
        savings(&conn);
        set_account_cash(&conn, "Savings", "CHF", dec("1000.50")).unwrap();
        set_account_cash(&conn, "Savings", "EUR", dec("20")).unwrap();
        // 23:30 UTC in summer is already the next day in Zurich.
        conn.execute_batch(
            "UPDATE account_cash_balances SET updated_at = '2024-06-01T23:30:00Z';
             DROP TABLE account_cash_history;
             DROP TABLE historical_coverage;
             PRAGMA user_version = 21;",
        )
        .unwrap();
    }
    for _ in 0..2 {
        let conn = open_path(&path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 24);
        assert_eq!(
            entries(&conn),
            [
                row("CHF", "2024-06-02", "1000.5"),
                row("EUR", "2024-06-02", "20")
            ]
        );
        assert_eq!(list_account_cash(&conn, None).unwrap().len(), 2);
    }
}

#[test]
fn the_current_balance_is_always_the_latest_entry() {
    let conn = open_in_memory().unwrap();
    savings(&conn);
    let set = |amount: &str, date: &str| {
        set_account_cash_on(&conn, "Savings", "CHF", dec(amount), day(date)).unwrap();
    };
    let current = || {
        list_account_cash(&conn, Some("Savings"))
            .unwrap()
            .first()
            .map(|balance| balance.amount.to_string())
    };
    set("300", "2024-03-01");
    set("100", "2024-01-01");
    assert_eq!(current().as_deref(), Some("300"));
    set("350", "2024-03-01");
    assert_eq!(current().as_deref(), Some("350"));
    delete_account_cash_entry(&conn, "Savings", "CHF", day("2024-03-01")).unwrap();
    assert_eq!(current().as_deref(), Some("100"));
    delete_account_cash_entry(&conn, "Savings", "CHF", day("2024-01-01")).unwrap();
    assert_eq!(current(), None);
    assert!(matches!(
        delete_account_cash_entry(&conn, "Savings", "CHF", day("2024-01-01")),
        Err(Error::UnknownCashEntry(_))
    ));
}

#[test]
fn confirming_a_balance_adds_no_entry_and_undo_leaves_no_trace() {
    let conn = open_in_memory().unwrap();
    savings(&conn);
    set_account_cash_on(&conn, "Savings", "CHF", dec("300"), day("2024-03-01")).unwrap();
    set_account_cash(&conn, "Savings", "CHF", dec("300")).unwrap();
    assert_eq!(entries(&conn), [row("CHF", "2024-03-01", "300")]);
    set_account_cash(&conn, "Savings", "CHF", dec("400")).unwrap();
    assert_eq!(entries(&conn).len(), 2);
    set_account_cash(&conn, "Savings", "CHF", dec("300")).unwrap();
    assert_eq!(entries(&conn), [row("CHF", "2024-03-01", "300")]);
}

#[test]
fn rejects_days_outside_the_ledger() {
    let conn = open_in_memory().unwrap();
    savings(&conn);
    for date in ["2999-01-01", "0024-01-01"] {
        assert!(matches!(
            set_account_cash_on(&conn, "Savings", "CHF", dec("1"), day(date)),
            Err(Error::InvalidBalanceDate(_))
        ));
    }
    assert!(entries(&conn).is_empty());
}

#[test]
fn deleting_an_account_removes_its_dated_balances() {
    let conn = open_in_memory().unwrap();
    savings(&conn);
    set_account_cash_on(&conn, "Savings", "CHF", dec("300"), day("2024-03-01")).unwrap();
    delete_account(&conn, "Savings").unwrap();
    assert!(entries(&conn).is_empty());
    assert_eq!(orphaned_account_row_count(&conn).unwrap(), 0);
}
