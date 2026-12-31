//! Daily net-worth snapshots for the dashboard timeline.
//!
//! Each row stores exact decimal text for one calendar date, one base
//! currency, and one owner scope. A `NULL` `owner_id` is the household total.
//! A snapshot records the valued net worth even when some positions have no
//! live price. The ledger does not invent a total when nothing can be valued,
//! and it records nothing while a liability has no base-currency value.
//!
//! "Today" is the local calendar date in the snapshot time zone (see
//! [`crate::settings::snapshot_today`]), not the UTC date.

use std::collections::HashMap;

use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;

use crate::accounts::{list_ledger_accounts, CATEGORY_PILLAR3A};
use crate::crypto::list_crypto_holdings;
use crate::csv_text::restore_csv_text;
use crate::db_util::{column_exists, parse_date, parse_decimal, timestamp};
use crate::decimal_util::{canonical_decimal, parse_localized_decimal};
use crate::error::{Error, Result};
use crate::family::{get_family_member, list_family_members};
use crate::manual::CATEGORY_PILLAR2;
use crate::pricing::{
    combine_valued, net_worth, CachePolicy, CachingPricingService, NoopProvider, PartialSum,
    PortfolioValuation,
};
use crate::settings::{get_base_currency, snapshot_today};
use crate::storage::list_positions;

/// Snapshot written by the daily scheduler or a price refresh.
pub const SNAPSHOT_SOURCE_AUTO: &str = "auto";
/// Snapshot written by an explicit user action.
pub const SNAPSHOT_SOURCE_MANUAL: &str = "manual";
/// Snapshot imported from a historical monthly totals CSV.
pub const SNAPSHOT_SOURCE_IMPORT: &str = "import";

const SNAPSHOTS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS net_worth_snapshots (
    snapshot_date TEXT NOT NULL,
    base_currency TEXT NOT NULL,
    total_net_worth TEXT NOT NULL,
    invested_assets TEXT NOT NULL,
    cash_total TEXT NOT NULL,
    crypto_total TEXT NOT NULL,
    unrealized_pnl TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    manual_assets TEXT NOT NULL DEFAULT '0',
    liabilities TEXT NOT NULL DEFAULT '0',
    PRIMARY KEY (snapshot_date, base_currency)
);
";

const SNAPSHOTS_SCHEMA_V12: &str = "
CREATE TABLE net_worth_snapshots_v12 (
    snapshot_date TEXT NOT NULL,
    base_currency TEXT NOT NULL,
    owner_id INTEGER REFERENCES family_members(id) ON DELETE CASCADE,
    owner_key INTEGER NOT NULL,
    total_net_worth TEXT NOT NULL,
    invested_assets TEXT NOT NULL,
    cash_total TEXT NOT NULL,
    crypto_total TEXT NOT NULL,
    unrealized_pnl TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    manual_assets TEXT NOT NULL DEFAULT '0',
    liabilities TEXT NOT NULL DEFAULT '0',
    PRIMARY KEY (snapshot_date, base_currency, owner_key)
);
";

const PILLAR_3A_ACCOUNT: &str = "3a";

/// One stored net-worth point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetWorthSnapshot {
    pub snapshot_date: NaiveDate,
    pub base_currency: String,
    /// `None` is the household total. `Some(id)` is one family member.
    pub owner_id: Option<i64>,
    pub total_net_worth: Decimal,
    pub invested_assets: Decimal,
    pub cash_total: Decimal,
    pub crypto_total: Decimal,
    pub unrealized_pnl: Decimal,
    pub recorded_at: String,
    pub manual_assets: Decimal,
    pub liabilities: Decimal,
    /// Free-assets pillar in the base currency. `None` on legacy v12 rows.
    pub free_assets: Option<Decimal>,
    /// Pillar 3a in the base currency. `None` on legacy v12 rows.
    pub pillar_3a: Option<Decimal>,
    /// Pillar 2 in the base currency. `None` on legacy v12 rows.
    pub pillar_2: Option<Decimal>,
    pub is_monthly_checkin: bool,
    pub checkin_note: Option<String>,
    pub source: String,
}

/// Optional flags for an explicit snapshot write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotRecordOptions {
    pub monthly_checkin: bool,
    pub note: Option<String>,
    pub source: Option<String>,
}

/// Outcome of importing historical monthly totals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryImportOutcome {
    pub imported: u64,
    pub skipped: u64,
}

/// Latest household snapshot date and timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastSnapshotStamp {
    pub snapshot_date: NaiveDate,
    pub recorded_at: String,
}

#[derive(Debug, Clone, Copy)]
struct SnapshotTotals {
    total_net_worth: Decimal,
    invested_assets: Decimal,
    cash_total: Decimal,
    crypto_total: Decimal,
    unrealized_pnl: Decimal,
    manual_assets: Decimal,
    liabilities: Decimal,
    free_assets: Decimal,
    pillar_3a: Decimal,
    pillar_2: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PillarKind {
    Free,
    Pillar3a,
    Pillar2,
}

/// Create the snapshot table used by schema version 7.
pub fn ensure_snapshots_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(SNAPSHOTS_SCHEMA)?;
    Ok(())
}

/// Add manual asset and liability columns used by schema version 8.
pub fn ensure_snapshot_manual_columns(conn: &Connection) -> Result<()> {
    ensure_snapshots_table(conn)?;
    if !column_exists(conn, "net_worth_snapshots", "manual_assets")? {
        conn.execute_batch(
            "ALTER TABLE net_worth_snapshots ADD COLUMN manual_assets TEXT NOT NULL DEFAULT '0';",
        )?;
    }
    if !column_exists(conn, "net_worth_snapshots", "liabilities")? {
        conn.execute_batch(
            "ALTER TABLE net_worth_snapshots ADD COLUMN liabilities TEXT NOT NULL DEFAULT '0';",
        )?;
    }
    Ok(())
}

/// Add owner-scoped snapshot rows used by schema version 12.
///
/// Existing household rows keep a `NULL` owner. The rebuild preserves every
/// stored total.
pub fn ensure_snapshot_owner_scope(conn: &Connection) -> Result<()> {
    ensure_snapshot_manual_columns(conn)?;
    if column_exists(conn, "net_worth_snapshots", "owner_id")? {
        return Ok(());
    }
    conn.execute_batch(SNAPSHOTS_SCHEMA_V12)?;
    conn.execute_batch(
        "INSERT INTO net_worth_snapshots_v12 (
            snapshot_date, base_currency, owner_id, owner_key, total_net_worth, invested_assets, cash_total,
            crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities
         )
         SELECT snapshot_date, base_currency, NULL, 0, total_net_worth, invested_assets, cash_total,
                crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities
         FROM net_worth_snapshots;
         DROP TABLE net_worth_snapshots;
         ALTER TABLE net_worth_snapshots_v12 RENAME TO net_worth_snapshots;",
    )?;
    Ok(())
}

