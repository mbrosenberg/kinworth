//! Annual Pillar 2 pension-certificate values.
//!
//! Each row is one calendar year and one CHF amount for a Pillar 2 account.
//! The highest stored year is the account's current value. Cash balances on
//! that account stay in the ledger and apply again only when every annual
//! entry has been deleted. A depot takes no annual value, because its positions
//! make up its value already.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use chrono::{Datelike, NaiveDate};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;

use crate::accounts::{
    get_ledger_account, list_ledger_accounts, CASH_ACCOUNT_KIND, CATEGORY_PILLAR2,
};
use crate::db_util::{add_column_if_missing, table_exists, timestamp};
use crate::decimal_util::{canonical_decimal, parse_localized_decimal};
use crate::error::{Error, Result};
use crate::history::{NetWorthSnapshot, SNAPSHOT_SOURCE_MANUAL};
use crate::manual::list_manual_items;
use crate::settings::{get_base_currency, snapshot_today};

/// Inclusive lower bound for a stored certificate year.
pub const PILLAR2_YEAR_MIN: i32 = 1970;
/// Inclusive upper bound for a stored certificate year.
pub const PILLAR2_YEAR_MAX: i32 = 2100;

const PILLAR2_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS pillar2_annual_entries (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    year INTEGER NOT NULL CHECK (year >= 1970 AND year <= 2100),
    value_chf TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (account_id, year)
);
";

/// One annual Pillar 2 certificate value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pillar2AnnualEntry {
    pub id: i64,
    pub account_id: i64,
    pub account_label: String,
    pub year: i32,
    pub value_chf: Decimal,
    /// When this year was first entered. A later correction keeps it.
    pub created_at: String,
    pub updated_at: String,
}

/// The current Pillar 2 value taken from the highest stored year.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pillar2LatestValue {
    pub account_label: String,
    pub year: i32,
    pub value_chf: Decimal,
    pub updated_at: String,
}

/// Create the annual-entry table. Existing rows are left in place.
pub fn ensure_pillar2_annual_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(PILLAR2_SCHEMA)?;
    Ok(())
}

/// Add the day of the first entry used by schema version 25.
///
/// The ledger only knows when an existing row was last changed, so that is
/// where such a row starts.
pub fn ensure_pillar2_created_at(conn: &Connection) -> Result<()> {
    add_column_if_missing(
        conn,
        "pillar2_annual_entries",
        "created_at",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    conn.execute(
        "UPDATE pillar2_annual_entries SET created_at = updated_at WHERE created_at = ''",
        [],
    )?;
    Ok(())
}

/// Annual entries for one account, newest year first.
pub fn list_pillar2_entries(
    conn: &Connection,
    account_label: &str,
) -> Result<Vec<Pillar2AnnualEntry>> {
    let account = require_pillar2_account(conn, account_label)?;
    list_entries_for_account(conn, account.0, &account.1)
}

/// Every annual entry, ordered by account and newest year first.
pub fn list_all_pillar2_entries(conn: &Connection) -> Result<Vec<Pillar2AnnualEntry>> {
    if !table_exists(conn, "pillar2_annual_entries")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT e.id, e.account_id, a.label, e.year, e.value_chf, e.created_at, e.updated_at
         FROM pillar2_annual_entries e
         JOIN accounts a ON a.id = e.account_id
         ORDER BY a.id, e.year DESC",
    )?;
    let rows = stmt.query_map([], map_entry)?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(parse_entry(row?)?);
    }
    Ok(entries)
}

/// Insert or overwrite one year's CHF value of a cash account. A correction
/// keeps `created_at`.
///
/// An older ledger may hold values for a depot. They stay readable and can be
/// deleted, but no new one is accepted.
pub fn upsert_pillar2_entry(
    conn: &Connection,
    account_label: &str,
    year: i32,
    value_chf: &str,
) -> Result<Pillar2AnnualEntry> {
    let (account_id, label) = require_pillar2_account(conn, account_label)?;
    if get_ledger_account(conn, &label)?.kind != CASH_ACCOUNT_KIND {
        return Err(Error::Pillar2AccountRequired(label));
    }
    let year = validate_year(year)?;
    let amount = parse_value(value_chf)?;
    let updated_at = timestamp();
    conn.execute(
        "INSERT INTO pillar2_annual_entries (account_id, year, value_chf, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT (account_id, year) DO UPDATE SET
            value_chf = excluded.value_chf,
            updated_at = excluded.updated_at",
        params![account_id, year, canonical_decimal(amount), updated_at],
    )?;
    get_entry(conn, account_id, &label, year)
}

