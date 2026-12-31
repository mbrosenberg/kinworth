//! Daily net worth from the first known amount to today.
//!
//! Three sources add up to one series:
//!
//! - Depots are replayed from their transactions, so they are known on every
//!   day since the first purchase.
//! - Account balances and Pillar 2 certificates hold from their date until the
//!   next one.
//! - Crypto, property, and debt have no dated values. They come from the
//!   stored daily snapshots.
//!
//! A day on which some amount is not known is marked incomplete instead of
//! being drawn as if that amount had been zero.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike, NaiveDate};
use rusqlite::Connection;
use rust_decimal::Decimal;

use crate::accounts::{list_ledger_accounts, LedgerAccount};
use crate::cash::{list_account_cash_history, stamp_date};
use crate::crypto::list_crypto_holdings;
use crate::depot_history::{daily_depot_values, DepotDay, FxToChf};
use crate::error::Result;
use crate::history::{
    account_pillar, ledger_has_snapshot_data, list_net_worth_history_for_scope, live_wealth,
    NetWorthSnapshot, PillarKind, SNAPSHOT_SOURCE_IMPORT,
};
use crate::manual::list_manual_items;
use crate::pillar2::list_all_pillar2_entries;
use crate::settings::{get_snapshot_timezone, snapshot_today};

/// Older days are thinned to one point per week plus every month end.
const DAILY_POINTS: i64 = 400;

/// Net worth on one day, split into the layers of the chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WealthPoint {
    pub date: NaiveDate,
    pub free_assets: Decimal,
    pub pillar_3a: Decimal,
    pub pillar_2: Decimal,
    /// Property and other assets minus mortgages and debt.
    pub property_net: Decimal,
    pub is_monthly_checkin: bool,
    /// False when an amount that exists later is not known on this day.
    pub complete: bool,
}

impl WealthPoint {
    pub fn total(&self) -> Decimal {
        self.free_assets + self.pillar_3a + self.pillar_2 + self.property_net
    }
}

/// What is missing on the incomplete days.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum WealthGapKind {
    /// An account has no balance this far back.
    Account {
        key: String,
        name: String,
    },
    Crypto,
    Property,
}

/// One amount and the first day from which it is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WealthGap {
    pub kind: WealthGapKind,
    pub known_from: NaiveDate,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WealthHistory {
    pub points: Vec<WealthPoint>,
    pub gaps: Vec<WealthGap>,
}

/// Daily wealth of the household, or of one family member.
pub fn list_wealth_history(conn: &Connection, owner_id: Option<i64>) -> Result<WealthHistory> {
    list_wealth_history_on(conn, owner_id, snapshot_today(conn)?)
}

/// [`list_wealth_history`] as of `today`. Tests pass a fixed date.
pub fn list_wealth_history_on(
    conn: &Connection,
    owner_id: Option<i64>,
    today: NaiveDate,
) -> Result<WealthHistory> {
    let snapshots: Vec<NetWorthSnapshot> = list_net_worth_history_for_scope(conn, owner_id)?
        .into_iter()
        .filter(|row| row.snapshot_date <= today)
        .collect();
    let accounts = list_ledger_accounts(conn)?;
    let fx = FxToChf::load(conn, today)?;
    let depots = depot_layers(conn, owner_id, today, &accounts, &fx)?;
    let lines = balance_lines(conn, owner_id, today, &accounts)?;
    let live = if ledger_has_snapshot_data(conn)? {
        live_wealth(conn, owner_id)?
    } else {
        None
    };
    let undated = undated_items(conn, owner_id)?;

    let first_balance = lines
        .iter()
        .flat_map(|line| line.entries.iter())
        .filter(|(_, amount)| !amount.is_zero())
        .map(|(date, _)| *date)
        .min();
    let Some(start) = [
        snapshots.first().map(|row| row.snapshot_date),
        depots.first().map(|day| day.date),
        first_balance,
        live.map(|_| today),
    ]
    .into_iter()
    .flatten()
    .min() else {
        return Ok(WealthHistory::default());
    };

    let mut anchors = snapshots.iter().peekable();
    let mut anchor: Option<Anchor> = None;
    let mut points = Vec::new();
    let mut known_from: BTreeMap<WealthGapKind, NaiveDate> = BTreeMap::new();
    for day in start.iter_days().take_while(|day| *day <= today) {
        let mut checkin = false;
        while let Some(row) = anchors.next_if(|row| row.snapshot_date <= day) {
            let depot = depot_on(&depots, row.snapshot_date);
            let manual_pillar_2 = live.map_or(Decimal::ZERO, |now| now.manual_pillar_2);
            anchor = Some(Anchor::new(row, depot, manual_pillar_2));
            checkin = row.is_monthly_checkin;
        }
        let depot = depot_on(&depots, day);
        let (layers, missing) = match &anchor {
            Some(anchor) if anchor.imported => (anchor.imported_layers(depot), Vec::new()),
            _ => layers_on(day, anchor.as_ref(), depot, &lines, &fx, &undated),
        };
        for kind in &missing {
            if let Some(next) = day.succ_opt() {
                known_from.insert(kind.clone(), next);
            }
        }
        let layers = match live.filter(|_| day == today) {
            Some(now) => Layers {
                free: now.free,
                pillar_3a: now.pillar_3a,
                pillar_2: now.pillar_2,
                property_net: now.property_net,
            },
            None => layers,
        };
        if keeps_point(day, start, today, checkin) {
            points.push(WealthPoint {
                date: day,
                free_assets: layers.free,
                pillar_3a: layers.pillar_3a,
                pillar_2: layers.pillar_2,
                property_net: layers.property_net,
                is_monthly_checkin: checkin,
                complete: missing.is_empty(),
            });
        }
    }
    let gaps = known_from
        .into_iter()
        .map(|(kind, known_from)| WealthGap { kind, known_from })
        .collect();
    Ok(WealthHistory { points, gaps })
}