/// Add per-pillar amounts and monthly check-in columns used by schema version 13.
///
/// Existing v12 rows stay readable. Pillar amounts remain `NULL` until the next
/// snapshot write fills them.
pub fn ensure_snapshot_history_columns(conn: &Connection) -> Result<()> {
    ensure_snapshot_owner_scope(conn)?;
    if !column_exists(conn, "net_worth_snapshots", "free_assets")? {
        conn.execute_batch("ALTER TABLE net_worth_snapshots ADD COLUMN free_assets TEXT;")?;
    }
    if !column_exists(conn, "net_worth_snapshots", "pillar_3a")? {
        conn.execute_batch("ALTER TABLE net_worth_snapshots ADD COLUMN pillar_3a TEXT;")?;
    }
    if !column_exists(conn, "net_worth_snapshots", "pillar_2")? {
        conn.execute_batch("ALTER TABLE net_worth_snapshots ADD COLUMN pillar_2 TEXT;")?;
    }
    if !column_exists(conn, "net_worth_snapshots", "is_monthly_checkin")? {
        conn.execute_batch(
            "ALTER TABLE net_worth_snapshots ADD COLUMN is_monthly_checkin INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    if !column_exists(conn, "net_worth_snapshots", "checkin_note")? {
        conn.execute_batch("ALTER TABLE net_worth_snapshots ADD COLUMN checkin_note TEXT;")?;
    }
    if !column_exists(conn, "net_worth_snapshots", "source")? {
        conn.execute_batch(
            "ALTER TABLE net_worth_snapshots ADD COLUMN source TEXT NOT NULL DEFAULT 'auto';",
        )?;
    }
    Ok(())
}

/// Value the current book and upsert today's snapshot for the base currency.
///
/// Today is the local date in the snapshot time zone.
pub fn record_net_worth_snapshot(conn: &Connection) -> Result<NetWorthSnapshot> {
    record_net_worth_snapshot_on(conn, snapshot_today(conn)?)
}

/// Upsert a snapshot for `snapshot_date`. Used by tests and explicit callers.
pub fn record_net_worth_snapshot_on(
    conn: &Connection,
    snapshot_date: NaiveDate,
) -> Result<NetWorthSnapshot> {
    record_net_worth_snapshot_on_with(conn, snapshot_date, SnapshotRecordOptions::default())
}

/// Upsert today's snapshot with optional monthly check-in flags.
pub fn record_net_worth_snapshot_with(
    conn: &Connection,
    options: SnapshotRecordOptions,
) -> Result<NetWorthSnapshot> {
    record_net_worth_snapshot_on_with(conn, snapshot_today(conn)?, options)
}

/// Upsert a snapshot for `snapshot_date` with optional monthly check-in flags.
pub fn record_net_worth_snapshot_on_with(
    conn: &Connection,
    snapshot_date: NaiveDate,
    options: SnapshotRecordOptions,
) -> Result<NetWorthSnapshot> {
    ensure_snapshot_history_columns(conn)?;
    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let valuation = engine.value_portfolio(conn, None, &CachePolicy::default())?;
    let accounts = account_index(conn)?;
    let owners = owner_maps(conn)?;
    let household = totals_from_valuation(&valuation, &accounts, &owners.crypto, None)
        .ok_or(Error::IncompleteValuation)?;
    let recorded_at = timestamp();
    let source = normalize_source(options.source.as_deref())?;
    let snapshot = snapshot_from_totals(
        snapshot_date,
        valuation.base_currency.clone(),
        None,
        household,
        SnapshotWrite {
            recorded_at: recorded_at.clone(),
            monthly_checkin: options.monthly_checkin,
            checkin_note: clean_note(options.note.as_deref()),
            source: source.clone(),
        },
    );
    upsert_snapshot(conn, &snapshot)?;
    record_owner_snapshots(
        conn,
        snapshot_date,
        &valuation,
        &accounts,
        SnapshotWrite {
            recorded_at: recorded_at.clone(),
            monthly_checkin: options.monthly_checkin,
            checkin_note: snapshot.checkin_note.clone(),
            source: source.clone(),
        },
    )?;
    load_snapshot(conn, snapshot_date, &valuation.base_currency, None)?
        .ok_or_else(|| Error::Data("snapshot write did not persist".to_string()))
}

/// Record today's snapshot when any part of the book can be valued.
pub fn record_snapshot_if_complete(conn: &Connection) -> Result<Option<NetWorthSnapshot>> {
    match record_net_worth_snapshot(conn) {
        Ok(snapshot) => Ok(Some(snapshot)),
        Err(Error::IncompleteValuation) => Ok(None),
        Err(err) => Err(err),
    }
}

/// Mark today's household and owner snapshots as a monthly check-in.
///
/// Missing rows are left unchanged. Existing notes stay when `note` is empty.
pub fn mark_today_monthly_checkin(conn: &Connection, note: Option<&str>) -> Result<()> {
    ensure_snapshot_history_columns(conn)?;
    let today = snapshot_today(conn)?.to_string();
    let note = clean_note(note);
    conn.execute(
        "UPDATE net_worth_snapshots
         SET is_monthly_checkin = 1,
             checkin_note = COALESCE(?1, checkin_note)
         WHERE snapshot_date = ?2",
        params![note, today],
    )?;
    Ok(())
}

/// True when a household snapshot exists for `snapshot_date`.
pub fn household_snapshot_exists(conn: &Connection, snapshot_date: NaiveDate) -> Result<bool> {
    ensure_snapshot_history_columns(conn)?;
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM net_worth_snapshots
             WHERE snapshot_date = ?1 AND owner_id IS NULL
             LIMIT 1",
            params![snapshot_date.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// True when a household snapshot was recorded for a day before `date`.
///
/// Imported ones do not count. They can be older than the ledger.
pub fn household_snapshot_before(conn: &Connection, date: NaiveDate) -> Result<bool> {
    ensure_snapshot_history_columns(conn)?;
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM net_worth_snapshots
         WHERE snapshot_date < ?1 AND owner_id IS NULL AND source <> ?2)",
        params![date.to_string(), SNAPSHOT_SOURCE_IMPORT],
        |row| row.get(0),
    )
    .map_err(Error::from)
}

/// Latest household snapshot stamp for the current base currency.
pub fn last_household_snapshot(conn: &Connection) -> Result<Option<LastSnapshotStamp>> {
    ensure_snapshot_history_columns(conn)?;
    let base = get_base_currency(conn)?;
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT snapshot_date, recorded_at
             FROM net_worth_snapshots
             WHERE owner_id IS NULL AND base_currency = ?1
             ORDER BY snapshot_date DESC, recorded_at DESC
             LIMIT 1",
            params![base],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match row {
        Some((snapshot_date, recorded_at)) => Ok(Some(LastSnapshotStamp {
            snapshot_date: parse_date(&snapshot_date)?,
            recorded_at,
        })),
        None => Ok(None),
    }
}

/// True when the book has holdings, cash, manuals, or imported transactions.
pub fn ledger_has_snapshot_data(conn: &Connection) -> Result<bool> {
    if !list_positions(conn)?.is_empty() {
        return Ok(true);
    }
    if !list_crypto_holdings(conn)?.is_empty() {
        return Ok(true);
    }
    if !crate::manual::list_manual_items(conn)?.is_empty() {
        return Ok(true);
    }
    let cash: i64 = conn.query_row(
        "SELECT COUNT(*) FROM account_cash_balances WHERE amount != '0'",
        [],
        |row| row.get(0),
    )?;
    if cash > 0 {
        return Ok(true);
    }
    if crate::pillar2::ledger_has_pillar2_entries(conn)? {
        return Ok(true);
    }
    let transactions: i64 =
        conn.query_row("SELECT COUNT(*) FROM transactions", [], |row| row.get(0))?;
    Ok(transactions > 0)
}

/// Household snapshots for the current base currency, oldest first.
pub fn list_net_worth_history(conn: &Connection) -> Result<Vec<NetWorthSnapshot>> {
    let base = get_base_currency(conn)?;
    list_net_worth_history_for(conn, &base)
}

/// Household snapshots for one base currency, oldest first.
pub fn list_net_worth_history_for(
    conn: &Connection,
    base_currency: &str,
) -> Result<Vec<NetWorthSnapshot>> {
    list_net_worth_history_for_owner(conn, base_currency, None)
}

/// Snapshots for one owner scope. `None` returns the household total.
pub fn list_net_worth_history_for_owner(
    conn: &Connection,
    base_currency: &str,
    owner_id: Option<i64>,
) -> Result<Vec<NetWorthSnapshot>> {
    ensure_snapshot_history_columns(conn)?;
    if let Some(owner_id) = owner_id {
        get_family_member(conn, owner_id)?;
    }
    let mut stmt = conn.prepare(
        "SELECT snapshot_date, base_currency, owner_id, total_net_worth, invested_assets, cash_total,
                crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities,
                free_assets, pillar_3a, pillar_2, is_monthly_checkin, checkin_note, source
         FROM net_worth_snapshots
         WHERE base_currency = ?1
           AND ((?2 IS NULL AND owner_id IS NULL) OR owner_id = ?2)
         ORDER BY snapshot_date",
    )?;
    let rows = stmt.query_map(params![base_currency, owner_id], snapshot_row)?;
    let mut snapshots = Vec::new();
    for row in rows {
        snapshots.push(snapshot_from_row(row?)?);
    }
    Ok(snapshots)
}

/// Household or owner snapshots for the current base currency.
pub fn list_net_worth_history_for_scope(
    conn: &Connection,
    owner_id: Option<i64>,
) -> Result<Vec<NetWorthSnapshot>> {
    let base = get_base_currency(conn)?;
    list_net_worth_history_for_owner(conn, &base, owner_id)
}

#[derive(Debug, Clone)]
struct SnapshotWrite {
    recorded_at: String,
    monthly_checkin: bool,
    checkin_note: Option<String>,
    source: String,
}

fn record_owner_snapshots(
    conn: &Connection,
    snapshot_date: NaiveDate,
    valuation: &PortfolioValuation,
    accounts: &HashMap<String, AccountMeta>,
    write: SnapshotWrite,
) -> Result<()> {
    let owners = owner_maps(conn)?;
    for member in list_family_members(conn)? {
        let Some(totals) = totals_for_owner(valuation, &owners, accounts, member.id)? else {
            continue;
        };
        let snapshot = snapshot_from_totals(
            snapshot_date,
            valuation.base_currency.clone(),
            Some(member.id),
            totals,
            write.clone(),
        );
        upsert_snapshot(conn, &snapshot)?;
    }
    Ok(())
}

struct OwnerMaps {
    accounts: HashMap<String, Option<i64>>,
    crypto: HashMap<i64, Option<i64>>,
}

#[derive(Debug, Clone)]
struct AccountMeta {
    owner_id: Option<i64>,
    category: String,
    label: String,
}

fn owner_maps(conn: &Connection) -> Result<OwnerMaps> {
    let mut accounts = HashMap::new();
    for account in list_ledger_accounts(conn)? {
        accounts.insert(account.label, account.owner_id);
    }
    let mut crypto = HashMap::new();
    for holding in list_crypto_holdings(conn)? {
        crypto.insert(holding.id, holding.owner_id);
    }
    Ok(OwnerMaps { accounts, crypto })
}

fn account_index(conn: &Connection) -> Result<HashMap<String, AccountMeta>> {
    let mut accounts = HashMap::new();
    for account in list_ledger_accounts(conn)? {
        accounts.insert(
            account.label.clone(),
            AccountMeta {
                owner_id: account.owner_id,
                category: account.category,
                label: account.label,
            },
        );
    }
    Ok(accounts)
}

fn totals_from_valuation(
    valuation: &PortfolioValuation,
    accounts: &HashMap<String, AccountMeta>,
    crypto_owners: &HashMap<i64, Option<i64>>,
    owner_id: Option<i64>,
) -> Option<SnapshotTotals> {
    let pillars = pillar_totals(valuation, accounts, crypto_owners, owner_id);
    Some(SnapshotTotals {
        total_net_worth: valuation.portfolio_total?,
        invested_assets: valuation.positions_market_value.unwrap_or(Decimal::ZERO),
        cash_total: valuation.cash_total.unwrap_or(Decimal::ZERO),
        crypto_total: valuation.crypto_market_value.unwrap_or(Decimal::ZERO),
        unrealized_pnl: valuation.unrealized_pnl.unwrap_or(Decimal::ZERO),
        manual_assets: valuation.manual_assets_total.unwrap_or(Decimal::ZERO),
        liabilities: valuation.liabilities_total.unwrap_or(Decimal::ZERO),
        free_assets: pillars.0,
        pillar_3a: pillars.1,
        pillar_2: pillars.2,
    })
}

fn totals_for_owner(
    valuation: &PortfolioValuation,
    owners: &OwnerMaps,
    accounts: &HashMap<String, AccountMeta>,
    owner_id: i64,
) -> Result<Option<SnapshotTotals>> {
    let mut positions = PartialSum::default();
    let mut crypto = PartialSum::default();
    let mut cash = PartialSum::default();
    let mut manuals = PartialSum::default();
    let mut liabilities = PartialSum::default();
    let mut unrealized = PartialSum::default();

    for position in &valuation.positions {
        if position.shares.is_zero() {
            continue;
        }
        if owners
            .accounts
            .get(&position.account_label)
            .copied()
            .flatten()
            != Some(owner_id)
        {
            continue;
        }
        positions.add(position.market_value)?;
        unrealized.add(position.unrealized_pnl)?;
    }
    for holding in &valuation.crypto {
        if owners.crypto.get(&holding.id).copied().flatten() != Some(owner_id) {
            continue;
        }
        crypto.add(holding.market_value)?;
        if holding.cost_basis.is_some() {
            unrealized.add(holding.unrealized_pnl)?;
        }
    }
    for line in &valuation.cash {
        if owners.accounts.get(&line.account_label).copied().flatten() != Some(owner_id) {
            continue;
        }
        cash.add(line.amount_base)?;
    }
    for item in &valuation.manual {
        if item.owner_id != owner_id {
            continue;
        }
        if item.is_liability {
            liabilities.add(item.amount_base)?;
        } else {
            manuals.add(item.amount_base)?;
        }
    }

    let positions_market_value = positions.finish();
    let crypto_market_value = crypto.finish();
    let cash_total = cash.finish();
    let manual_assets_total = manuals.finish();
    let liabilities_total = liabilities.finish();
    let Some(invested) = combine_valued(&[
        (positions_market_value, positions.items),
        (crypto_market_value, crypto.items),
    ])?
    else {
        return Ok(None);
    };
    let Some(assets_total) = combine_valued(&[
        (Some(invested), positions.items + crypto.items),
        (cash_total, cash.items),
        (manual_assets_total, manuals.items),
    ])?
    else {
        return Ok(None);
    };
    let Some(total_net_worth) = net_worth(Some(assets_total), &liabilities)? else {
        return Ok(None);
    };
    let pillars = pillar_totals(valuation, accounts, &owners.crypto, Some(owner_id));
    Ok(Some(SnapshotTotals {
        total_net_worth,
        invested_assets: positions_market_value.unwrap_or(Decimal::ZERO),
        cash_total: cash_total.unwrap_or(Decimal::ZERO),
        crypto_total: crypto_market_value.unwrap_or(Decimal::ZERO),
        unrealized_pnl: unrealized.finish().unwrap_or(Decimal::ZERO),
        manual_assets: manual_assets_total.unwrap_or(Decimal::ZERO),
        liabilities: liabilities_total.unwrap_or(Decimal::ZERO),
        free_assets: pillars.0,
        pillar_3a: pillars.1,
        pillar_2: pillars.2,
    }))
}

fn snapshot_from_totals(
    snapshot_date: NaiveDate,
    base_currency: String,
    owner_id: Option<i64>,
    totals: SnapshotTotals,
    write: SnapshotWrite,
) -> NetWorthSnapshot {
    NetWorthSnapshot {
        snapshot_date,
        base_currency,
        owner_id,
        total_net_worth: totals.total_net_worth,
        invested_assets: totals.invested_assets,
        cash_total: totals.cash_total,
        crypto_total: totals.crypto_total,
        unrealized_pnl: totals.unrealized_pnl,
        recorded_at: write.recorded_at,
        manual_assets: totals.manual_assets,
        liabilities: totals.liabilities,
        free_assets: Some(totals.free_assets),
        pillar_3a: Some(totals.pillar_3a),
        pillar_2: Some(totals.pillar_2),
        is_monthly_checkin: write.monthly_checkin,
        checkin_note: write.checkin_note,
        source: write.source,
    }
}

fn upsert_snapshot(conn: &Connection, snapshot: &NetWorthSnapshot) -> Result<()> {
    conn.execute(
        "INSERT INTO net_worth_snapshots (
            snapshot_date, base_currency, owner_id, owner_key, total_net_worth, invested_assets, cash_total,
            crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities,
            free_assets, pillar_3a, pillar_2, is_monthly_checkin, checkin_note, source
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
         ON CONFLICT(snapshot_date, base_currency, owner_key) DO UPDATE SET
            total_net_worth = excluded.total_net_worth,
            invested_assets = excluded.invested_assets,
            cash_total = excluded.cash_total,
            crypto_total = excluded.crypto_total,
            unrealized_pnl = excluded.unrealized_pnl,
            recorded_at = excluded.recorded_at,
            manual_assets = excluded.manual_assets,
            liabilities = excluded.liabilities,
            free_assets = excluded.free_assets,
            pillar_3a = excluded.pillar_3a,
            pillar_2 = excluded.pillar_2,
            is_monthly_checkin = MAX(net_worth_snapshots.is_monthly_checkin, excluded.is_monthly_checkin),
            checkin_note = COALESCE(excluded.checkin_note, net_worth_snapshots.checkin_note),
            source = CASE
                WHEN net_worth_snapshots.is_monthly_checkin = 1 AND excluded.is_monthly_checkin = 0
                    THEN net_worth_snapshots.source
                ELSE excluded.source
            END",
        params![
            snapshot.snapshot_date.to_string(),
            snapshot.base_currency,
            snapshot.owner_id,
            snapshot.owner_id.unwrap_or(0),
            canonical_decimal(snapshot.total_net_worth),
            canonical_decimal(snapshot.invested_assets),
            canonical_decimal(snapshot.cash_total),
            canonical_decimal(snapshot.crypto_total),
            canonical_decimal(snapshot.unrealized_pnl),
            snapshot.recorded_at,
            canonical_decimal(snapshot.manual_assets),
            canonical_decimal(snapshot.liabilities),
            snapshot.free_assets.map(canonical_decimal),
            snapshot.pillar_3a.map(canonical_decimal),
            snapshot.pillar_2.map(canonical_decimal),
            if snapshot.is_monthly_checkin { 1i64 } else { 0i64 },
            snapshot.checkin_note,
            snapshot.source,
        ],
    )?;
    Ok(())
}

fn pillar_kind(account: Option<&AccountMeta>) -> PillarKind {
    account.map_or(PillarKind::Free, |account| {
        account_pillar(&account.category, &account.label)
    })
}

/// Pillar an account counts toward.
pub(crate) fn account_pillar(category: &str, label: &str) -> PillarKind {
    if category == CATEGORY_PILLAR2 {
        PillarKind::Pillar2
    } else if category == CATEGORY_PILLAR3A || label == PILLAR_3A_ACCOUNT {
        PillarKind::Pillar3a
    } else {
        PillarKind::Free
    }
}

/// The book valued right now, split the way the wealth chart draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LiveWealth {
    pub(crate) free: Decimal,
    pub(crate) pillar_3a: Decimal,
    pub(crate) pillar_2: Decimal,
    /// Property and other assets minus mortgages and debt.
    pub(crate) property_net: Decimal,
    /// Part of `pillar_2` that comes from manual items, not from accounts.
    pub(crate) manual_pillar_2: Decimal,
}