/// Remove one year's value. Missing years are reported as unknown.
pub fn delete_pillar2_entry(conn: &Connection, account_label: &str, year: i32) -> Result<()> {
    let (account_id, _) = require_pillar2_account(conn, account_label)?;
    let year = validate_year(year)?;
    let deleted = conn.execute(
        "DELETE FROM pillar2_annual_entries WHERE account_id = ?1 AND year = ?2",
        params![account_id, year],
    )?;
    if deleted == 0 {
        return Err(Error::UnknownPillar2Entry { year });
    }
    Ok(())
}

/// Highest-year value for each Pillar 2 account that has at least one entry.
///
/// Years after the Zurich calendar year are ignored so a planned future
/// certificate cannot replace the current balance.
pub fn latest_pillar2_values(conn: &Connection) -> Result<HashMap<String, Pillar2LatestValue>> {
    let current_year = snapshot_today(conn)?.year();
    let mut latest = HashMap::new();
    for entry in list_all_pillar2_entries(conn)? {
        if entry.year > current_year {
            continue;
        }
        latest
            .entry(entry.account_label.clone())
            .or_insert_with(|| Pillar2LatestValue {
                account_label: entry.account_label.clone(),
                year: entry.year,
                value_chf: entry.value_chf,
                updated_at: entry.updated_at.clone(),
            });
    }
    Ok(latest)
}

/// Count annual entries that belong to the given accounts.
pub fn count_pillar2_entries_for_accounts(conn: &Connection, account_ids: &[i64]) -> Result<i64> {
    if !table_exists(conn, "pillar2_annual_entries")? {
        return Ok(0);
    }
    let mut total = 0i64;
    for account_id in account_ids {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pillar2_annual_entries WHERE account_id = ?1",
            params![account_id],
            |row| row.get(0),
        )?;
        total += count;
    }
    Ok(total)
}

/// True when at least one annual Pillar 2 value is stored.
pub fn ledger_has_pillar2_entries(conn: &Connection) -> Result<bool> {
    if !table_exists(conn, "pillar2_annual_entries")? {
        return Ok(false);
    }
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM pillar2_annual_entries", [], |row| {
        row.get(0)
    })?;
    Ok(count > 0)
}

/// Merge annual certificate years into a history series without writing snapshots.
///
/// A past year is placed on `YYYY-12-31`. The current year is placed on today.
/// Dates that already have a stored snapshot stay unchanged.
pub fn merge_pillar2_annual_history(
    conn: &Connection,
    owner_id: Option<i64>,
    snapshots: Vec<NetWorthSnapshot>,
) -> Result<Vec<NetWorthSnapshot>> {
    let entries = list_all_pillar2_entries(conn)?;
    if entries.is_empty() {
        return Ok(snapshots);
    }
    let accounts = list_ledger_accounts(conn)?;
    let scoped: Vec<_> = accounts
        .iter()
        .filter(|account| account.category == CATEGORY_PILLAR2)
        .filter(|account| owner_id.is_none_or(|id| account.owner_id == Some(id)))
        .collect();
    if scoped.is_empty() {
        return Ok(snapshots);
    }
    let scoped_labels: HashSet<&str> = scoped
        .iter()
        .map(|account| account.label.as_str())
        .collect();
    let scoped_entries: Vec<&Pillar2AnnualEntry> = entries
        .iter()
        .filter(|entry| scoped_labels.contains(entry.account_label.as_str()))
        .collect();
    if scoped_entries.is_empty() {
        return Ok(snapshots);
    }

    let today = snapshot_today(conn)?;
    let current_year = today.year();
    let mut years: Vec<i32> = scoped_entries.iter().map(|entry| entry.year).collect();
    years.sort_unstable();
    years.dedup();

    let mut existing: HashSet<NaiveDate> = snapshots.iter().map(|row| row.snapshot_date).collect();
    let latest_annual = latest_annual_sum(&scoped_entries, current_year);
    let entry_labels: HashSet<&str> = scoped_entries
        .iter()
        .map(|entry| entry.account_label.as_str())
        .collect();
    let other_pillar2 = other_pillar2_now(conn, owner_id, &entry_labels)?;
    let base = get_base_currency(conn)?;
    let mut merged = snapshots;

    for year in years {
        let date = if year < current_year {
            NaiveDate::from_ymd_opt(year, 12, 31).ok_or_else(|| {
                Error::Data(format!("invalid Pillar 2 history date for year {year}"))
            })?
        } else if year == current_year {
            today
        } else {
            continue;
        };
        if existing.contains(&date) {
            continue;
        }
        let annual = annual_sum_for_year(&scoped_entries, year);
        let nearest = nearest_snapshot(&merged, date);
        let point = synthetic_point(
            date,
            &base,
            owner_id,
            annual,
            latest_annual,
            other_pillar2,
            nearest,
        );
        existing.insert(date);
        merged.push(point);
    }
    merged.sort_by_key(|row| row.snapshot_date);
    Ok(merged)
}

