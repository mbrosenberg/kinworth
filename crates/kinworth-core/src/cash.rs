//! Manual cash held in an account, one row per currency.
//!
//! CHF stays mirrored on `accounts.cash_balance_chf` so older callers keep
//! working. Other currencies live only in `account_cash_balances`.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use chrono_tz::Tz;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;

use crate::currency::normalize_currency;
use crate::db_util::{parse_date, parse_decimal, table_exists, timestamp};
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::settings::{get_snapshot_timezone, local_date, snapshot_today};
use crate::storage::atomically;

/// Earliest year a balance can be dated to.
const FIRST_YEAR: i32 = 1970;

const CASH_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS account_cash_balances (
    account_id INTEGER NOT NULL REFERENCES accounts(id),
    currency TEXT NOT NULL CHECK (currency GLOB '[A-Z][A-Z][A-Z]'),
    amount TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (account_id, currency)
);
";

/// `recorded_at` is when the balance was entered, `valid_from` the day it
/// counts from. Both are the same day unless an older balance was added later.
const CASH_HISTORY_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS account_cash_history (
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    currency TEXT NOT NULL CHECK (currency GLOB '[A-Z][A-Z][A-Z]'),
    valid_from TEXT NOT NULL,
    amount TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    PRIMARY KEY (account_id, currency, valid_from)
);
";

/// One manual cash balance for an account and currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountCashBalance {
    pub account_label: String,
    pub currency: String,
    pub amount: Decimal,
    pub updated_at: String,
}

/// One dated balance. It holds until the next entry of the same currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountCashEntry {
    pub account_label: String,
    pub currency: String,
    pub valid_from: NaiveDate,
    pub amount: Decimal,
    pub recorded_at: String,
}

/// Create the cash table and copy any legacy non-zero CHF balance into it.
///
/// The copy uses `INSERT OR IGNORE`, so a balance already stored for CHF is
/// left unchanged. Zero CHF balances are not copied.
pub fn ensure_account_cash(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "accounts")? {
        return Ok(());
    }
    conn.execute_batch(CASH_SCHEMA)?;
    backfill_chf(conn)?;
    Ok(())
}

/// Add the dated balances used by schema version 22.
///
/// A balance without any entry starts its history on the day it was last
/// changed. Nothing is known about the days before.
pub fn ensure_cash_history(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "accounts")? {
        return Ok(());
    }
    conn.execute_batch(CASH_HISTORY_SCHEMA)?;
    let mut stmt = conn.prepare(
        "SELECT c.account_id, c.currency, c.amount, c.updated_at, a.created_at
         FROM account_cash_balances c
         JOIN accounts a ON a.id = c.account_id
         WHERE NOT EXISTS (
            SELECT 1 FROM account_cash_history h
            WHERE h.account_id = c.account_id AND h.currency = c.currency
         )",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    let mut pending = Vec::new();
    for row in rows {
        pending.push(row?);
    }
    if pending.is_empty() {
        return Ok(());
    }
    let tz = get_snapshot_timezone(conn)?;
    for (account_id, currency, amount, updated_at, created_at) in pending {
        let valid_from = stamp_date(tz, &updated_at)?;
        conn.execute(
            "INSERT INTO account_cash_history (
                account_id, currency, valid_from, amount, recorded_at
             ) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                account_id,
                currency,
                valid_from.to_string(),
                amount,
                created_at
            ],
        )?;
    }
    Ok(())
}

/// Replace the manual balance for one account and currency from today on.
///
/// A zero amount removes the current row. CHF writes also update
/// `accounts.cash_balance_chf`. The replaced balance stays in the history.
pub fn set_account_cash(
    conn: &Connection,
    account_label: &str,
    currency: &str,
    amount: Decimal,
) -> Result<AccountCashBalance> {
    set_account_cash_on(conn, account_label, currency, amount, snapshot_today(conn)?)
}