/// Value the book for one owner scope without storing a snapshot.
///
/// `None` when nothing can be valued or a liability has no exchange rate.
pub(crate) fn live_wealth(conn: &Connection, owner_id: Option<i64>) -> Result<Option<LiveWealth>> {
    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let valuation = engine.value_portfolio(conn, None, &CachePolicy::default())?;
    let accounts = account_index(conn)?;
    let owners = owner_maps(conn)?;
    let totals = match owner_id {
        None => totals_from_valuation(&valuation, &accounts, &owners.crypto, None),
        Some(owner_id) => totals_for_owner(&valuation, &owners, &accounts, owner_id)?,
    };
    let manual_pillar_2 = valuation
        .manual
        .iter()
        .filter(|item| owner_matches(Some(item.owner_id), owner_id))
        .filter(|item| !item.is_liability && item.category == CATEGORY_PILLAR2)
        .filter_map(|item| item.amount_base)
        .sum();
    Ok(totals.map(|totals| {
        // Snapshot pillars count property and debt as free assets.
        let property_net = totals.manual_assets - manual_pillar_2 - totals.liabilities;
        LiveWealth {
            free: totals.free_assets - property_net,
            pillar_3a: totals.pillar_3a,
            pillar_2: totals.pillar_2,
            property_net,
            manual_pillar_2,
        }
    }))
}