fn synthetic_point(
    date: NaiveDate,
    base: &str,
    owner_id: Option<i64>,
    annual: Decimal,
    latest_annual: Decimal,
    other_pillar2: Decimal,
    nearest: Option<&NetWorthSnapshot>,
) -> NetWorthSnapshot {
    let pillar2 = annual + other_pillar2;
    let (free, pillar3a, invested, crypto, manuals, liabilities, unrealized) = match nearest {
        Some(row) => (
            row.free_assets.unwrap_or(Decimal::ZERO),
            row.pillar_3a.unwrap_or(Decimal::ZERO),
            row.invested_assets,
            row.crypto_total,
            row.manual_assets,
            row.liabilities,
            row.unrealized_pnl,
        ),
        None => (
            Decimal::ZERO,
            Decimal::ZERO,
            Decimal::ZERO,
            Decimal::ZERO,
            other_pillar2,
            Decimal::ZERO,
            Decimal::ZERO,
        ),
    };
    let previous_pillar2 = nearest
        .and_then(|row| row.pillar_2)
        .unwrap_or(latest_annual + other_pillar2);
    let previous_total = nearest
        .map(|row| row.total_net_worth)
        .unwrap_or(previous_pillar2);
    let total = previous_total - previous_pillar2 + pillar2;
    // Replace the annual cash already represented by the nearest point, not
    // today's latest certificate. Later synthetic years would otherwise subtract
    // the current value from an older year's cash total.
    let previous_annual = previous_pillar2 - other_pillar2;
    let cash = nearest
        .map(|row| row.cash_total - previous_annual + annual)
        .unwrap_or(annual);
    NetWorthSnapshot {
        snapshot_date: date,
        base_currency: base.to_string(),
        owner_id,
        total_net_worth: total,
        invested_assets: invested,
        cash_total: cash.max(Decimal::ZERO),
        crypto_total: crypto,
        unrealized_pnl: unrealized,
        recorded_at: format!("{date}T00:00:00Z"),
        manual_assets: manuals,
        liabilities,
        free_assets: Some(free),
        pillar_3a: Some(pillar3a),
        pillar_2: Some(pillar2),
        is_monthly_checkin: false,
        checkin_note: None,
        source: SNAPSHOT_SOURCE_MANUAL.to_string(),
    }
}

fn nearest_snapshot(snapshots: &[NetWorthSnapshot], date: NaiveDate) -> Option<&NetWorthSnapshot> {
    snapshots
        .iter()
        .filter(|row| row.snapshot_date <= date)
        .max_by_key(|row| row.snapshot_date)
}

fn annual_sum_for_year(entries: &[&Pillar2AnnualEntry], year: i32) -> Decimal {
    let mut by_account: HashMap<&str, (i32, Decimal)> = HashMap::new();
    for entry in entries {
        if entry.year > year {
            continue;
        }
        by_account
            .entry(entry.account_label.as_str())
            .and_modify(|current| {
                if entry.year > current.0 {
                    *current = (entry.year, entry.value_chf);
                }
            })
            .or_insert((entry.year, entry.value_chf));
    }
    by_account.values().map(|(_, value)| *value).sum()
}

