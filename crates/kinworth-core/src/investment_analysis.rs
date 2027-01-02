//! How the depots performed, what they cost, and how they are split.
//!
//! Two returns answer two questions. The time-weighted one leaves out when
//! money came in, so it can stand next to an index. The money-weighted one is
//! what the owner earned on the money that was invested at the time. Dividends
//! count in both, and fees and taxes are deducted, because the amounts of the
//! transactions already contain them.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{params, Connection};
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::Decimal;

use crate::accounts::BROKER_ACCOUNT_KIND;
use crate::currency::normalize_isin;
use crate::db_util::{parse_date, parse_decimal, text_column, timestamp};
use crate::decimal_util::canonical_decimal;
use crate::depot_history::{
    daily_depot_flows, downsample, window_start, DepotFlow, DepotRange, FxToChf,
};
use crate::error::{Error, Result};
use crate::historical_market::{prices_by_isin, WORLD_INDEX_ISIN};
use crate::isin_alias::{alias_map, resolve_isin};

/// The index has no value on a day that is this many days after its last close.
const MAX_INDEX_AGE_DAYS: i64 = 10;
const DAYS_PER_YEAR: f64 = 365.25;
/// Highest growth the search for the money-weighted return tries.
const MAX_GROWTH: f64 = 1e9;

const ANALYSIS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS security_profiles (
    isin TEXT PRIMARY KEY,
    asset_class TEXT,
    ter_pct TEXT,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS allocation_targets (
    asset_class TEXT PRIMARY KEY,
    pct TEXT NOT NULL
);
";

/// What a security invests in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AssetClass {
    StocksWorld,
    StocksSwiss,
    Bonds,
    RealEstate,
    Commodities,
    Mixed,
    Crypto,
}

impl AssetClass {
    pub const ALL: [Self; 7] = [
        Self::StocksWorld,
        Self::StocksSwiss,
        Self::Bonds,
        Self::RealEstate,
        Self::Commodities,
        Self::Mixed,
        Self::Crypto,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::StocksWorld => "stocks_world",
            Self::StocksSwiss => "stocks_swiss",
            Self::Bonds => "bonds",
            Self::RealEstate => "real_estate",
            Self::Commodities => "commodities",
            Self::Mixed => "mixed",
            Self::Crypto => "crypto",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.as_str() == raw)
    }

    /// Best guess from the name of a security. The user can correct it.
    pub fn guess(isin: &str, name: &str) -> Self {
        let name = name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
        let is_fund = has(&["etf", "fund", "fonds", "index", "ucits"]);
        if has(&["bitcoin", "ethereum", "crypto", "krypto"]) {
            Self::Crypto
        } else if has(&["bond", "oblig", "anleihe", "treasur", "aggregate"]) {
            Self::Bonds
        } else if has(&["real estate", "immobil", "property", "reit"]) {
            Self::RealEstate
        } else if has(&["gold", "silver", "silber", "commodit", "rohstoff"]) {
            Self::Commodities
        } else if has(&["mixed", "strateg", "balanced", "bvg", "lpp"]) {
            Self::Mixed
        } else if has(&["swiss", "switzerland", "schweiz", "suisse", "smi ", "spi "])
            || (isin.starts_with("CH") && !is_fund)
        {
            Self::StocksSwiss
        } else {
            Self::StocksWorld
        }
    }
}

/// Asset class and yearly costs of one security in the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityProfile {
    pub isin: String,
    pub name: String,
    pub asset_class: AssetClass,
    /// The class comes from the name and nobody confirmed it.
    pub guessed: bool,
    /// Total expense ratio in percent. `None` while it is not known.
    pub ter_pct: Option<Decimal>,
}

/// Growth over the whole period, and per year when it is longer than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeriodReturn {
    pub total_pct: Decimal,
    pub per_year_pct: Option<Decimal>,
}

/// Growth since the first day of the period, in percent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisPoint {
    pub date: NaiveDate,
    pub depot_pct: Decimal,
    /// `None` on a day for which the index has no close.
    pub index_pct: Option<Decimal>,
}