fn owner_matches(owner_id: Option<i64>, filter: Option<i64>) -> bool {
    match filter {
        None => true,
        Some(owner_id_filter) => owner_id == Some(owner_id_filter),
    }
}

fn pillar_totals(
    valuation: &PortfolioValuation,
    accounts: &HashMap<String, AccountMeta>,
    crypto_owners: &HashMap<i64, Option<i64>>,
    owner_id: Option<i64>,
) -> (Decimal, Decimal, Decimal) {
    let mut free = Decimal::ZERO;
    let mut pillar_3a = Decimal::ZERO;
    let mut pillar_2 = Decimal::ZERO;

    for position in &valuation.positions {
        if position.shares.is_zero() {
            continue;
        }
        let account = accounts.get(&position.account_label);
        if !owner_matches(account.and_then(|item| item.owner_id), owner_id) {
            continue;
        }
        if let Some(value) = position.market_value {
            add_pillar(
                pillar_kind(account),
                value,
                &mut free,
                &mut pillar_3a,
                &mut pillar_2,
            );
        }
    }
    for line in &valuation.cash {
        let account = accounts.get(&line.account_label);
        if !owner_matches(account.and_then(|item| item.owner_id), owner_id) {
            continue;
        }
        if let Some(value) = line.amount_base {
            add_pillar(
                pillar_kind(account),
                value,
                &mut free,
                &mut pillar_3a,
                &mut pillar_2,
            );
        }
    }
    for holding in &valuation.crypto {
        let holding_owner = crypto_owners.get(&holding.id).copied().flatten();
        if !owner_matches(holding_owner, owner_id) {
            continue;
        }
        if let Some(value) = holding.market_value {
            free += value;
        }
    }
    for item in &valuation.manual {
        if !owner_matches(Some(item.owner_id), owner_id) {
            continue;
        }
        let Some(value) = item.amount_base else {
            continue;
        };
        if item.is_liability {
            free -= value;
            continue;
        }
        if item.category == CATEGORY_PILLAR2 {
            pillar_2 += value;
        } else if item.category == CATEGORY_PILLAR3A {
            pillar_3a += value;
        } else {
            free += value;
        }
    }
    (free, pillar_3a, pillar_2)
}

fn add_pillar(
    kind: PillarKind,
    value: Decimal,
    free: &mut Decimal,
    pillar_3a: &mut Decimal,
    pillar_2: &mut Decimal,
) {
    match kind {
        PillarKind::Free => *free += value,
        PillarKind::Pillar3a => *pillar_3a += value,
        PillarKind::Pillar2 => *pillar_2 += value,
    }
}

type SnapshotRow = (
    String,
    String,
    Option<i64>,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
    Option<String>,
    String,
);

fn snapshot_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SnapshotRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
        row.get(12)?,
        row.get(13)?,
        row.get(14)?,
        row.get(15)?,
        row.get(16)?,
    ))
}

fn snapshot_from_row(row: SnapshotRow) -> Result<NetWorthSnapshot> {
    let (
        snapshot_date,
        base_currency,
        owner_id,
        total_net_worth,
        invested_assets,
        cash_total,
        crypto_total,
        unrealized_pnl,
        recorded_at,
        manual_assets,
        liabilities,
        free_assets,
        pillar_3a,
        pillar_2,
        is_monthly_checkin,
        checkin_note,
        source,
    ) = row;
    Ok(NetWorthSnapshot {
        snapshot_date: parse_date(&snapshot_date)?,
        base_currency,
        owner_id,
        total_net_worth: parse_decimal(&total_net_worth)?,
        invested_assets: parse_decimal(&invested_assets)?,
        cash_total: parse_decimal(&cash_total)?,
        crypto_total: parse_decimal(&crypto_total)?,
        unrealized_pnl: parse_decimal(&unrealized_pnl)?,
        recorded_at,
        manual_assets: parse_decimal(&manual_assets)?,
        liabilities: parse_decimal(&liabilities)?,
        free_assets: parse_optional_decimal(free_assets)?,
        pillar_3a: parse_optional_decimal(pillar_3a)?,
        pillar_2: parse_optional_decimal(pillar_2)?,
        is_monthly_checkin: is_monthly_checkin != 0,
        checkin_note: checkin_note.filter(|value| !value.is_empty()),
        source: if source.is_empty() {
            SNAPSHOT_SOURCE_AUTO.to_string()
        } else {
            source
        },
    })
}

