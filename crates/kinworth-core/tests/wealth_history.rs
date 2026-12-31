//! Net worth over time, rebuilt from depots, dated balances, and snapshots.

mod common;

use std::str::FromStr;

use chrono::NaiveDate;
use common::dec;
use kinworth_core::{
    create_account, create_manual_item, import_history_csv, list_account_cash,
    list_wealth_history_on, open_in_memory, record_net_worth_snapshot_on, set_account_cash_on,
    set_account_owner, upsert_pillar2_entry, AccountInput, ManualItemInput, WealthGapKind,
    WealthHistory, WealthPoint, BROKER_ACCOUNT_KIND, CASH_ACCOUNT_KIND, CATEGORY_REAL_ESTATE,
};
use rusqlite::{params, Connection};

const ISIN: &str = "IE00SYNTH001";

fn day(text: &str) -> NaiveDate {
    NaiveDate::from_str(text).unwrap()
}

fn account(conn: &Connection, name: &str, kind: &str, pillar: &str) {
    create_account(
        conn,
        AccountInput {
            name: name.to_string(),
            kind: kind.to_string(),
            category: Some(pillar.to_string()),
            owner_id: None,
            institution: None,
        },
    )
    .unwrap();
}

/// Date the ledger's knowledge of an account, as if it had been added then.
fn added_on(conn: &Connection, name: &str, date: &str) {
    let stamp = format!("{date}T10:00:00Z");
    conn.execute(
        "UPDATE accounts SET created_at = ?1 WHERE label = ?2",
        params![stamp, name],
    )
    .unwrap();
    conn.execute(
        "UPDATE account_cash_history SET recorded_at = ?1
         WHERE account_id = (SELECT id FROM accounts WHERE label = ?2)",
        params![stamp, name],
    )
    .unwrap();
}

fn buy(conn: &Connection, depot: &str, date: &str, shares: &str, price: &str) {
    let amount = dec(shares) * dec(price);
    conn.execute(
        "INSERT OR IGNORE INTO securities (isin, name, as_of) VALUES (?1, 'Synthetic', ?2)",
        params![ISIN, date],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO transactions (
            account_id, content_hash, trade_date, kind, currency, price, shares, amount,
            taxes, fees, isin, value, value_currency, security_name, raw_type, imported_at
         ) VALUES (
            (SELECT id FROM accounts WHERE label = ?1), ?2, ?3, 'Buy', 'CHF', ?4, ?5, ?6,
            '0', '0', ?7, ?6, 'CHF', 'Synthetic', 'Buy', '2024-01-01T00:00:00Z'
         )",
        params![
            depot,
            format!("{depot}-{date}-{shares}"),
            date,
            price,
            shares,
            amount.to_string(),
            ISIN
        ],
    )
    .unwrap();
}

fn close(conn: &Connection, date: &str, price: &str) {
    conn.execute(
        "INSERT INTO historical_security_prices
            (isin, price_date, price, currency, source, fetched_at)
         VALUES (?1, ?2, ?3, 'CHF', 'test', '2024-01-01T00:00:00Z')",
        params![ISIN, date, price],
    )
    .unwrap();
}

fn cash(conn: &Connection, name: &str, date: &str, amount: &str) {
    set_account_cash_on(conn, name, "CHF", dec(amount), day(date)).unwrap();
}

fn on<'a>(history: &'a WealthHistory, date: &str) -> &'a WealthPoint {
    history
        .points
        .iter()
        .find(|point| point.date == day(date))
        .unwrap_or_else(|| panic!("no point on {date}"))
}

fn gap_names(history: &WealthHistory) -> Vec<(String, String)> {
    history
        .gaps
        .iter()
        .map(|gap| {
            let name = match &gap.kind {
                WealthGapKind::Account { name, .. } => name.clone(),
                WealthGapKind::Crypto => "crypto".to_string(),
                WealthGapKind::Property => "property".to_string(),
            };
            (name, gap.known_from.to_string())
        })
        .collect()
}

#[test]
fn an_empty_book_has_no_history() {
    let conn = open_in_memory().unwrap();
    let history = list_wealth_history_on(&conn, None, day("2024-06-10")).unwrap();
    assert_eq!(history, WealthHistory::default());
}