fn latest_annual_sum(entries: &[&Pillar2AnnualEntry], current_year: i32) -> Decimal {
    let mut by_account: HashMap<&str, (i32, Decimal)> = HashMap::new();
    for entry in entries {
        if entry.year > current_year {
            continue;
        }
        by_account
            .entry(entry.account_label.as_str())
            .and_modify(|current| {
                if entry.year > current.0 {
                    *current = (entry.year, entry.value_chf);
                }
            })
            .or_insert((entry.year, entry.value_chf));
    }
    by_account.values().map(|(_, value)| *value).sum()
}

fn other_pillar2_now(
    conn: &Connection,
    owner_id: Option<i64>,
    annual_labels: &HashSet<&str>,
) -> Result<Decimal> {
    let mut total = Decimal::ZERO;
    for item in list_manual_items(conn)? {
        if item.category != CATEGORY_PILLAR2 || item.is_liability {
            continue;
        }
        if owner_id.is_some_and(|id| item.owner_id != id) {
            continue;
        }
        if item.currency == "CHF" {
            total += item.amount;
        }
    }
    for account in list_ledger_accounts(conn)? {
        if account.category != CATEGORY_PILLAR2 {
            continue;
        }
        if owner_id.is_some_and(|id| account.owner_id != Some(id)) {
            continue;
        }
        if annual_labels.contains(account.label.as_str()) {
            continue;
        }
        if let Ok((amount, _)) = crate::cash::chf_cash_balance(conn, &account.label) {
            total += amount;
        }
    }
    Ok(total)
}

fn require_pillar2_account(conn: &Connection, account_label: &str) -> Result<(i64, String)> {
    let account = get_ledger_account(conn, account_label)?;
    if account.category != CATEGORY_PILLAR2 {
        return Err(Error::Pillar2AccountRequired(account.label));
    }
    let id = crate::accounts::account_id(conn, &account.label)?
        .ok_or_else(|| Error::UnknownAccount(account.label.clone()))?;
    Ok((id, account.label))
}

fn list_entries_for_account(
    conn: &Connection,
    account_id: i64,
    label: &str,
) -> Result<Vec<Pillar2AnnualEntry>> {
    if !table_exists(conn, "pillar2_annual_entries")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT id, account_id, year, value_chf, created_at, updated_at
         FROM pillar2_annual_entries
         WHERE account_id = ?1
         ORDER BY year DESC",
    )?;
    let rows = stmt.query_map(params![account_id], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i32>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        let (id, account_id, year, value_chf, created_at, updated_at) = row?;
        entries.push(Pillar2AnnualEntry {
            id,
            account_id,
            account_label: label.to_string(),
            year,
            value_chf: parse_stored_decimal(value_chf)?,
            created_at,
            updated_at,
        });
    }
    Ok(entries)
}

fn get_entry(
    conn: &Connection,
    account_id: i64,
    label: &str,
    year: i32,
) -> Result<Pillar2AnnualEntry> {
    list_entries_for_account(conn, account_id, label)?
        .into_iter()
        .find(|entry| entry.year == year)
        .ok_or(Error::UnknownPillar2Entry { year })
}

fn validate_year(year: i32) -> Result<i32> {
    if (PILLAR2_YEAR_MIN..=PILLAR2_YEAR_MAX).contains(&year) {
        Ok(year)
    } else {
        Err(Error::InvalidPillar2Year(year))
    }
}

fn parse_value(raw: &str) -> Result<Decimal> {
    let amount = parse_localized_decimal(raw).ok_or(Error::InvalidPillar2Value)?;
    if amount.is_sign_negative() {
        return Err(Error::InvalidPillar2Value);
    }
    Ok(amount)
}

fn parse_stored_decimal(value: String) -> Result<Decimal> {
    Decimal::from_str(&value).map_err(|_| Error::Data(format!("invalid stored decimal '{value}'")))
}

type EntryRow = (i64, i64, String, i32, String, String, String);

fn map_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<EntryRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
    ))
}