fn load_snapshot(
    conn: &Connection,
    snapshot_date: NaiveDate,
    base_currency: &str,
    owner_id: Option<i64>,
) -> Result<Option<NetWorthSnapshot>> {
    let mut stmt = conn.prepare(
        "SELECT snapshot_date, base_currency, owner_id, total_net_worth, invested_assets, cash_total,
                crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities,
                free_assets, pillar_3a, pillar_2, is_monthly_checkin, checkin_note, source
         FROM net_worth_snapshots
         WHERE snapshot_date = ?1 AND base_currency = ?2
           AND ((?3 IS NULL AND owner_id IS NULL) OR owner_id = ?3)",
    )?;
    let row = stmt
        .query_row(
            params![snapshot_date.to_string(), base_currency, owner_id],
            snapshot_row,
        )
        .optional()?;
    row.map(snapshot_from_row).transpose()
}

fn parse_optional_decimal(value: Option<String>) -> Result<Option<Decimal>> {
    match value {
        Some(text) if !text.is_empty() => Ok(Some(parse_decimal(&text)?)),
        _ => Ok(None),
    }
}

fn normalize_source(raw: Option<&str>) -> Result<String> {
    let source = raw.unwrap_or(SNAPSHOT_SOURCE_AUTO).trim();
    match source {
        SNAPSHOT_SOURCE_AUTO | SNAPSHOT_SOURCE_MANUAL | SNAPSHOT_SOURCE_IMPORT => {
            Ok(source.to_string())
        }
        other => Err(Error::Data(format!("invalid snapshot source '{other}'"))),
    }
}

fn clean_note(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Import historical monthly wealth totals from a CSV payload.
pub fn import_history_csv(conn: &Connection, csv_text: &str) -> Result<HistoryImportOutcome> {
    ensure_snapshot_history_columns(conn)?;
    let text = csv_text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Err(Error::Csv("empty history csv".to_string()));
    }
    let delimiter = detect_delimiter(text);
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|err| Error::Csv(err.to_string()))?
        .iter()
        .map(|value| value.trim().to_ascii_lowercase())
        .collect::<Vec<_>>();
    let date_idx = header_index(&headers, "date")
        .ok_or_else(|| Error::Csv("history csv needs a date column".to_string()))?;
    let free_idx = header_index(&headers, "free_assets");
    let pillar_3a_idx = header_index(&headers, "pillar_3a");
    let pillar_2_idx = header_index(&headers, "pillar_2");
    let total_idx = header_index(&headers, "total_net_worth");
    let owner_idx = header_index(&headers, "owner");
    let note_idx = header_index(&headers, "note");
    if free_idx.is_none() && total_idx.is_none() {
        return Err(Error::Csv(
            "history csv needs free_assets or total_net_worth".to_string(),
        ));
    }
    let members = list_family_members(conn)?;
    let base = get_base_currency(conn)?;
    let mut imported = 0u64;
    let mut skipped = 0u64;
    for (offset, record) in reader.records().enumerate() {
        let record = match record {
            Ok(record) => record,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        if record.iter().all(|value| value.trim().is_empty()) {
            skipped += 1;
            continue;
        }
        match import_history_row(
            conn,
            &record,
            date_idx,
            free_idx,
            pillar_3a_idx,
            pillar_2_idx,
            total_idx,
            owner_idx,
            note_idx,
            &members,
            &base,
        ) {
            Ok(()) => imported += 1,
            Err(_) => {
                let _ = offset;
                skipped += 1;
            }
        }
    }
    Ok(HistoryImportOutcome { imported, skipped })
}

#[allow(clippy::too_many_arguments)]
fn import_history_row(
    conn: &Connection,
    record: &csv::StringRecord,
    date_idx: usize,
    free_idx: Option<usize>,
    pillar_3a_idx: Option<usize>,
    pillar_2_idx: Option<usize>,
    total_idx: Option<usize>,
    owner_idx: Option<usize>,
    note_idx: Option<usize>,
    members: &[crate::family::FamilyMember],
    base: &str,
) -> Result<()> {
    let date = parse_history_date(field(record, date_idx))?;
    let free_assets = optional_history_amount(record, free_idx)?;
    let pillar_3a = optional_history_amount(record, pillar_3a_idx)?;
    let pillar_2 = optional_history_amount(record, pillar_2_idx)?;
    let given_total = optional_history_amount(record, total_idx)?;
    let total = match (given_total, free_assets, pillar_3a, pillar_2) {
        (Some(total), _, _, _) => total,
        (None, Some(free), pillar_3a, pillar_2) => {
            free + pillar_3a.unwrap_or(Decimal::ZERO) + pillar_2.unwrap_or(Decimal::ZERO)
        }
        _ => {
            return Err(Error::Csv(
                "history row needs total_net_worth or pillar amounts".to_string(),
            ))
        }
    };
    let owner = field_opt(record, owner_idx).map(restore_csv_text);
    let owner_id = resolve_history_owner(owner.as_deref(), members)?;
    let note = clean_note(field_opt(record, note_idx).map(restore_csv_text).as_deref());
    let snapshot = NetWorthSnapshot {
        snapshot_date: date,
        base_currency: base.to_string(),
        owner_id,
        total_net_worth: total,
        invested_assets: free_assets.unwrap_or(total),
        cash_total: Decimal::ZERO,
        crypto_total: Decimal::ZERO,
        unrealized_pnl: Decimal::ZERO,
        recorded_at: timestamp(),
        manual_assets: pillar_2.unwrap_or(Decimal::ZERO),
        liabilities: Decimal::ZERO,
        free_assets,
        pillar_3a,
        pillar_2,
        is_monthly_checkin: true,
        checkin_note: note,
        source: SNAPSHOT_SOURCE_IMPORT.to_string(),
    };
    upsert_imported_snapshot(conn, &snapshot)
}

fn upsert_imported_snapshot(conn: &Connection, snapshot: &NetWorthSnapshot) -> Result<()> {
    conn.execute(
        "INSERT INTO net_worth_snapshots (
            snapshot_date, base_currency, owner_id, owner_key, total_net_worth, invested_assets, cash_total,
            crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities,
            free_assets, pillar_3a, pillar_2, is_monthly_checkin, checkin_note, source
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 1, ?16, ?17)
         ON CONFLICT(snapshot_date, base_currency, owner_key) DO UPDATE SET
            total_net_worth = excluded.total_net_worth,
            invested_assets = excluded.invested_assets,
            cash_total = excluded.cash_total,
            crypto_total = excluded.crypto_total,
            unrealized_pnl = excluded.unrealized_pnl,
            recorded_at = excluded.recorded_at,
            manual_assets = excluded.manual_assets,
            liabilities = excluded.liabilities,
            free_assets = excluded.free_assets,
            pillar_3a = excluded.pillar_3a,
            pillar_2 = excluded.pillar_2,
            is_monthly_checkin = 1,
            checkin_note = COALESCE(excluded.checkin_note, net_worth_snapshots.checkin_note),
            source = excluded.source",
        params![
            snapshot.snapshot_date.to_string(),
            snapshot.base_currency,
            snapshot.owner_id,
            snapshot.owner_id.unwrap_or(0),
            canonical_decimal(snapshot.total_net_worth),
            canonical_decimal(snapshot.invested_assets),
            canonical_decimal(snapshot.cash_total),
            canonical_decimal(snapshot.crypto_total),
            canonical_decimal(snapshot.unrealized_pnl),
            snapshot.recorded_at,
            canonical_decimal(snapshot.manual_assets),
            canonical_decimal(snapshot.liabilities),
            snapshot.free_assets.map(canonical_decimal),
            snapshot.pillar_3a.map(canonical_decimal),
            snapshot.pillar_2.map(canonical_decimal),
            snapshot.checkin_note,
            snapshot.source,
        ],
    )?;
    Ok(())
}

fn detect_delimiter(text: &str) -> u8 {
    let header = text.lines().next().unwrap_or("");
    if header.matches(';').count() > header.matches(',').count() {
        b';'
    } else {
        b','
    }
}

fn header_index(headers: &[String], name: &str) -> Option<usize> {
    headers.iter().position(|header| header == name)
}