#[test]
fn starts_at_the_first_purchase_and_adds_dated_balances() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Depot", BROKER_ACCOUNT_KIND, "free_assets");
    account(&conn, "Savings", CASH_ACCOUNT_KIND, "free_assets");
    buy(&conn, "Depot", "2024-01-02", "10", "100");
    close(&conn, "2024-01-02", "100");
    close(&conn, "2024-03-01", "120");
    cash(&conn, "Savings", "2024-02-01", "5000");
    cash(&conn, "Savings", "2024-04-01", "4000");

    let history = list_wealth_history_on(&conn, None, day("2024-06-10")).unwrap();
    assert_eq!(history.points[0].date, day("2024-01-02"));
    assert_eq!(on(&history, "2024-01-02").total(), dec("1000"));
    assert!(!on(&history, "2024-01-31").complete);
    assert_eq!(on(&history, "2024-02-01").total(), dec("6000"));
    assert!(on(&history, "2024-02-01").complete);
    assert_eq!(on(&history, "2024-03-01").total(), dec("6200"));
    assert_eq!(on(&history, "2024-04-01").total(), dec("5200"));
    assert_eq!(
        gap_names(&history),
        [("Savings".to_string(), "2024-02-01".to_string())]
    );
}

#[test]
fn an_earlier_balance_closes_the_gap_without_touching_the_current_one() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Depot", BROKER_ACCOUNT_KIND, "free_assets");
    account(&conn, "Savings", CASH_ACCOUNT_KIND, "free_assets");
    buy(&conn, "Depot", "2024-01-02", "10", "100");
    close(&conn, "2024-01-02", "100");
    cash(&conn, "Savings", "2024-04-01", "4000");
    cash(&conn, "Savings", "2023-12-31", "3000");

    let history = list_wealth_history_on(&conn, None, day("2024-06-10")).unwrap();
    assert!(history.points.iter().all(|point| point.complete));
    assert!(history.gaps.is_empty());
    assert_eq!(on(&history, "2024-01-02").total(), dec("4000"));
    assert_eq!(
        list_account_cash(&conn, Some("Savings")).unwrap()[0].amount,
        dec("4000")
    );
}

#[test]
fn an_account_added_after_snapshots_exist_no_longer_makes_a_jump() {
    let conn = open_in_memory().unwrap();
    account(&conn, "First", CASH_ACCOUNT_KIND, "free_assets");
    cash(&conn, "First", "2024-05-01", "1000");
    added_on(&conn, "First", "2024-05-01");
    record_net_worth_snapshot_on(&conn, day("2024-05-01")).unwrap();
    record_net_worth_snapshot_on(&conn, day("2024-05-02")).unwrap();

    account(&conn, "Second", CASH_ACCOUNT_KIND, "free_assets");
    cash(&conn, "Second", "2024-05-10", "500");
    added_on(&conn, "Second", "2024-05-10");
    record_net_worth_snapshot_on(&conn, day("2024-05-10")).unwrap();

    let before = list_wealth_history_on(&conn, None, day("2024-05-12")).unwrap();
    assert!(!on(&before, "2024-05-02").complete);
    assert_eq!(on(&before, "2024-05-02").total(), dec("1000"));

    cash(&conn, "Second", "2024-04-30", "450");
    added_on(&conn, "Second", "2024-05-10");
    let after = list_wealth_history_on(&conn, None, day("2024-05-12")).unwrap();
    assert_eq!(on(&after, "2024-05-02").total(), dec("1450"));
    assert_eq!(on(&after, "2024-05-11").total(), dec("1500"));
    assert!(on(&after, "2024-05-02").complete);
}

