//! Returns of the depots, the comparison with the index, and trading costs.

mod common;

use chrono::NaiveDate;
use common::dec;
use kinworth_core::{
    analyse_depots_on, create_account, open_in_memory, AccountInput, Connection, DepotAnalysis,
    DepotRange, BROKER_ACCOUNT_KIND, WORLD_INDEX_ISIN,
};
use rusqlite::params;

const ISIN: &str = "CH00SYNTH001";

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

fn ledger() -> Connection {
    let conn = open_in_memory().unwrap();
    create_account(
        &conn,
        AccountInput {
            name: "Depot".to_string(),
            kind: BROKER_ACCOUNT_KIND.to_string(),
            category: Some("free_assets".to_string()),
            owner_id: None,
            institution: None,
        },
    )
    .unwrap();
    conn.execute(
        "INSERT INTO securities (isin, name, as_of) VALUES (?1, 'Sample', '2024-01-01')",
        [ISIN],
    )
    .unwrap();
    conn
}

fn trade(conn: &Connection, kind: &str, date: &str, shares: &str, value: &str, fees: &str) {
    let price = dec(value) / dec(shares);
    conn.execute(
        "INSERT INTO transactions (
            account_id, content_hash, trade_date, kind, currency, price, shares, amount,
            taxes, fees, isin, value, value_currency, security_name, raw_type, imported_at
         ) VALUES (
            (SELECT id FROM accounts WHERE label = 'Depot'), ?1, ?2, ?3, 'CHF', ?4, ?5, ?6,
            '0', ?7, ?8, ?6, 'CHF', 'Sample', ?3, '2024-01-01T00:00:00Z'
         )",
        params![
            format!("{kind}-{date}"),
            date,
            kind,
            price.to_string(),
            shares,
            value,
            fees,
            ISIN
        ],
    )
    .unwrap();
}

fn close(conn: &Connection, isin: &str, date: &str, price: &str) {
    close_in(conn, isin, date, price, "CHF");
}

fn close_in(conn: &Connection, isin: &str, date: &str, price: &str, currency: &str) {
    conn.execute(
        "INSERT INTO historical_security_prices
            (isin, price_date, price, currency, source, fetched_at)
         VALUES (?1, ?2, ?3, ?4, 'test', '2024-01-01T00:00:00Z')",
        params![isin, date, price, currency],
    )
    .unwrap();
}

fn fx(conn: &Connection, currency: &str, date: &str, rate: &str) {
    conn.execute(
        "INSERT INTO historical_fx_rates
            (base_currency, quote_currency, rate_date, rate, source, fetched_at)
         VALUES (?1, 'CHF', ?2, ?3, 'test', '2024-01-01T00:00:00Z')",
        params![currency, date, rate],
    )
    .unwrap();
}

fn analyse(conn: &Connection, range: DepotRange, today: &str) -> DepotAnalysis {
    analyse_depots_on(conn, None, range, day(today)).unwrap()
}

#[test]
fn an_empty_ledger_has_nothing_to_analyse() {
    let analysis = analyse(&ledger(), DepotRange::Max, "2024-06-30");
    assert_eq!(analysis.from, None);
    assert_eq!(analysis.depot_return, None);
    assert!(analysis.points.is_empty());
}

#[test]
fn a_later_payment_changes_only_the_personal_return() {
    let conn = ledger();
    trade(&conn, "Buy", "2024-01-02", "10", "1000", "5");
    // Much more money comes in after the price has doubled, and then it falls by half.
    trade(&conn, "Buy", "2024-02-01", "50", "10000", "20");
    for (date, price) in [
        ("2024-01-02", "100"),
        ("2024-02-01", "200"),
        ("2024-03-01", "100"),
    ] {
        close(&conn, ISIN, date, price);
    }

    let analysis = analyse(&conn, DepotRange::Max, "2024-03-01");
    assert_eq!(analysis.from, Some(day("2024-01-01")));
    assert_eq!(analysis.depot_return.unwrap().total_pct, dec("0"));
    assert_eq!(analysis.depot_return.unwrap().per_year_pct, None);
    let personal = analysis.personal_return.unwrap().total_pct;
    assert!(personal < dec("-60"), "{personal}");
    assert_eq!(analysis.trading_fees_chf, dec("25"));
    assert_eq!(analysis.trades, 2);
    assert_eq!(analysis.index_return, None);
}