/// The depots over one period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotAnalysis {
    pub range: DepotRange,
    /// First day of the period, or `None` without a transaction.
    pub from: Option<NaiveDate>,
    pub as_of: NaiveDate,
    /// Time-weighted return.
    pub depot_return: Option<PeriodReturn>,
    /// Money-weighted return.
    pub personal_return: Option<PeriodReturn>,
    pub index_return: Option<PeriodReturn>,
    pub points: Vec<AnalysisPoint>,
    pub dividends_chf: Decimal,
    pub trading_fees_chf: Decimal,
    /// Buys and sells in the period.
    pub trades: u32,
}

/// Create the tables used by schema version 27.
pub(crate) fn ensure_analysis_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(ANALYSIS_SCHEMA)?;
    Ok(())
}

/// Analyse the depots of one person, or of the household with `None`.
pub fn analyse_depots(
    conn: &Connection,
    owner_id: Option<i64>,
    range: DepotRange,
) -> Result<DepotAnalysis> {
    analyse_depots_on(
        conn,
        owner_id,
        range,
        crate::settings::snapshot_today(conn)?,
    )
}

/// [`analyse_depots`] as of `today`. Tests pass a fixed date.
pub fn analyse_depots_on(
    conn: &Connection,
    owner_id: Option<i64>,
    range: DepotRange,
    today: NaiveDate,
) -> Result<DepotAnalysis> {
    let fx = FxToChf::load(conn, today)?;
    let days = daily_depot_flows(conn, owner_id, today, &fx)?;
    let Some(first) = days.first().map(|day| day.date) else {
        return Ok(empty_analysis(range, today));
    };
    // The first purchases count as well, so the period starts on the day before.
    let from = match window_start(today, range, first) {
        start if start > first => start,
        _ => first.pred_opt().unwrap_or(first),
    };
    let opening = days
        .iter()
        .find(|day| day.date == from)
        .map_or(Decimal::ZERO, |day| day.value);
    let period: Vec<DepotFlow> = days.into_iter().filter(|day| day.date > from).collect();
    let index = WorldIndex::load(conn, &fx)?;
    let points = growth(from, opening, &period, &index);
    let length = (today - from).num_days();
    let costs = trading_costs(conn, owner_id, from, today, &fx)?;
    let last = points.last();
    Ok(DepotAnalysis {
        range,
        from: Some(from),
        as_of: today,
        depot_return: last.map(|point| period_return(point.depot_pct, length)),
        personal_return: money_weighted_growth(opening, &period)
            .and_then(|growth| Decimal::from_f64((growth - 1.0) * 100.0))
            .map(|pct| period_return(pct, length)),
        index_return: last
            .and_then(|point| point.index_pct)
            .map(|pct| period_return(pct, length)),
        dividends_chf: period.iter().map(|day| day.dividends).sum(),
        trading_fees_chf: costs.fees_chf,
        trades: costs.trades,
        points: downsample(points, range.max_points()),
    })
}

fn empty_analysis(range: DepotRange, today: NaiveDate) -> DepotAnalysis {
    DepotAnalysis {
        range,
        from: None,
        as_of: today,
        depot_return: None,
        personal_return: None,
        index_return: None,
        points: Vec::new(),
        dividends_chf: Decimal::ZERO,
        trading_fees_chf: Decimal::ZERO,
        trades: 0,
    }
}

/// Chain the growth of every day. First yesterday's holdings move to today's
/// prices, then the trades of the day count at what they really cost or paid.
/// A payment changes the value that way, but not the growth.
fn growth(
    from: NaiveDate,
    opening: Decimal,
    period: &[DepotFlow],
    index: &WorldIndex,
) -> Vec<AnalysisPoint> {
    let index_start = index.value(from);
    let point = |date: NaiveDate, depot: Decimal| AnalysisPoint {
        date,
        depot_pct: grown_pct(depot),
        index_pct: index_start
            .zip(index.value(date))
            .and_then(|(start, now)| now.checked_div(start))
            .map(grown_pct),
    };
    let mut points = vec![point(from, Decimal::ONE)];
    let mut total = Decimal::ONE;
    let mut before = opening;
    for day in period {
        let traded = (day.held + day.bought, day.value + day.sold + day.dividends);
        for (start, end) in [(before, day.held), traded] {
            if start > Decimal::ZERO && end > Decimal::ZERO {
                total = (total * end / start).round_dp(16);
            }
        }
        before = day.value;
        points.push(point(day.date, total));
    }
    points
}