#[test]
fn a_snapshot_supplies_balances_from_before_they_were_dated() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Savings", CASH_ACCOUNT_KIND, "free_assets");
    account(&conn, "Retirement", CASH_ACCOUNT_KIND, "pillar3a");
    cash(&conn, "Savings", "2024-05-01", "1000");
    cash(&conn, "Retirement", "2024-05-01", "700");
    record_net_worth_snapshot_on(&conn, day("2024-05-01")).unwrap();
    // The upgrade only knows the latest balance and the day it was changed.
    conn.execute("DELETE FROM account_cash_history", [])
        .unwrap();
    cash(&conn, "Savings", "2024-05-20", "1300");
    cash(&conn, "Retirement", "2024-05-01", "700");
    added_on(&conn, "Savings", "2024-05-01");
    added_on(&conn, "Retirement", "2024-05-01");

    let history = list_wealth_history_on(&conn, None, day("2024-05-31")).unwrap();
    let early = on(&history, "2024-05-10");
    assert!(early.complete);
    assert_eq!(early.free_assets, dec("1000"));
    assert_eq!(early.pillar_3a, dec("700"));
    assert_eq!(on(&history, "2024-05-20").total(), dec("2000"));
}

#[test]
fn property_is_a_layer_of_its_own_and_a_gap_before_the_first_snapshot() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Savings", CASH_ACCOUNT_KIND, "free_assets");
    cash(&conn, "Savings", "2024-05-01", "1000");
    let owner = kinworth_core::list_family_members(&conn).unwrap()[0].id;
    create_manual_item(
        &conn,
        ManualItemInput {
            name: "House".to_string(),
            category: CATEGORY_REAL_ESTATE.to_string(),
            is_liability: None,
            amount: dec("900000"),
            currency: "CHF".to_string(),
            owner_id: Some(owner),
            notes: None,
            institution: None,
        },
    )
    .unwrap();
    record_net_worth_snapshot_on(&conn, day("2024-05-10")).unwrap();

    let history = list_wealth_history_on(&conn, None, day("2024-05-12")).unwrap();
    assert!(!on(&history, "2024-05-09").complete);
    for date in ["2024-05-10", "2024-05-11", "2024-05-12"] {
        let point = on(&history, date);
        assert_eq!(point.free_assets, dec("1000"), "{date}");
        assert_eq!(point.property_net, dec("900000"), "{date}");
        assert!(point.complete, "{date}");
    }
    assert_eq!(
        gap_names(&history),
        [("property".to_string(), "2024-05-10".to_string())]
    );
}

#[test]
fn imported_totals_stay_exact_and_a_purchase_between_them_is_no_gain() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Depot", BROKER_ACCOUNT_KIND, "free_assets");
    buy(&conn, "Depot", "2024-02-10", "10", "100");
    close(&conn, "2024-02-10", "100");
    close(&conn, "2024-02-20", "110");
    import_history_csv(
        &conn,
        "date,total_net_worth\n2024-01-31,20000\n2024-02-29,21500\n",
    )
    .unwrap();

    let history = list_wealth_history_on(&conn, None, day("2024-03-05")).unwrap();
    assert_eq!(on(&history, "2024-01-31").total(), dec("20000"));
    assert_eq!(on(&history, "2024-02-10").total(), dec("20000"));
    assert_eq!(on(&history, "2024-02-20").total(), dec("20100"));
    assert_eq!(on(&history, "2024-02-29").total(), dec("21500"));
    assert!(on(&history, "2024-02-29").is_monthly_checkin);
}

#[test]
fn pillar2_certificates_hold_from_the_end_of_their_year() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Pension", CASH_ACCOUNT_KIND, "pillar2");
    upsert_pillar2_entry(&conn, "Pension", 2021, "30000").unwrap();
    upsert_pillar2_entry(&conn, "Pension", 2022, "35000").unwrap();
    let history = list_wealth_history_on(&conn, None, day("2023-02-01")).unwrap();
    assert_eq!(history.points[0].date, day("2021-12-31"));
    assert_eq!(on(&history, "2022-12-30").pillar_2, dec("30000"));
    assert_eq!(on(&history, "2022-12-31").pillar_2, dec("35000"));
}

/// Date a certificate, as if it had been entered and corrected on these days.
fn certificate(conn: &Connection, name: &str, year: i32, entered: &str, corrected: &str) {
    conn.execute(
        "UPDATE pillar2_annual_entries SET created_at = ?1, updated_at = ?2
         WHERE year = ?3 AND account_id = (SELECT id FROM accounts WHERE label = ?4)",
        params![
            format!("{entered}T10:00:00Z"),
            format!("{corrected}T10:00:00Z"),
            year,
            name
        ],
    )
    .unwrap();
}