fn keeps_point(day: NaiveDate, start: NaiveDate, today: NaiveDate, checkin: bool) -> bool {
    checkin
        || day == start
        || (today - day).num_days() <= DAILY_POINTS
        || day.num_days_from_ce() % 7 == 0
        || day.succ_opt().is_some_and(|next| next.day() == 1)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Layers {
    free: Decimal,
    pillar_3a: Decimal,
    pillar_2: Decimal,
    property_net: Decimal,
}

impl Layers {
    fn add(&mut self, pillar: PillarKind, amount: Decimal) {
        match pillar {
            PillarKind::Free => self.free += amount,
            PillarKind::Pillar3a => self.pillar_3a += amount,
            PillarKind::Pillar2 => self.pillar_2 += amount,
        }
    }

    fn combine(self, other: Self, op: impl Fn(Decimal, Decimal) -> Decimal) -> Self {
        Self {
            free: op(self.free, other.free),
            pillar_3a: op(self.pillar_3a, other.pillar_3a),
            pillar_2: op(self.pillar_2, other.pillar_2),
            property_net: op(self.property_net, other.property_net),
        }
    }
}

/// Depot value of one day, and the money put into depots so far, per pillar.
#[derive(Debug, Clone, Copy, Default)]
struct DepotLayers {
    value: Layers,
    net_invested: Layers,
}

struct DepotLayersDay {
    date: NaiveDate,
    layers: DepotLayers,
}

fn depot_layers(
    conn: &Connection,
    owner_id: Option<i64>,
    today: NaiveDate,
    accounts: &[LedgerAccount],
    fx: &FxToChf,
) -> Result<Vec<DepotLayersDay>> {
    let pillars = pillars_by_id(conn, accounts)?;
    let sum = |amounts: &BTreeMap<i64, Decimal>| {
        let mut layers = Layers::default();
        for (account_id, amount) in amounts {
            let pillar = pillars.get(account_id).copied().unwrap_or(PillarKind::Free);
            layers.add(pillar, *amount);
        }
        layers
    };
    Ok(daily_depot_values(conn, owner_id, today, fx)?
        .iter()
        .map(|day: &DepotDay| DepotLayersDay {
            date: day.date,
            layers: DepotLayers {
                value: sum(&day.value),
                net_invested: sum(&day.net_invested),
            },
        })
        .collect())
}

/// The replay has one entry per day, so the date gives the position.
fn depot_on(days: &[DepotLayersDay], date: NaiveDate) -> DepotLayers {
    days.first()
        .and_then(|first| usize::try_from((date - first.date).num_days()).ok())
        .and_then(|index| days.get(index))
        .map(|day| day.layers)
        .unwrap_or_default()
}

fn pillars_by_id(
    conn: &Connection,
    accounts: &[LedgerAccount],
) -> Result<HashMap<i64, PillarKind>> {
    let mut by_label: HashMap<&str, PillarKind> = accounts
        .iter()
        .map(|account| {
            let pillar = account_pillar(&account.category, &account.label);
            (account.label.as_str(), pillar)
        })
        .collect();
    let mut stmt = conn.prepare("SELECT id, label FROM accounts")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut by_id = HashMap::new();
    for row in rows {
        let (id, label) = row?;
        if let Some(pillar) = by_label.remove(label.as_str()) {
            by_id.insert(id, pillar);
        }
    }
    Ok(by_id)
}

/// Dated balances of one account in one currency.
struct BalanceLine {
    key: String,
    name: String,
    pillar: PillarKind,
    currency: String,
    /// Sorted by date. Each amount holds until the next entry.
    entries: Vec<(NaiveDate, Decimal)>,
    /// Day the ledger first held this balance. Snapshots since then include it.
    tracked_since: NaiveDate,
}

impl BalanceLine {
    /// CHF value on `day`, or `None` before the first entry.
    fn value_on(&self, day: NaiveDate, fx: &FxToChf) -> Option<Decimal> {
        let index = self.entries.partition_point(|(date, _)| *date <= day);
        let (_, amount) = self.entries.get(index.checked_sub(1)?)?;
        if amount.is_zero() {
            return Some(Decimal::ZERO);
        }
        Some(*amount * fx.rate(&self.currency, day)?)
    }
}

fn balance_lines(
    conn: &Connection,
    owner_id: Option<i64>,
    today: NaiveDate,
    accounts: &[LedgerAccount],
) -> Result<Vec<BalanceLine>> {
    let accounts: HashMap<&str, &LedgerAccount> = accounts
        .iter()
        .filter(|account| owner_id.is_none() || account.owner_id == owner_id)
        .map(|account| (account.label.as_str(), account))
        .collect();
    let mut lines: BTreeMap<(String, String), BalanceLine> = BTreeMap::new();
    let mut add = |label: &str,
                   currency: &str,
                   valid_from: NaiveDate,
                   amount: Decimal,
                   recorded: NaiveDate| {
        let Some(account) = accounts.get(label) else {
            return;
        };
        let line = lines
            .entry((label.to_string(), currency.to_string()))
            .or_insert_with(|| BalanceLine {
                key: label.to_string(),
                name: account.display_name.clone(),
                pillar: account_pillar(&account.category, label),
                currency: currency.to_string(),
                entries: Vec::new(),
                tracked_since: recorded,
            });
        line.entries.push((valid_from, amount));
        line.tracked_since = line.tracked_since.min(recorded);
    };
    let tz = get_snapshot_timezone(conn)?;
    // Annual certificates replace the cash of a Pillar 2 account, as they do
    // in the current valuation.
    let mut certified = HashSet::new();
    for entry in list_all_pillar2_entries(conn)? {
        if entry.year > today.year() {
            continue;
        }
        // A value entered ahead of its year counts from the first of January.
        let year_start = NaiveDate::from_ymd_opt(entry.year, 1, 1).unwrap_or(today);
        let recorded = stamp_date(tz, &entry.created_at)?
            .max(year_start)
            .min(today);
        let year_end = NaiveDate::from_ymd_opt(entry.year, 12, 31).unwrap_or(today);
        let valid_from = if year_end > today { recorded } else { year_end };
        add(
            &entry.account_label,
            "CHF",
            valid_from,
            entry.value_chf,
            recorded,
        );
        certified.insert(entry.account_label);
    }
    for entry in list_account_cash_history(conn)? {
        if certified.contains(&entry.account_label) || entry.valid_from > today {
            continue;
        }
        let recorded = stamp_date(tz, &entry.recorded_at)?;
        add(
            &entry.account_label,
            &entry.currency,
            entry.valid_from,
            entry.amount,
            recorded,
        );
    }
    let mut lines: Vec<BalanceLine> = lines.into_values().collect();
    for line in &mut lines {
        line.entries.sort_by_key(|(date, _)| *date);
    }
    Ok(lines)
}

/// Things the book holds now that have no dated values of their own.
fn undated_items(conn: &Connection, owner_id: Option<i64>) -> Result<Vec<WealthGapKind>> {
    let mut kinds = Vec::new();
    if list_crypto_holdings(conn)?
        .iter()
        .any(|holding| owner_id.is_none() || holding.owner_id == owner_id)
    {
        kinds.push(WealthGapKind::Crypto);
    }
    if list_manual_items(conn)?
        .iter()
        .any(|item| owner_id.is_none_or(|owner| item.owner_id == owner))
    {
        kinds.push(WealthGapKind::Property);
    }
    Ok(kinds)
}

/// A stored snapshot that the following days build on.
struct Anchor {
    date: NaiveDate,
    imported: bool,
    /// Net worth layers of an imported row.
    layers: Layers,
    /// Replayed depots on the snapshot day.
    depot: DepotLayers,
    cash: Decimal,
    crypto: Decimal,
    manual_pillar_2: Decimal,
    property_net: Decimal,
    /// Pillar amounts of the snapshot that are not depots.
    beside_depots_3a: Decimal,
    beside_depots_2: Decimal,
}

impl Anchor {
    fn new(row: &NetWorthSnapshot, depot: DepotLayers, manual_pillar_2: Decimal) -> Self {
        let pillar_3a = row.pillar_3a.unwrap_or(depot.value.pillar_3a);
        let pillar_2 = row.pillar_2.unwrap_or(depot.value.pillar_2);
        let free = row
            .free_assets
            .unwrap_or(row.total_net_worth - pillar_3a - pillar_2);
        let manual_pillar_2 = manual_pillar_2.min(row.manual_assets);
        Self {
            date: row.snapshot_date,
            imported: row.source == SNAPSHOT_SOURCE_IMPORT,
            layers: Layers {
                free,
                pillar_3a,
                pillar_2,
                property_net: row.total_net_worth - free - pillar_3a - pillar_2,
            },
            depot,
            cash: row.cash_total,
            crypto: row.crypto_total,
            manual_pillar_2,
            property_net: row.manual_assets - manual_pillar_2 - row.liabilities,
            beside_depots_3a: pillar_3a - depot.value.pillar_3a,
            beside_depots_2: pillar_2 - depot.value.pillar_2 - manual_pillar_2,
        }
    }

    /// An imported total already contains everything. Between two of them only
    /// the market moves it: a purchase turns cash into securities and leaves
    /// net worth unchanged.
    fn imported_layers(&self, depot: DepotLayers) -> Layers {
        let gain = |now: DepotLayers| now.value.combine(now.net_invested, |a, b| a - b);
        self.layers
            .combine(gain(depot), |a, b| a + b)
            .combine(gain(self.depot), |a, b| a - b)
    }
}

/// Add up one day from depots, dated balances, and the last snapshot.
fn layers_on(
    day: NaiveDate,
    anchor: Option<&Anchor>,
    depot: DepotLayers,
    lines: &[BalanceLine],
    fx: &FxToChf,
    undated: &[WealthGapKind],
) -> (Layers, Vec<WealthGapKind>) {
    let mut layers = depot.value;
    let mut missing = Vec::new();
    // Balances the last snapshot already contained, and whether each is dated.
    let mut in_snapshot = Layers::default();
    let mut all_dated = true;
    for line in lines {
        let value = line.value_on(day, fx);
        let snapshotted = anchor.is_some_and(|anchor| line.tracked_since <= anchor.date);
        match value {
            Some(value) => {
                layers.add(line.pillar, value);
                if snapshotted {
                    in_snapshot.add(line.pillar, value);
                }
            }
            None if snapshotted => all_dated = false,
            None => {
                let kind = WealthGapKind::Account {
                    key: line.key.clone(),
                    name: line.name.clone(),
                };
                if !missing.contains(&kind) {
                    missing.push(kind);
                }
            }
        }
    }
    let Some(anchor) = anchor else {
        missing.extend(undated.iter().cloned());
        return (layers, missing);
    };
    if !all_dated {
        // The snapshot knows the sum of all balances but not which account
        // held what. Add the part that no dated balance explains.
        let explained = in_snapshot.free + in_snapshot.pillar_3a + in_snapshot.pillar_2;
        let rest = (anchor.cash - explained).max(Decimal::ZERO);
        let share = |amount: Decimal, limit: Decimal| amount.clamp(Decimal::ZERO, limit);
        let pillar_2 = share(anchor.beside_depots_2 - in_snapshot.pillar_2, rest);
        let pillar_3a = share(
            anchor.beside_depots_3a - in_snapshot.pillar_3a,
            rest - pillar_2,
        );
        layers.pillar_2 += pillar_2;
        layers.pillar_3a += pillar_3a;
        layers.free += rest - pillar_2 - pillar_3a;
    }
    layers.free += anchor.crypto;
    layers.pillar_2 += anchor.manual_pillar_2;
    layers.property_net += anchor.property_net;
    (layers, missing)
}