fn field(record: &csv::StringRecord, index: usize) -> &str {
    record.get(index).unwrap_or("").trim()
}

fn field_opt(record: &csv::StringRecord, index: Option<usize>) -> Option<&str> {
    index.map(|index| field(record, index))
}

fn parse_history_date(raw: &str) -> Result<NaiveDate> {
    let value = raw.trim();
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        return Ok(date);
    }
    NaiveDate::parse_from_str(value, "%d.%m.%Y").map_err(|_| Error::InvalidDate(value.to_string()))
}

fn optional_history_amount(
    record: &csv::StringRecord,
    index: Option<usize>,
) -> Result<Option<Decimal>> {
    let Some(index) = index else {
        return Ok(None);
    };
    let raw = field(record, index);
    if raw.is_empty() {
        return Ok(None);
    }
    Ok(Some(parse_history_amount(raw)?))
}

fn parse_history_amount(raw: &str) -> Result<Decimal> {
    parse_localized_decimal(raw)
        .ok_or_else(|| Error::Csv(format!("invalid history amount '{raw}'")))
}

fn resolve_history_owner(
    raw: Option<&str>,
    members: &[crate::family::FamilyMember],
) -> Result<Option<i64>> {
    let Some(value) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.eq_ignore_ascii_case("all") || value.eq_ignore_ascii_case("household") {
        return Ok(None);
    }
    if let Ok(id) = value.parse::<i64>() {
        if members.iter().any(|member| member.id == id) {
            return Ok(Some(id));
        }
        return Err(Error::UnknownMember(id));
    }
    members
        .iter()
        .find(|member| member.name.eq_ignore_ascii_case(value))
        .map(|member| Some(member.id))
        .ok_or_else(|| Error::Data(format!("unknown history owner '{value}'")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{
        create_account, AccountInput, BROKER_ACCOUNT_KIND, CASH_ACCOUNT_KIND, CATEGORY_FREE_ASSETS,
        CATEGORY_PILLAR3A,
    };
    use crate::cash::set_account_cash;
    use crate::family::list_family_members;
    use crate::storage::open_in_memory;
    use chrono::Utc;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    fn cash_account(conn: &Connection, name: &str, owner_id: i64) {
        create_account(
            conn,
            AccountInput {
                name: name.to_string(),
                kind: CASH_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_FREE_ASSETS.to_string()),
                owner_id: Some(owner_id),
                institution: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn records_and_upserts_a_complete_cash_only_book() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        set_account_cash(&conn, "Joint Savings", "CHF", dec("1000")).unwrap();
        let first =
            record_net_worth_snapshot_on(&conn, NaiveDate::from_ymd_opt(2024, 6, 1).unwrap())
                .unwrap();
        assert_eq!(first.total_net_worth, dec("1000"));
        assert_eq!(first.cash_total, dec("1000"));
        assert_eq!(first.invested_assets, Decimal::ZERO);
        assert_eq!(first.crypto_total, Decimal::ZERO);
        assert_eq!(first.owner_id, None);
        set_account_cash(&conn, "Joint Savings", "CHF", dec("1250.50")).unwrap();
        let second =
            record_net_worth_snapshot_on(&conn, NaiveDate::from_ymd_opt(2024, 6, 1).unwrap())
                .unwrap();
        assert_eq!(second.total_net_worth, dec("1250.5"));
        let listed = list_net_worth_history(&conn).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].total_net_worth, dec("1250.5"));
        let raw: String = conn
            .query_row(
                "SELECT total_net_worth FROM net_worth_snapshots WHERE owner_id IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, "1250.5");
    }

    #[test]
    fn records_household_and_per_owner_snapshots() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let person_b = members[1].id;
        let joint = members[2].id;
        cash_account(&conn, "Person A cash", person_a);
        cash_account(&conn, "Joint cash", joint);
        set_account_cash(&conn, "Person A cash", "CHF", dec("400")).unwrap();
        set_account_cash(&conn, "Joint cash", "CHF", dec("150")).unwrap();

        record_net_worth_snapshot_on(&conn, NaiveDate::from_ymd_opt(2024, 6, 1).unwrap()).unwrap();

        let household = list_net_worth_history(&conn).unwrap();
        assert_eq!(household.len(), 1);
        assert_eq!(household[0].owner_id, None);
        assert_eq!(household[0].total_net_worth, dec("550"));

        let person_a_history = list_net_worth_history_for_scope(&conn, Some(person_a)).unwrap();
        assert_eq!(person_a_history.len(), 1);
        assert_eq!(person_a_history[0].owner_id, Some(person_a));
        assert_eq!(person_a_history[0].total_net_worth, dec("400"));
        assert_eq!(person_a_history[0].cash_total, dec("400"));

        let person_b_history = list_net_worth_history_for_scope(&conn, Some(person_b)).unwrap();
        assert_eq!(person_b_history.len(), 1);
        assert_eq!(person_b_history[0].total_net_worth, Decimal::ZERO);

        let joint_history = list_net_worth_history_for_scope(&conn, Some(joint)).unwrap();
        assert_eq!(joint_history.len(), 1);
        assert_eq!(joint_history[0].total_net_worth, dec("150"));
    }

    #[test]
    fn owner_history_never_returns_household_rows() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        set_account_cash(&conn, "Joint Savings", "CHF", dec("1000")).unwrap();
        record_net_worth_snapshot_on(&conn, NaiveDate::from_ymd_opt(2024, 6, 1).unwrap()).unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_b = members[1].id;
        conn.execute(
            "DELETE FROM net_worth_snapshots WHERE owner_id = ?1",
            params![person_b],
        )
        .unwrap();
        let person_b_history = list_net_worth_history_for_scope(&conn, Some(person_b)).unwrap();
        assert!(person_b_history.is_empty());
        assert_eq!(list_net_worth_history(&conn).unwrap().len(), 1);
        assert_eq!(
            list_net_worth_history(&conn).unwrap()[0].total_net_worth,
            dec("1000")
        );
    }

    #[test]
    fn incomplete_valuation_is_not_recorded() {
        let mut conn = open_in_memory().unwrap();
        let csv = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund
";
        crate::storage::import_bytes(
            &mut conn,
            &crate::broker::DepotCsvParser,
            "Sample",
            Some("sample.csv"),
            csv,
        )
        .unwrap();
        let err = record_net_worth_snapshot(&conn).unwrap_err();
        assert!(matches!(err, Error::IncompleteValuation));
        assert!(record_snapshot_if_complete(&conn).unwrap().is_none());
        assert!(list_net_worth_history(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_liability_without_fx_records_no_snapshot() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        cash_account(&conn, "Person A cash", person_a);
        set_account_cash(&conn, "Person A cash", "CHF", dec("1000")).unwrap();
        crate::manual::create_manual_item(
            &conn,
            crate::manual::ManualItemInput {
                name: "Sample foreign loan".to_string(),
                category: crate::manual::CATEGORY_DEBT.to_string(),
                is_liability: None,
                amount: dec("300"),
                currency: "GBP".to_string(),
                owner_id: Some(person_a),
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        let date = NaiveDate::from_ymd_opt(2024, 6, 1).unwrap();
        let err = record_net_worth_snapshot_on(&conn, date).unwrap_err();
        assert!(
            matches!(err, Error::IncompleteValuation),
            "gross assets must not be stored as net worth"
        );
        assert!(record_snapshot_if_complete(&conn).unwrap().is_none());
        assert!(list_net_worth_history(&conn).unwrap().is_empty());
        assert!(list_net_worth_history_for_scope(&conn, Some(person_a))
            .unwrap()
            .is_empty());

        crate::pricing::set_manual_fx_rate(&conn, "GBP", "CHF", "2024-06-01", dec("1.1"), None)
            .unwrap();
        let snapshot = record_net_worth_snapshot_on(&conn, date).unwrap();
        assert_eq!(snapshot.total_net_worth, dec("670"));
        assert_eq!(snapshot.liabilities, dec("330"));
        let person = list_net_worth_history_for_scope(&conn, Some(person_a)).unwrap();
        assert_eq!(person[0].total_net_worth, dec("670"));
    }

    #[test]
    fn owner_net_worth_is_empty_while_a_liability_is_unvalued() {
        let mut liabilities = PartialSum::default();
        assert_eq!(
            net_worth(Some(dec("1000")), &liabilities).unwrap(),
            Some(dec("1000"))
        );
        liabilities.add(Some(dec("200"))).unwrap();
        assert_eq!(
            net_worth(Some(dec("1000")), &liabilities).unwrap(),
            Some(dec("800"))
        );
        assert_eq!(net_worth(None, &liabilities).unwrap(), Some(dec("-200")));
        liabilities.add(None).unwrap();
        assert_eq!(net_worth(Some(dec("1000")), &liabilities).unwrap(), None);
        assert_eq!(net_worth(None, &liabilities).unwrap(), None);
        assert_eq!(net_worth(None, &PartialSum::default()).unwrap(), None);
    }

    #[test]
    fn todays_snapshot_is_dated_in_the_snapshot_time_zone() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        set_account_cash(&conn, "Joint Savings", "CHF", dec("1000")).unwrap();

        // These two zones are 25 hours apart, so their local dates never match.
        let east = crate::settings::set_snapshot_timezone(&conn, "Pacific/Kiritimati").unwrap();
        let before = crate::settings::local_date(Utc::now(), east);
        let first = record_net_worth_snapshot(&conn).unwrap();
        let after = crate::settings::local_date(Utc::now(), east);
        assert!(first.snapshot_date == before || first.snapshot_date == after);
        mark_today_monthly_checkin(&conn, Some("East close")).unwrap();

        let west = crate::settings::set_snapshot_timezone(&conn, "Pacific/Pago_Pago").unwrap();
        let before = crate::settings::local_date(Utc::now(), west);
        let second = record_net_worth_snapshot(&conn).unwrap();
        let after = crate::settings::local_date(Utc::now(), west);
        assert!(second.snapshot_date == before || second.snapshot_date == after);
        assert!(second.snapshot_date < first.snapshot_date);

        let listed = list_net_worth_history(&conn).unwrap();
        assert_eq!(listed.len(), 2, "each zone's today is its own row");
        let east_row = listed
            .iter()
            .find(|row| row.snapshot_date == first.snapshot_date)
            .unwrap();
        assert!(east_row.is_monthly_checkin);
        assert_eq!(east_row.checkin_note.as_deref(), Some("East close"));
        let west_row = listed
            .iter()
            .find(|row| row.snapshot_date == second.snapshot_date)
            .unwrap();
        assert!(!west_row.is_monthly_checkin);
    }

    #[test]
    fn partial_valuation_records_the_valued_net_worth() {
        let mut conn = open_in_memory().unwrap();
        let priced = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,CHF,10,2,20,,,CH00SYNTH001,20,CHF,Sample CHF Fund
";
        let unpriced = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-03-01,Buy,CHF,5,3,15,,,XX00SYNTH003,15,CHF,Sample Unpriced Fund
";
        crate::storage::import_bytes(
            &mut conn,
            &crate::broker::DepotCsvParser,
            "Sample",
            Some("priced.csv"),
            priced,
        )
        .unwrap();
        crate::storage::import_bytes(
            &mut conn,
            &crate::broker::DepotCsvParser,
            "Sample",
            Some("unpriced.csv"),
            unpriced,
        )
        .unwrap();
        crate::pricing::set_manual_price(
            &conn,
            "CH00SYNTH001",
            "2024-06-01",
            dec("11"),
            "CHF",
            None,
        )
        .unwrap();
        crate::storage::set_cash_balance(&conn, "Sample", dec("10")).unwrap();
        let snapshot = record_net_worth_snapshot(&conn).unwrap();
        assert_eq!(snapshot.total_net_worth, dec("32"));
        assert_eq!(snapshot.invested_assets, dec("22"));
        assert_eq!(snapshot.cash_total, dec("10"));
        assert_eq!(list_net_worth_history(&conn).unwrap().len(), 1);
        assert_eq!(snapshot.free_assets, Some(dec("32")));
        assert_eq!(snapshot.pillar_3a, Some(Decimal::ZERO));
        assert_eq!(snapshot.pillar_2, Some(Decimal::ZERO));
    }

    #[test]
    fn records_pillar_totals_for_household_and_owners() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        cash_account(&conn, "Person A cash", person_a);
        set_account_cash(&conn, "Person A cash", "CHF", dec("400")).unwrap();
        crate::manual::create_manual_item(
            &conn,
            crate::manual::ManualItemInput {
                name: "Sample pension".to_string(),
                category: crate::manual::CATEGORY_PILLAR2.to_string(),
                is_liability: None,
                amount: dec("250"),
                currency: "CHF".to_string(),
                owner_id: Some(person_a),
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        let snapshot =
            record_net_worth_snapshot_on(&conn, NaiveDate::from_ymd_opt(2024, 6, 1).unwrap())
                .unwrap();
        assert_eq!(snapshot.free_assets, Some(dec("400")));
        assert_eq!(snapshot.pillar_2, Some(dec("250")));
        assert_eq!(snapshot.total_net_worth, dec("650"));
        let person = list_net_worth_history_for_scope(&conn, Some(person_a)).unwrap();
        assert_eq!(person[0].free_assets, Some(dec("400")));
        assert_eq!(person[0].pillar_2, Some(dec("250")));
        assert_eq!(person[0].source, SNAPSHOT_SOURCE_AUTO);
    }

    fn pillar_account(conn: &Connection, name: &str, kind: &str, pillar: &str, owner_id: i64) {
        create_account(
            conn,
            AccountInput {
                name: name.to_string(),
                kind: kind.to_string(),
                category: Some(pillar.to_string()),
                owner_id: Some(owner_id),
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap();
    }

    fn pension_item(conn: &Connection, name: &str, amount: &str, owner_id: i64) {
        crate::manual::create_manual_item(
            conn,
            crate::manual::ManualItemInput {
                name: name.to_string(),
                category: CATEGORY_PILLAR2.to_string(),
                is_liability: None,
                amount: dec(amount),
                currency: "CHF".to_string(),
                owner_id: Some(owner_id),
                notes: None,
                institution: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn pillar_totals_follow_the_account_pillar_for_bank_accounts_and_depots() {
        let mut conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let joint = members[2].id;
        pillar_account(
            &conn,
            "Everyday account",
            CASH_ACCOUNT_KIND,
            CATEGORY_FREE_ASSETS,
            person_a,
        );
        pillar_account(
            &conn,
            "3a account",
            CASH_ACCOUNT_KIND,
            CATEGORY_PILLAR3A,
            person_a,
        );
        pillar_account(
            &conn,
            "Vested benefits",
            CASH_ACCOUNT_KIND,
            CATEGORY_PILLAR2,
            person_a,
        );
        pillar_account(
            &conn,
            "3a depot",
            BROKER_ACCOUNT_KIND,
            CATEGORY_PILLAR3A,
            person_a,
        );
        pillar_account(
            &conn,
            "Pension depot",
            BROKER_ACCOUNT_KIND,
            CATEGORY_PILLAR2,
            person_a,
        );
        set_account_cash(&conn, "Everyday account", "CHF", dec("400")).unwrap();
        set_account_cash(&conn, "3a account", "CHF", dec("300")).unwrap();
        set_account_cash(&conn, "Vested benefits", "CHF", dec("200")).unwrap();
        set_account_cash(&conn, "3a depot", "CHF", dec("100")).unwrap();
        set_account_cash(&conn, "3a depot", "USD", dec("50")).unwrap();
        set_account_cash(&conn, "Pension depot", "CHF", dec("60")).unwrap();
        let csv = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,CHF,10,2,20,,,CH00SYNTH001,20,CHF,Sample CHF Fund
";
        crate::storage::import_bytes(
            &mut conn,
            &crate::broker::DepotCsvParser,
            "Pension depot",
            Some("synthetic.csv"),
            csv,
        )
        .unwrap();
        crate::pricing::set_manual_price(
            &conn,
            "CH00SYNTH001",
            "2024-06-01",
            dec("11"),
            "CHF",
            None,
        )
        .unwrap();
        crate::pricing::set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0.9"), None)
            .unwrap();
        pension_item(&conn, "Sample pension fund", "250", person_a);
        pension_item(&conn, "Joint pension fund", "500", joint);
        let wallet = create_account(
            &conn,
            AccountInput {
                name: "Cold wallet".to_string(),
                kind: crate::accounts::CRYPTO_ACCOUNT_KIND.to_string(),
                category: None,
                owner_id: Some(person_a),
                institution: None,
            },
        )
        .unwrap();
        crate::crypto::create_crypto_holding(
            &conn,
            crate::crypto::CryptoHoldingInput {
                symbol: "BTC".to_string(),
                name: None,
                quantity: dec("0.1"),
                avg_buy_price: None,
                cost_currency: None,
                account_key: Some(wallet.label),
                wallet_label: None,
                coingecko_id: None,
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        crate::pricing::set_manual_price(
            &conn,
            "CRYPTO:BTC",
            "2024-06-01",
            dec("50000"),
            "USD",
            None,
        )
        .unwrap();

        let household =
            record_net_worth_snapshot_on(&conn, NaiveDate::from_ymd_opt(2024, 6, 1).unwrap())
                .unwrap();
        // Free: 400 bank cash + 4500 crypto. Pillar 3a: 300 + 100 + 45 (USD 50).
        // Pillar 2: 200 + 60 cash + 22 fund + 250 + 500 manual items, each counted once.
        assert_eq!(household.free_assets, Some(dec("4900")));
        assert_eq!(household.pillar_3a, Some(dec("445")));
        assert_eq!(household.pillar_2, Some(dec("1032")));
        assert_eq!(household.total_net_worth, dec("6377"));
        assert_eq!(household.cash_total, dec("1105"));
        assert_eq!(household.manual_assets, dec("750"));

        let person = list_net_worth_history_for_scope(&conn, Some(person_a)).unwrap();
        assert_eq!(person[0].free_assets, Some(dec("4900")));
        assert_eq!(person[0].pillar_3a, Some(dec("445")));
        assert_eq!(person[0].pillar_2, Some(dec("532")));
        assert_eq!(person[0].total_net_worth, dec("5877"));
        let shared = list_net_worth_history_for_scope(&conn, Some(joint)).unwrap();
        assert_eq!(shared[0].free_assets, Some(Decimal::ZERO));
        assert_eq!(shared[0].pillar_3a, Some(Decimal::ZERO));
        assert_eq!(shared[0].pillar_2, Some(dec("500")));
        assert_eq!(shared[0].total_net_worth, dec("500"));
    }

    #[test]
    fn pillars_and_net_property_add_up_to_the_stored_total() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let joint = members[2].id;
        cash_account(&conn, "Person A cash", person_a);
        set_account_cash(&conn, "Person A cash", "CHF", dec("400")).unwrap();
        create_account(
            &conn,
            AccountInput {
                name: "Person A pillar".to_string(),
                kind: crate::accounts::BROKER_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_PILLAR3A.to_string()),
                owner_id: Some(person_a),
                institution: None,
            },
        )
        .unwrap();
        set_account_cash(&conn, "Person A pillar", "CHF", dec("70")).unwrap();
        for (name, category, amount, owner) in [
            (
                "Sample pension",
                crate::manual::CATEGORY_PILLAR2,
                "250",
                person_a,
            ),
            (
                "Sample residence",
                crate::manual::CATEGORY_REAL_ESTATE,
                "900",
                joint,
            ),
            (
                "Sample collection",
                crate::manual::CATEGORY_OTHER_ASSET,
                "60",
                person_a,
            ),
            (
                "Sample mortgage",
                crate::manual::CATEGORY_MORTGAGE,
                "500",
                joint,
            ),
            ("Sample loan", crate::manual::CATEGORY_DEBT, "40", person_a),
        ] {
            crate::manual::create_manual_item(
                &conn,
                crate::manual::ManualItemInput {
                    name: name.to_string(),
                    category: category.to_string(),
                    is_liability: None,
                    amount: dec(amount),
                    currency: "CHF".to_string(),
                    owner_id: Some(owner),
                    notes: None,
                    institution: None,
                },
            )
            .unwrap();
        }
        let date = NaiveDate::from_ymd_opt(2024, 6, 1).unwrap();
        let household = record_net_worth_snapshot_on(&conn, date).unwrap();
        let pillar_sum = |snapshot: &NetWorthSnapshot| {
            snapshot.free_assets.unwrap() + snapshot.pillar_3a.unwrap() + snapshot.pillar_2.unwrap()
        };
        // Free assets include cash plus real estate, other manuals, and
        // liabilities so the three pillars add up to stored net worth.
        assert_eq!(household.free_assets, Some(dec("820")));
        assert_eq!(household.pillar_3a, Some(dec("70")));
        assert_eq!(household.pillar_2, Some(dec("250")));
        assert_eq!(household.total_net_worth, dec("1140"));
        assert_eq!(pillar_sum(&household), household.total_net_worth);

        let person = &list_net_worth_history_for_scope(&conn, Some(person_a)).unwrap()[0];
        assert_eq!(person.free_assets, Some(dec("420")));
        assert_eq!(person.total_net_worth, dec("740"));
        assert_eq!(pillar_sum(person), person.total_net_worth);

        let joint_row = &list_net_worth_history_for_scope(&conn, Some(joint)).unwrap()[0];
        assert_eq!(joint_row.free_assets, Some(dec("400")));
        assert_eq!(joint_row.total_net_worth, dec("400"));
        assert_eq!(pillar_sum(joint_row), joint_row.total_net_worth);
    }

    #[test]
    fn preserves_monthly_checkin_across_later_auto_refresh() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        set_account_cash(&conn, "Joint Savings", "CHF", dec("1000")).unwrap();
        let date = NaiveDate::from_ymd_opt(2024, 6, 1).unwrap();
        record_net_worth_snapshot_on_with(
            &conn,
            date,
            SnapshotRecordOptions {
                monthly_checkin: true,
                note: Some("June update".to_string()),
                source: Some(SNAPSHOT_SOURCE_MANUAL.to_string()),
            },
        )
        .unwrap();
        set_account_cash(&conn, "Joint Savings", "CHF", dec("1100")).unwrap();
        let refreshed = record_net_worth_snapshot_on(&conn, date).unwrap();
        assert_eq!(refreshed.total_net_worth, dec("1100"));
        assert!(refreshed.is_monthly_checkin);
        assert_eq!(refreshed.checkin_note.as_deref(), Some("June update"));
        assert_eq!(refreshed.source, SNAPSHOT_SOURCE_MANUAL);
    }

    #[test]
    fn imports_history_csv_with_swiss_dates_and_apostrophes() {
        let conn = open_in_memory().unwrap();
        let csv = "\
date,free_assets,pillar_3a,pillar_2,note
31.01.2024,12'345.67,1'200,8'000,January
2024-02-29,13000,1250,8100,February
";
        let first = import_history_csv(&conn, csv).unwrap();
        assert_eq!(first.imported, 2);
        assert_eq!(first.skipped, 0);
        let listed = list_net_worth_history(&conn).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].snapshot_date.to_string(), "2024-01-31");
        assert_eq!(listed[0].total_net_worth, dec("21545.67"));
        assert_eq!(listed[0].free_assets, Some(dec("12345.67")));
        assert!(listed[0].is_monthly_checkin);
        assert_eq!(listed[0].source, SNAPSHOT_SOURCE_IMPORT);
        let second = import_history_csv(&conn, csv).unwrap();
        assert_eq!(second.imported, 2);
        assert_eq!(list_net_worth_history(&conn).unwrap().len(), 2);

        let totals_only = "date;total_net_worth\n15.03.2024;12'345.67\nbad-date;10\n";
        let mixed = import_history_csv(&conn, totals_only).unwrap();
        assert_eq!(mixed.imported, 1);
        assert_eq!(mixed.skipped, 1);
        let march = list_net_worth_history(&conn)
            .unwrap()
            .into_iter()
            .find(|row| row.snapshot_date.to_string() == "2024-03-15")
            .unwrap();
        assert_eq!(march.total_net_worth, dec("12345.67"));
        assert_eq!(march.free_assets, None);
    }
}