#[test]
fn a_corrected_pillar2_value_stays_in_the_earlier_part_of_the_chart() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Savings", CASH_ACCOUNT_KIND, "free_assets");
    cash(&conn, "Savings", "2024-01-01", "1000");
    added_on(&conn, "Savings", "2024-01-01");
    account(&conn, "Pension", CASH_ACCOUNT_KIND, "pillar2");
    account(&conn, "Second pension", CASH_ACCOUNT_KIND, "pillar2");
    upsert_pillar2_entry(&conn, "Pension", 2024, "200000").unwrap();
    upsert_pillar2_entry(&conn, "Second pension", 2024, "50000").unwrap();
    for date in ["2024-03-10", "2024-08-31"] {
        record_net_worth_snapshot_on(&conn, day(date)).unwrap();
    }
    upsert_pillar2_entry(&conn, "Pension", 2024, "210000").unwrap();
    certificate(&conn, "Pension", 2024, "2024-03-10", "2024-09-05");
    certificate(&conn, "Second pension", 2024, "2024-03-10", "2024-03-10");

    let history = list_wealth_history_on(&conn, None, day("2024-09-30")).unwrap();
    for date in ["2024-03-10", "2024-08-31", "2024-09-04", "2024-09-05"] {
        let point = on(&history, date);
        assert_eq!(point.pillar_2, dec("260000"), "{date}");
        assert_eq!(point.free_assets, dec("1000"), "{date}");
        assert!(point.complete, "{date}");
    }
    assert!(!on(&history, "2024-03-09").complete);
    assert_eq!(
        gap_names(&history),
        [
            ("Pension".to_string(), "2024-03-10".to_string()),
            ("Second pension".to_string(), "2024-03-10".to_string()),
        ]
    );
}

#[test]
fn a_pillar2_value_entered_early_starts_with_its_year() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Savings", CASH_ACCOUNT_KIND, "free_assets");
    cash(&conn, "Savings", "2023-12-01", "1000");
    account(&conn, "Pension", CASH_ACCOUNT_KIND, "pillar2");
    upsert_pillar2_entry(&conn, "Pension", 2024, "200000").unwrap();
    certificate(&conn, "Pension", 2024, "2023-12-15", "2023-12-15");

    let history = list_wealth_history_on(&conn, None, day("2024-02-01")).unwrap();
    assert_eq!(on(&history, "2023-12-31").total(), dec("1000"));
    assert!(!on(&history, "2023-12-31").complete);
    assert_eq!(on(&history, "2024-01-01").total(), dec("201000"));
}

#[test]
fn a_member_sees_only_their_own_accounts() {
    let conn = open_in_memory().unwrap();
    let members = kinworth_core::list_family_members(&conn).unwrap();
    account(&conn, "Mine", CASH_ACCOUNT_KIND, "free_assets");
    account(&conn, "Theirs", CASH_ACCOUNT_KIND, "free_assets");
    set_account_owner(&conn, "Mine", members[0].id).unwrap();
    set_account_owner(&conn, "Theirs", members[1].id).unwrap();
    cash(&conn, "Mine", "2024-05-01", "100");
    cash(&conn, "Theirs", "2024-05-01", "900");
    let today = day("2024-05-03");
    let mine = list_wealth_history_on(&conn, Some(members[0].id), today).unwrap();
    let all = list_wealth_history_on(&conn, None, today).unwrap();
    assert_eq!(on(&mine, "2024-05-01").total(), dec("100"));
    assert_eq!(on(&mine, "2024-05-03").total(), dec("100"));
    assert_eq!(on(&all, "2024-05-01").total(), dec("1000"));
}

#[test]
fn long_histories_are_thinned_but_keep_month_ends() {
    let conn = open_in_memory().unwrap();
    account(&conn, "Savings", CASH_ACCOUNT_KIND, "free_assets");
    cash(&conn, "Savings", "2010-01-01", "100");
    let history = list_wealth_history_on(&conn, None, day("2024-06-10")).unwrap();
    assert!(history.points.len() < 1300, "{}", history.points.len());
    assert_eq!(on(&history, "2012-02-29").total(), dec("100"));
    assert_eq!(history.points.last().unwrap().date, day("2024-06-10"));
}