fn grown_pct(factor: Decimal) -> Decimal {
    ((factor - Decimal::ONE) * Decimal::ONE_HUNDRED).round_dp(4)
}

/// Growth over the period at which every payment, compounded until its end,
/// adds up to the closing value. Found by bisection, because it has no formula.
fn money_weighted_growth(opening: Decimal, period: &[DepotFlow]) -> Option<f64> {
    let length = period.len() as f64;
    let mut payments = vec![(opening.to_f64()?, 1.0)];
    for (index, day) in period.iter().enumerate() {
        let elapsed = index as f64;
        if !day.bought.is_zero() {
            payments.push((day.bought.to_f64()?, (length - elapsed) / length));
        }
        let paid_out = day.sold + day.dividends;
        if !paid_out.is_zero() {
            payments.push((-paid_out.to_f64()?, (length - elapsed - 1.0) / length));
        }
    }
    let closing = period.last()?.value.to_f64()?;
    let surplus = |growth: f64| {
        payments
            .iter()
            .map(|(amount, share)| amount * growth.powf(*share))
            .sum::<f64>()
            - closing
    };
    let mut high = 1.0;
    while surplus(high) <= 0.0 {
        high *= 2.0;
        if high > MAX_GROWTH {
            return None;
        }
    }
    let mut low = 0.0;
    for _ in 0..200 {
        let middle = (low + high) / 2.0;
        if surplus(middle) <= 0.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    Some(high)
}

fn period_return(total_pct: Decimal, days: i64) -> PeriodReturn {
    let years = days as f64 / DAYS_PER_YEAR;
    let per_year = (years > 1.0)
        .then(|| total_pct.to_f64())
        .flatten()
        .map(|pct| ((1.0 + pct / 100.0).max(0.0).powf(1.0 / years) - 1.0) * 100.0)
        .and_then(Decimal::from_f64);
    PeriodReturn {
        total_pct: total_pct.round_dp(2),
        per_year_pct: per_year.map(|pct| pct.round_dp(2)),
    }
}

/// The world index in CHF.
struct WorldIndex<'a> {
    closes: Vec<(NaiveDate, Decimal, String)>,
    fx: &'a FxToChf,
}

impl<'a> WorldIndex<'a> {
    fn load(conn: &Connection, fx: &'a FxToChf) -> Result<Self> {
        let closes = prices_by_isin(conn)?.remove(WORLD_INDEX_ISIN);
        Ok(Self {
            closes: closes.unwrap_or_default(),
            fx,
        })
    }

    fn value(&self, day: NaiveDate) -> Option<Decimal> {
        let known = self.closes.partition_point(|(date, _, _)| *date <= day);
        let (_, price, currency) = if let Some(close) = self.closes[..known].last() {
            if (day - close.0).num_days() > MAX_INDEX_AGE_DAYS {
                return None;
            }
            close
        } else {
            // The period starts on a weekend or holiday before the first stored
            // close. The first close stands in when it is only a few days later.
            let close = self.closes.first()?;
            if (close.0 - day).num_days() > MAX_INDEX_AGE_DAYS {
                return None;
            }
            close
        };
        Some(price * self.fx.rate(currency, day)?)
    }
}

struct TradingCosts {
    fees_chf: Decimal,
    trades: u32,
}

fn trading_costs(
    conn: &Connection,
    owner_id: Option<i64>,
    from: NaiveDate,
    today: NaiveDate,
    fx: &FxToChf,
) -> Result<TradingCosts> {
    let mut stmt = conn.prepare(
        "SELECT t.trade_date, t.currency, t.fees
         FROM transactions t
         JOIN accounts a ON a.id = t.account_id
         WHERE a.kind = ?1 AND t.kind IN ('Buy', 'Sell')
           AND t.trade_date > ?2 AND t.trade_date <= ?3
           AND (?4 IS NULL OR a.owner_id = ?4)",
    )?;
    let mut rows = stmt.query(params![
        BROKER_ACCOUNT_KIND,
        from.to_string(),
        today.to_string(),
        owner_id
    ])?;
    let mut costs = TradingCosts {
        fees_chf: Decimal::ZERO,
        trades: 0,
    };
    while let Some(row) = rows.next()? {
        costs.trades += 1;
        let Some(fees) = row.get::<_, Option<String>>(2)? else {
            continue;
        };
        let day = parse_date(text_column(row, 0)?)?;
        if let Some(rate) = fx.rate(text_column(row, 1)?, day) {
            costs.fees_chf += parse_decimal(&fees)?.abs() * rate;
        }
    }
    Ok(costs)
}