/// Store the balance an account had from `valid_from` on.
///
/// An entry older than the latest one only fills in the past. The current
/// balance is always the amount of the latest entry.
pub fn set_account_cash_on(
    conn: &Connection,
    account_label: &str,
    currency: &str,
    amount: Decimal,
    valid_from: NaiveDate,
) -> Result<AccountCashBalance> {
    let label = account_label.trim();
    if label.is_empty() {
        return Err(Error::EmptyAccount);
    }
    let currency = normalize_currency(currency)?;
    let account_id = account_id(conn, label)?;
    let today = snapshot_today(conn)?;
    if valid_from > today || valid_from.year() < FIRST_YEAR {
        return Err(Error::InvalidBalanceDate(valid_from.to_string()));
    }
    let updated_at = timestamp();
    let stored = canonical_decimal(amount);
    atomically(conn, |conn| {
        let unchanged = valid_from == today
            && entry_before(conn, account_id, &currency, valid_from)?
                .map_or(amount.is_zero(), |previous| previous == amount);
        if unchanged {
            // Confirming the same balance is not a new entry.
            conn.execute(
                "DELETE FROM account_cash_history
                 WHERE account_id = ?1 AND currency = ?2 AND valid_from = ?3",
                params![account_id, currency, valid_from.to_string()],
            )?;
        } else {
            conn.execute(
                "INSERT INTO account_cash_history (
                    account_id, currency, valid_from, amount, recorded_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (account_id, currency, valid_from) DO UPDATE SET
                    amount = excluded.amount",
                params![
                    account_id,
                    currency,
                    valid_from.to_string(),
                    stored,
                    updated_at
                ],
            )?;
        }
        sync_current_balance(conn, account_id, &currency, &updated_at, valid_from)
    })?;
    Ok(AccountCashBalance {
        account_label: label.to_string(),
        currency,
        amount: parse_decimal(&stored)?,
        updated_at,
    })
}

/// Remove one dated balance. The entry before it then holds for longer.
pub fn delete_account_cash_entry(
    conn: &Connection,
    account_label: &str,
    currency: &str,
    valid_from: NaiveDate,
) -> Result<()> {
    let currency = normalize_currency(currency)?;
    let account_id = account_id(conn, account_label.trim())?;
    atomically(conn, |conn| {
        let deleted = conn.execute(
            "DELETE FROM account_cash_history
             WHERE account_id = ?1 AND currency = ?2 AND valid_from = ?3",
            params![account_id, currency, valid_from.to_string()],
        )?;
        if deleted == 0 {
            return Err(Error::UnknownCashEntry(valid_from.to_string()));
        }
        sync_current_balance(conn, account_id, &currency, &timestamp(), valid_from)
    })
}

/// Every dated balance, ordered by account, currency, and day.
pub fn list_account_cash_history(conn: &Connection) -> Result<Vec<AccountCashEntry>> {
    let mut stmt = conn.prepare(
        "SELECT a.label, h.currency, h.valid_from, h.amount, h.recorded_at
         FROM account_cash_history h
         JOIN accounts a ON a.id = h.account_id
         ORDER BY a.id, h.currency, h.valid_from",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        let (account_label, currency, valid_from, amount, recorded_at) = row?;
        entries.push(AccountCashEntry {
            account_label,
            currency,
            valid_from: parse_date(&valid_from)?,
            amount: parse_decimal(&amount)?,
            recorded_at,
        });
    }
    Ok(entries)
}

/// First dated balance of each foreign currency, for the daily FX series.
pub(crate) fn foreign_cash_starts(conn: &Connection) -> Result<Vec<(String, NaiveDate)>> {
    let mut starts: BTreeMap<String, NaiveDate> = BTreeMap::new();
    for entry in list_account_cash_history(conn)? {
        if entry.currency == "CHF" {
            continue;
        }
        starts
            .entry(entry.currency)
            .and_modify(|first| *first = entry.valid_from.min(*first))
            .or_insert(entry.valid_from);
    }
    Ok(starts.into_iter().collect())
}