fn parse_entry(row: EntryRow) -> Result<Pillar2AnnualEntry> {
    let (id, account_id, account_label, year, value_chf, created_at, updated_at) = row;
    Ok(Pillar2AnnualEntry {
        id,
        account_id,
        account_label,
        year,
        value_chf: parse_stored_decimal(value_chf)?,
        created_at,
        updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{create_account, AccountInput, BROKER_ACCOUNT_KIND};
    use crate::cash::set_account_cash;
    use crate::family::list_family_members;
    use crate::history::record_net_worth_snapshot;
    use crate::institutions::{delete_account, preview_account_delete};
    use crate::manual::{create_manual_item, ManualItemInput};
    use crate::pricing::{CachePolicy, CachingPricingService, NoopProvider};
    use crate::storage::open_in_memory;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    fn pillar2_cash(conn: &Connection, name: &str, owner_id: Option<i64>) -> String {
        create_account(
            conn,
            AccountInput {
                name: name.to_string(),
                kind: CASH_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_PILLAR2.to_string()),
                owner_id,
                institution: None,
            },
        )
        .unwrap()
        .label
    }

    fn value_now(conn: &Connection) -> crate::pricing::PortfolioValuation {
        let pricing = CachingPricingService::new(NoopProvider, NoopProvider);
        pricing
            .value_portfolio(conn, None, &CachePolicy::default())
            .unwrap()
    }

    #[test]
    fn upsert_overwrites_an_existing_year() {
        let conn = open_in_memory().unwrap();
        let key = pillar2_cash(&conn, "Vested benefits", None);
        upsert_pillar2_entry(&conn, &key, 2026, "32000").unwrap();
        let updated = upsert_pillar2_entry(&conn, &key, 2026, "35100.50").unwrap();
        assert_eq!(updated.value_chf, dec("35100.50"));
        let listed = list_pillar2_entries(&conn, &key).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].year, 2026);
        assert_eq!(listed[0].value_chf, dec("35100.50"));
    }

    #[test]
    fn highest_year_is_the_current_account_value() {
        let conn = open_in_memory().unwrap();
        let key = pillar2_cash(&conn, "Vested benefits", None);
        set_account_cash(&conn, &key, "CHF", dec("10000")).unwrap();
        upsert_pillar2_entry(&conn, &key, 2024, "25000").unwrap();
        upsert_pillar2_entry(&conn, &key, 2026, "32000").unwrap();
        upsert_pillar2_entry(&conn, &key, 2025, "28000").unwrap();
        let latest = latest_pillar2_values(&conn).unwrap();
        assert_eq!(latest[&key].year, 2026);
        assert_eq!(latest[&key].value_chf, dec("32000"));
        let valuation = value_now(&conn);
        assert_eq!(valuation.cash_total, Some(dec("32000")));
        assert_eq!(valuation.portfolio_total, Some(dec("32000")));
    }

    #[test]
    fn annual_entries_do_not_double_count_cash_or_manual_items() {
        let conn = open_in_memory().unwrap();
        let key = pillar2_cash(&conn, "Vested benefits", None);
        set_account_cash(&conn, &key, "CHF", dec("30000")).unwrap();
        create_manual_item(
            &conn,
            ManualItemInput {
                name: "Sample pension fund".to_string(),
                category: CATEGORY_PILLAR2.to_string(),
                is_liability: None,
                amount: dec("5000"),
                currency: "CHF".to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        upsert_pillar2_entry(&conn, &key, 2026, "32000").unwrap();
        let valuation = value_now(&conn);
        assert_eq!(valuation.cash_total, Some(dec("32000")));
        assert_eq!(valuation.manual_assets_total, Some(dec("5000")));
        assert_eq!(valuation.portfolio_total, Some(dec("37000")));
        let snapshot = record_net_worth_snapshot(&conn).unwrap();
        assert_eq!(snapshot.pillar_2, Some(dec("37000")));
        assert_eq!(snapshot.total_net_worth, dec("37000"));
    }

    #[test]
    fn deleting_every_entry_falls_back_to_cash() {
        let conn = open_in_memory().unwrap();
        let key = pillar2_cash(&conn, "Vested benefits", None);
        set_account_cash(&conn, &key, "CHF", dec("12000")).unwrap();
        upsert_pillar2_entry(&conn, &key, 2026, "32000").unwrap();
        delete_pillar2_entry(&conn, &key, 2026).unwrap();
        assert!(list_pillar2_entries(&conn, &key).unwrap().is_empty());
        let valuation = value_now(&conn);
        assert_eq!(valuation.cash_total, Some(dec("12000")));
    }

    #[test]
    fn owner_filter_keeps_each_person_on_their_own_entries() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let person_b = members[1].id;
        let account_a = pillar2_cash(&conn, "Pension A", Some(person_a));
        let account_b = pillar2_cash(&conn, "Pension B", Some(person_b));
        upsert_pillar2_entry(&conn, &account_a, 2026, "20000").unwrap();
        upsert_pillar2_entry(&conn, &account_b, 2026, "15000").unwrap();
        let snapshot = record_net_worth_snapshot(&conn).unwrap();
        assert_eq!(snapshot.pillar_2, Some(dec("35000")));
        let history_a = merge_pillar2_annual_history(&conn, Some(person_a), Vec::new()).unwrap();
        assert_eq!(history_a.last().unwrap().pillar_2, Some(dec("20000")));
        let history_b = merge_pillar2_annual_history(&conn, Some(person_b), Vec::new()).unwrap();
        assert_eq!(history_b.last().unwrap().pillar_2, Some(dec("15000")));
    }

    #[test]
    fn deleting_an_account_cascades_annual_entries() {
        let conn = open_in_memory().unwrap();
        let key = pillar2_cash(&conn, "Vested benefits", None);
        upsert_pillar2_entry(&conn, &key, 2025, "28000").unwrap();
        upsert_pillar2_entry(&conn, &key, 2026, "32000").unwrap();
        let preview = preview_account_delete(&conn, &key).unwrap();
        assert_eq!(preview.pillar2_entry_count, 2);
        delete_account(&conn, &key).unwrap();
        let leftover: i64 = conn
            .query_row("SELECT COUNT(*) FROM pillar2_annual_entries", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(leftover, 0);
    }

    #[test]
    fn rejects_a_non_pillar2_account_and_an_invalid_year() {
        let conn = open_in_memory().unwrap();
        create_account(
            &conn,
            AccountInput {
                name: "Everyday".to_string(),
                kind: CASH_ACCOUNT_KIND.to_string(),
                category: Some("free_assets".to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        let err = upsert_pillar2_entry(&conn, "Everyday", 2026, "100").unwrap_err();
        assert!(matches!(err, Error::Pillar2AccountRequired(_)));
        let key = pillar2_cash(&conn, "Vested benefits", None);
        let err = upsert_pillar2_entry(&conn, &key, 1969, "100").unwrap_err();
        assert!(matches!(err, Error::InvalidPillar2Year(1969)));
        let err = upsert_pillar2_entry(&conn, &key, 2026, "-1").unwrap_err();
        assert!(matches!(err, Error::InvalidPillar2Value));
    }

    #[test]
    fn a_depot_takes_no_new_value_and_an_older_one_can_be_deleted() {
        let conn = open_in_memory().unwrap();
        let key = create_account(
            &conn,
            AccountInput {
                name: "Vested benefits depot".to_string(),
                kind: BROKER_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_PILLAR2.to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap()
        .label;
        let err = upsert_pillar2_entry(&conn, &key, 2025, "80000").unwrap_err();
        assert!(matches!(err, Error::Pillar2AccountRequired(_)));

        // Earlier versions stored such a value.
        let account_id = crate::accounts::account_id(&conn, &key).unwrap();
        conn.execute(
            "INSERT INTO pillar2_annual_entries (account_id, year, value_chf, updated_at)
             VALUES (?1, 2025, '80000', '2025-06-01T00:00:00Z')",
            params![account_id],
        )
        .unwrap();
        assert_eq!(list_pillar2_entries(&conn, &key).unwrap().len(), 1);
        assert_eq!(value_now(&conn).cash_total, Some(dec("80000")));
        delete_pillar2_entry(&conn, &key, 2025).unwrap();
        assert!(list_pillar2_entries(&conn, &key).unwrap().is_empty());
    }

    #[test]
    fn history_merge_adds_year_end_points_without_rewriting_snapshots() {
        let conn = open_in_memory().unwrap();
        let key = pillar2_cash(&conn, "Vested benefits", None);
        upsert_pillar2_entry(&conn, &key, 2024, "25000").unwrap();
        upsert_pillar2_entry(&conn, &key, 2025, "28000").unwrap();
        upsert_pillar2_entry(&conn, &key, 2026, "32000").unwrap();
        let stored = record_net_worth_snapshot(&conn).unwrap();
        let listed = crate::history::list_net_worth_history(&conn).unwrap();
        assert_eq!(listed.len(), 1);
        let merged = merge_pillar2_annual_history(&conn, None, listed).unwrap();
        assert!(merged.iter().any(|row| {
            row.snapshot_date.to_string() == "2024-12-31"
                && row.pillar_2 == Some(dec("25000"))
                && row.cash_total == dec("25000")
        }));
        assert!(merged.iter().any(|row| {
            row.snapshot_date.to_string() == "2025-12-31"
                && row.pillar_2 == Some(dec("28000"))
                && row.cash_total == dec("28000")
        }));
        let today = merged
            .iter()
            .find(|row| row.snapshot_date == stored.snapshot_date)
            .unwrap();
        assert_eq!(today.total_net_worth, stored.total_net_worth);
        assert_eq!(today.pillar_2, stored.pillar_2);
        let stored_again = crate::history::list_net_worth_history(&conn).unwrap();
        assert_eq!(stored_again.len(), 1);

        let without_snapshots = merge_pillar2_annual_history(&conn, None, Vec::new()).unwrap();
        assert_eq!(without_snapshots.len(), 3);
        assert_eq!(without_snapshots[0].cash_total, dec("25000"));
        assert_eq!(without_snapshots[1].cash_total, dec("28000"));
        assert_eq!(without_snapshots[2].cash_total, dec("32000"));
        assert_eq!(without_snapshots[2].pillar_2, Some(dec("32000")));
    }

    #[test]
    fn cash_pillar2_accounts_without_annual_entries_stay_in_history() {
        let conn = open_in_memory().unwrap();
        let certified = pillar2_cash(&conn, "Vested benefits", None);
        let cash_only = pillar2_cash(&conn, "Employer plan", None);
        set_account_cash(&conn, &cash_only, "CHF", dec("8000")).unwrap();
        upsert_pillar2_entry(&conn, &certified, 2024, "25000").unwrap();
        upsert_pillar2_entry(&conn, &certified, 2026, "32000").unwrap();
        let merged = merge_pillar2_annual_history(&conn, None, Vec::new()).unwrap();
        let year_end = merged
            .iter()
            .find(|row| row.snapshot_date.to_string() == "2024-12-31")
            .unwrap();
        assert_eq!(year_end.pillar_2, Some(dec("33000")));
        assert_eq!(year_end.total_net_worth, dec("33000"));
    }

    #[test]
    fn pre_snapshot_years_do_not_copy_later_non_pillar2_wealth() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        set_account_cash(&conn, "Joint Savings", "CHF", dec("5000")).unwrap();
        let key = pillar2_cash(&conn, "Vested benefits", None);
        upsert_pillar2_entry(&conn, &key, 2024, "25000").unwrap();
        upsert_pillar2_entry(&conn, &key, 2026, "32000").unwrap();
        let stored = record_net_worth_snapshot(&conn).unwrap();
        assert_eq!(stored.free_assets, Some(dec("5000")));
        let listed = crate::history::list_net_worth_history(&conn).unwrap();
        let merged = merge_pillar2_annual_history(&conn, None, listed).unwrap();
        let year_end = merged
            .iter()
            .find(|row| row.snapshot_date.to_string() == "2024-12-31")
            .unwrap();
        assert_eq!(year_end.pillar_2, Some(dec("25000")));
        assert_eq!(year_end.free_assets, Some(Decimal::ZERO));
        assert_eq!(year_end.cash_total, dec("25000"));
        assert_eq!(year_end.total_net_worth, dec("25000"));
        let today = merged
            .iter()
            .find(|row| row.snapshot_date == stored.snapshot_date)
            .unwrap();
        assert_eq!(today.free_assets, stored.free_assets);
        assert_eq!(today.total_net_worth, stored.total_net_worth);
    }

    #[test]
    fn a_future_certificate_year_does_not_replace_the_current_balance() {
        let conn = open_in_memory().unwrap();
        let key = pillar2_cash(&conn, "Vested benefits", None);
        let current_year = snapshot_today(&conn).unwrap().year();
        upsert_pillar2_entry(&conn, &key, current_year, "32000").unwrap();
        upsert_pillar2_entry(&conn, &key, current_year + 1, "40000").unwrap();
        let latest = latest_pillar2_values(&conn).unwrap();
        assert_eq!(latest[&key].year, current_year);
        assert_eq!(latest[&key].value_chf, dec("32000"));
        let valuation = value_now(&conn);
        assert_eq!(valuation.cash_total, Some(dec("32000")));
    }
}