/// Every security of the ledger under its current ISIN, ordered by name.
pub fn list_security_profiles(conn: &Connection) -> Result<Vec<SecurityProfile>> {
    let aliases = alias_map(conn)?;
    let mut stmt = conn.prepare("SELECT isin, asset_class, ter_pct FROM security_profiles")?;
    let mut stored: BTreeMap<String, (Option<AssetClass>, Option<Decimal>)> = BTreeMap::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let class = row.get::<_, Option<String>>(1)?;
        let ter = row.get::<_, Option<String>>(2)?;
        stored.insert(
            row.get(0)?,
            (
                class.as_deref().and_then(AssetClass::parse),
                ter.as_deref().map(parse_decimal).transpose()?,
            ),
        );
    }
    let mut stmt = conn.prepare("SELECT isin, name FROM securities ORDER BY name, isin")?;
    let securities = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(securities
        .into_iter()
        .filter(|(isin, _)| resolve_isin(isin, &aliases).is_ok_and(|current| current == *isin))
        .map(|(isin, name)| {
            let (class, ter_pct) = stored.remove(&isin).unwrap_or_default();
            SecurityProfile {
                asset_class: class.unwrap_or_else(|| AssetClass::guess(&isin, &name)),
                guessed: class.is_none(),
                ter_pct,
                isin,
                name,
            }
        })
        .collect())
}

/// Set the class and the yearly costs of a security. `None` forgets the value.
pub fn save_security_profile(
    conn: &Connection,
    isin: &str,
    asset_class: Option<AssetClass>,
    ter_pct: Option<Decimal>,
) -> Result<()> {
    let isin = normalize_isin(isin)?;
    let known: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM securities WHERE isin = ?1)",
        params![isin],
        |row| row.get(0),
    )?;
    if !known {
        return Err(Error::UnknownSecurity(isin));
    }
    if ter_pct.is_some_and(|ter| ter < Decimal::ZERO || ter > Decimal::TEN) {
        return Err(Error::InvalidSecurityProfile);
    }
    conn.execute(
        "INSERT INTO security_profiles (isin, asset_class, ter_pct, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(isin) DO UPDATE SET
            asset_class = excluded.asset_class,
            ter_pct = excluded.ter_pct,
            updated_at = excluded.updated_at",
        params![
            isin,
            asset_class.map(AssetClass::as_str),
            ter_pct.map(canonical_decimal),
            timestamp(),
        ],
    )?;
    Ok(())
}

/// The target share of each asset class in percent. Empty without targets.
pub fn list_allocation_targets(conn: &Connection) -> Result<Vec<(AssetClass, Decimal)>> {
    let mut stmt = conn.prepare("SELECT asset_class, pct FROM allocation_targets")?;
    let mut rows = stmt.query([])?;
    let mut targets = Vec::new();
    while let Some(row) = rows.next()? {
        if let Some(class) = AssetClass::parse(text_column(row, 0)?) {
            targets.push((class, parse_decimal(text_column(row, 1)?)?));
        }
    }
    targets.sort_by_key(|(class, _)| *class);
    Ok(targets)
}

/// Replace the targets of the household. An empty list removes them.
pub fn save_allocation_targets(conn: &Connection, targets: &[(AssetClass, Decimal)]) -> Result<()> {
    let classes: BTreeSet<AssetClass> = targets.iter().map(|(class, _)| *class).collect();
    let total: Decimal = targets.iter().map(|(_, pct)| *pct).sum();
    if classes.len() != targets.len()
        || targets.iter().any(|(_, pct)| *pct < Decimal::ZERO)
        || (!targets.is_empty() && total != Decimal::ONE_HUNDRED)
    {
        return Err(Error::InvalidAllocationTargets);
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM allocation_targets", [])?;
    for (class, pct) in targets.iter().filter(|(_, pct)| !pct.is_zero()) {
        tx.execute(
            "INSERT INTO allocation_targets (asset_class, pct) VALUES (?1, ?2)",
            params![class.as_str(), canonical_decimal(*pct)],
        )?;
    }
    tx.commit()?;
    Ok(())
}