/// Copy the latest entry into the current balance after a change on `changed`.
fn sync_current_balance(
    conn: &Connection,
    account_id: i64,
    currency: &str,
    updated_at: &str,
    changed: NaiveDate,
) -> Result<()> {
    let latest: Option<(String, String)> = conn
        .query_row(
            "SELECT valid_from, amount FROM account_cash_history
             WHERE account_id = ?1 AND currency = ?2
             ORDER BY valid_from DESC LIMIT 1",
            params![account_id, currency],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let amount = match latest {
        Some((valid_from, _)) if parse_date(&valid_from)? > changed => return Ok(()),
        Some((_, amount)) => amount,
        None => "0".to_string(),
    };
    if parse_decimal(&amount)?.is_zero() {
        conn.execute(
            "DELETE FROM account_cash_balances WHERE account_id = ?1 AND currency = ?2",
            params![account_id, currency],
        )?;
    } else {
        conn.execute(
            "INSERT INTO account_cash_balances (account_id, currency, amount, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (account_id, currency) DO UPDATE SET
                amount = excluded.amount,
                updated_at = excluded.updated_at",
            params![account_id, currency, amount, updated_at],
        )?;
    }
    if currency == "CHF" {
        conn.execute(
            "UPDATE accounts
             SET cash_balance_chf = ?1, cash_balance_updated_at = ?2
             WHERE id = ?3",
            params![amount, updated_at, account_id],
        )?;
    }
    Ok(())
}

fn entry_before(
    conn: &Connection,
    account_id: i64,
    currency: &str,
    day: NaiveDate,
) -> Result<Option<Decimal>> {
    let amount: Option<String> = conn
        .query_row(
            "SELECT amount FROM account_cash_history
             WHERE account_id = ?1 AND currency = ?2 AND valid_from < ?3
             ORDER BY valid_from DESC LIMIT 1",
            params![account_id, currency, day.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    amount.map(|text| parse_decimal(&text)).transpose()
}

/// Manual cash rows, ordered by account and currency.
///
/// `account_label` limits the list to one account. Zero balances are omitted
/// because saving zero removes the row.
pub fn list_account_cash(
    conn: &Connection,
    account_label: Option<&str>,
) -> Result<Vec<AccountCashBalance>> {
    let label = match account_label {
        Some(label) => {
            let trimmed = label.trim();
            if trimmed.is_empty() {
                return Err(Error::EmptyAccount);
            }
            account_id(conn, trimmed)?;
            Some(trimmed.to_string())
        }
        None => None,
    };
    let mut stmt = conn.prepare(
        "SELECT a.label, c.currency, c.amount, c.updated_at
         FROM account_cash_balances c
         JOIN accounts a ON a.id = c.account_id
         WHERE (?1 IS NULL OR a.label = ?1)
         ORDER BY a.id, c.currency",
    )?;
    let rows = stmt.query_map(params![label], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut balances = Vec::new();
    for row in rows {
        let (account_label, currency, amount, updated_at) = row?;
        balances.push(AccountCashBalance {
            account_label,
            currency,
            amount: parse_decimal(&amount)?,
            updated_at,
        });
    }
    Ok(balances)
}

/// CHF balance from the currency table, or the legacy account column when no
/// CHF row has been stored.
pub fn chf_cash_balance(
    conn: &Connection,
    account_label: &str,
) -> Result<(Decimal, Option<String>)> {
    let label = account_label.trim();
    if label.is_empty() {
        return Err(Error::EmptyAccount);
    }
    let row = conn
        .query_row(
            "SELECT c.amount, c.updated_at
             FROM account_cash_balances c
             JOIN accounts a ON a.id = c.account_id
             WHERE a.label = ?1 AND c.currency = 'CHF'",
            params![label],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((amount, updated_at)) = row {
        return Ok((parse_decimal(&amount)?, Some(updated_at)));
    }
    let legacy = conn
        .query_row(
            "SELECT cash_balance_chf, cash_balance_updated_at FROM accounts WHERE label = ?1",
            params![label],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?;
    let Some((amount, updated_at)) = legacy else {
        return Err(Error::UnknownAccount(label.to_string()));
    };
    Ok((parse_decimal(&amount)?, updated_at))
}

fn backfill_chf(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT id, cash_balance_chf, cash_balance_updated_at, created_at FROM accounts",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut pending = Vec::new();
    for row in rows {
        pending.push(row?);
    }
    for (account_id, amount_text, updated_at, created_at) in pending {
        let amount = parse_decimal(&amount_text)?;
        if amount.is_zero() {
            continue;
        }
        let updated_at = updated_at.unwrap_or(created_at);
        conn.execute(
            "INSERT INTO account_cash_balances (account_id, currency, amount, updated_at)
             VALUES (?1, 'CHF', ?2, ?3)
             ON CONFLICT (account_id, currency) DO NOTHING",
            params![account_id, canonical_decimal(amount), updated_at],
        )?;
    }
    Ok(())
}

/// Calendar day of a stored timestamp in `tz`.
pub(crate) fn stamp_date(tz: Tz, stamp: &str) -> Result<NaiveDate> {
    match DateTime::parse_from_rfc3339(stamp) {
        Ok(moment) => Ok(local_date(moment.with_timezone(&Utc), tz)),
        Err(_) => parse_date(stamp.get(..10).unwrap_or(stamp)),
    }
}

fn account_id(conn: &Connection, label: &str) -> Result<i64> {
    conn.query_row(
        "SELECT id FROM accounts WHERE label = ?1",
        params![label],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::UnknownAccount(label.to_string()))
}