#[test]
fn without_payments_both_returns_agree_and_dividends_count() {
    let conn = ledger();
    trade(&conn, "Buy", "2023-03-01", "10", "1000", "5");
    trade(&conn, "Dividend", "2024-01-15", "10", "50", "0");
    close(&conn, ISIN, "2023-03-01", "100");
    close(&conn, ISIN, "2024-01-15", "100");

    // The purchase and its fee lie before the period.
    let analysis = analyse(&conn, DepotRange::YearToDate, "2024-01-15");
    assert_eq!(analysis.from, Some(day("2024-01-01")));
    assert_eq!(analysis.depot_return.unwrap().total_pct, dec("5"));
    assert_eq!(analysis.personal_return.unwrap().total_pct, dec("5"));
    assert_eq!(analysis.dividends_chf, dec("50"));
    assert_eq!(analysis.trading_fees_chf, dec("0"));
    assert_eq!(analysis.trades, 0);
}

#[test]
fn a_sale_does_not_change_the_growth() {
    let conn = ledger();
    trade(&conn, "Buy", "2024-01-02", "10", "1000", "0");
    trade(&conn, "Sell", "2024-02-01", "10", "1100", "0");
    close(&conn, ISIN, "2024-01-02", "100");
    close(&conn, ISIN, "2024-02-01", "110");

    let analysis = analyse(&conn, DepotRange::Max, "2024-06-30");
    assert_eq!(analysis.depot_return.unwrap().total_pct, dec("10"));
}

#[test]
fn a_period_of_two_years_has_a_yearly_return() {
    let conn = ledger();
    trade(&conn, "Buy", "2022-01-01", "10", "1000", "0");
    close(&conn, ISIN, "2022-01-01", "100");
    close(&conn, ISIN, "2023-12-31", "121");

    let analysis = analyse(&conn, DepotRange::ThreeYears, "2023-12-31");
    for growth in [analysis.depot_return, analysis.personal_return] {
        let growth = growth.unwrap();
        assert_eq!(growth.total_pct, dec("21"));
        let per_year = growth.per_year_pct.unwrap();
        assert!((per_year - dec("10")).abs() < dec("0.05"), "{per_year}");
    }
}

#[test]
fn the_index_is_compared_over_the_same_days_and_ends_with_its_closes() {
    let conn = ledger();
    trade(&conn, "Buy", "2024-01-02", "10", "1000", "0");
    close(&conn, ISIN, "2024-01-02", "100");
    close(&conn, ISIN, "2024-01-31", "110");
    close(&conn, WORLD_INDEX_ISIN, "2023-12-29", "80");
    close(&conn, WORLD_INDEX_ISIN, "2024-01-31", "84");

    let analysis = analyse(&conn, DepotRange::Max, "2024-01-31");
    assert_eq!(analysis.depot_return.unwrap().total_pct, dec("10"));
    assert_eq!(analysis.index_return.unwrap().total_pct, dec("5"));
    assert_eq!(analysis.points[0].index_pct, Some(dec("0")));

    let later = analyse(&conn, DepotRange::Max, "2024-02-20");
    assert_eq!(later.index_return, None);
}

#[test]
fn a_weekend_or_holiday_on_the_period_start_still_compares_the_index() {
    let conn = ledger();
    // The first purchase is a Tuesday. The max period starts on New Year's Day.
    trade(&conn, "Buy", "2024-01-02", "10", "1000", "0");
    close(&conn, ISIN, "2024-01-02", "100");
    close(&conn, ISIN, "2024-01-31", "110");
    close_in(&conn, WORLD_INDEX_ISIN, "2024-01-02", "80", "EUR");
    close_in(&conn, WORLD_INDEX_ISIN, "2024-01-31", "84", "EUR");
    fx(&conn, "EUR", "2024-01-02", "0.95");
    fx(&conn, "EUR", "2024-01-31", "0.95");

    let analysis = analyse(&conn, DepotRange::Max, "2024-01-31");
    assert_eq!(analysis.from, Some(day("2024-01-01")));
    assert_eq!(analysis.index_return.unwrap().total_pct, dec("5"));
    assert_eq!(analysis.points[0].index_pct, Some(dec("0")));
}

#[test]
fn a_weekend_at_the_end_of_the_period_keeps_the_last_index_close() {
    let conn = ledger();
    trade(&conn, "Buy", "2024-01-02", "10", "1000", "0");
    close(&conn, ISIN, "2024-01-02", "100");
    close(&conn, ISIN, "2024-02-02", "110");
    close(&conn, WORLD_INDEX_ISIN, "2023-12-29", "80");
    close(&conn, WORLD_INDEX_ISIN, "2024-02-02", "84");

    // 3 February 2024 is a Saturday, and the last close is Friday.
    let analysis = analyse(&conn, DepotRange::Max, "2024-02-03");
    assert_eq!(analysis.index_return.unwrap().total_pct, dec("5"));
}
