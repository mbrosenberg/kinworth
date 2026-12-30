//! Transaction replay for historical depot market value and cost basis.
//!
//! Broker cash is ignored. Securities are rebuilt day by day from buys, sells,
//! partial sells, and split or transfer rows when a transaction records one.
//! ISIN aliases keep a migrated fund on one holding. Amounts that are not
//! already in CHF are converted with the historical CHF rate for that date.
//! Days without a market close use a straight line between the prices the
//! ledger does know: the transaction prices and the next close or live quote.
//! A holding therefore starts at its purchase price and never disappears.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike, Months, NaiveDate};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;

use crate::accounts::{
    BROKER_ACCOUNT_KIND, CATEGORY_FREE_ASSETS, CATEGORY_PILLAR2, CATEGORY_PILLAR3A,
};
use crate::currency::normalize_isin;
use crate::db_util::{parse_date, parse_decimal};
use crate::error::{Error, Result};
use crate::historical_market::{
    fx_to_chf_by_currency, historical_quotes_fetched, historical_series_is_unusable,
    latest_on_or_before, prices_by_isin, STALE_CLOSE_DAYS,
};
use crate::isin_alias::{alias_map, resolve_isin};
use crate::model::TransactionKind;
use crate::pricing::MANUAL_SOURCE;

/// Supported chart windows. `Max` starts at the first broker transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepotRange {
    OneMonth,
    ThreeMonths,
    SixMonths,
    YearToDate,
    OneYear,
    Max,
}

impl DepotRange {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "1M" => Some(Self::OneMonth),
            "3M" => Some(Self::ThreeMonths),
            "6M" => Some(Self::SixMonths),
            "YTD" => Some(Self::YearToDate),
            "1Y" | "1J" => Some(Self::OneYear),
            "MAX" | "ALL" => Some(Self::Max),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OneMonth => "1M",
            Self::ThreeMonths => "3M",
            Self::SixMonths => "6M",
            Self::YearToDate => "YTD",
            Self::OneYear => "1Y",
            Self::Max => "MAX",
        }
    }

    fn max_points(self) -> usize {
        match self {
            Self::OneMonth => 40,
            Self::ThreeMonths => 100,
            Self::SixMonths => 140,
            Self::YearToDate | Self::OneYear => 200,
            Self::Max => 260,
        }
    }
}

/// Filters for one depot-history read. `None` category means every pillar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotHistoryFilter {
    pub owner_id: Option<i64>,
    pub category: Option<String>,
    pub account_id: Option<i64>,
    pub account_key: Option<String>,
    pub range: DepotRange,
}

/// One broker depot the chart can be narrowed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotAccountOption {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub category: String,
    pub owner_id: Option<i64>,
    pub institution: Option<String>,
}

/// A security that used a transaction price because no market series covered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotFallbackPosition {
    pub isin: String,
    pub name: String,
}

/// How the series was priced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotCoverage {
    pub historical_fetched: bool,
    pub market_series_count: u32,
    pub fallback_count: u32,
    pub fallback_positions: Vec<DepotFallbackPosition>,
}

/// One calendar point, all in CHF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotHistoryPoint {
    pub date: NaiveDate,
    pub market_value_chf: Decimal,
    pub invested_capital_chf: Decimal,
    pub unrealized_pnl_chf: Decimal,
    pub return_pct: Decimal,
}

/// Latest point in the selected window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotHistorySummary {
    pub market_value_chf: Decimal,
    pub invested_capital_chf: Decimal,
    pub unrealized_pnl_chf: Decimal,
    pub return_pct: Decimal,
    /// Cumulative realized gain from sells against average cost, in CHF.
    pub realized_gain_chf: Decimal,
    /// Cumulative dividends and distributions converted to CHF.
    pub dividends_chf: Decimal,
}

/// Replay result for the selected owner, pillar, depot, and range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotHistory {
    pub range: DepotRange,
    pub category: Option<String>,
    pub account_id: Option<i64>,
    pub account_key: Option<String>,
    pub owner_id: Option<i64>,
    pub as_of: NaiveDate,
    pub points: Vec<DepotHistoryPoint>,
    pub summary: DepotHistorySummary,
    pub coverage: DepotCoverage,
    pub accounts: Vec<DepotAccountOption>,
}

/// Read depot history through the ledger's local calendar day.
pub fn list_depot_history(conn: &Connection, filter: &DepotHistoryFilter) -> Result<DepotHistory> {
    let today = crate::settings::snapshot_today(conn)?;
    list_depot_history_on(conn, filter, today)
}

/// Read depot history as of `today`. Tests pass a fixed date.
pub fn list_depot_history_on(
    conn: &Connection,
    filter: &DepotHistoryFilter,
    today: NaiveDate,
) -> Result<DepotHistory> {
    validate_category(filter.category.as_deref())?;
    let accounts = broker_accounts(conn)?;
    if let Some(id) = filter.account_id {
        if !accounts.iter().any(|account| account.id == id) {
            return Err(Error::UnknownAccount(id.to_string()));
        }
    }
    if let Some(key) = filter
        .account_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
    {
        if !accounts.iter().any(|account| account.key == key) {
            return Err(Error::UnknownAccount(key.to_string()));
        }
    }
    let visible = accounts
        .iter()
        .filter(|account| owner_matches(account.owner_id, filter.owner_id))
        .cloned()
        .collect::<Vec<_>>();
    let selected = visible
        .iter()
        .filter(|account| account_selected(account, filter))
        .cloned()
        .collect::<Vec<_>>();
    let selected_ids: BTreeSet<i64> = selected.iter().map(|account| account.id).collect();
    let book = load_replay_book(conn, &selected_ids, today)?;
    let series = build_series(&book, filter.range, today)?;
    let mut summary = series
        .points
        .last()
        .map(summary_from_point)
        .unwrap_or_default();
    summary.realized_gain_chf = series.realized_gain_chf;
    summary.dividends_chf = series.dividends_chf;
    Ok(DepotHistory {
        range: filter.range,
        category: filter.category.clone(),
        account_id: filter.account_id,
        account_key: filter
            .account_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_string),
        owner_id: filter.owner_id,
        as_of: today,
        points: series.points,
        summary,
        coverage: DepotCoverage {
            historical_fetched: historical_quotes_fetched(conn)?,
            market_series_count: series.market_series_count,
            fallback_count: series.fallback_count,
            fallback_positions: series.fallback_positions,
        },
        accounts: visible,
    })
}

/// Everything a day-by-day replay reads, loaded once.
struct ReplayBook {
    trades: Vec<ReplayTrade>,
    /// Usable daily closes per canonical ISIN.
    prices: BTreeMap<String, Vec<Close>>,
    /// Known prices for days before or without a usable close.
    anchors: BTreeMap<String, Vec<Close>>,
    /// Last close and later prices of each series that ended a while ago.
    tails: BTreeMap<String, Vec<Close>>,
    live_prices: BTreeMap<String, LivePrice>,
    fx: FxToChf,
}

type Close = (NaiveDate, Decimal, String);

/// CHF rates per currency: the daily series first, then the live rate.
pub(crate) struct FxToChf {
    series: BTreeMap<String, Vec<(NaiveDate, Decimal)>>,
    live: BTreeMap<String, Decimal>,
}

impl FxToChf {
    pub(crate) fn load(conn: &Connection, today: NaiveDate) -> Result<Self> {
        Ok(Self {
            series: fx_to_chf_by_currency(conn)?,
            live: live_fx_to_chf(conn, today)?,
        })
    }

    /// CHF per one unit of `currency` on `day`. `None` when no rate is known.
    pub(crate) fn rate(&self, currency: &str, day: NaiveDate) -> Option<Decimal> {
        if currency.eq_ignore_ascii_case("CHF") {
            return Some(Decimal::ONE);
        }
        if let Some(series) = self
            .series
            .get(currency)
            .filter(|series| !series.is_empty())
        {
            if let Some((_, rate)) = latest_on_or_before(series, day) {
                return Some(*rate);
            }
            // A historical series that starts after `day` is carried backward so
            // `today` does not switch from a missing rate to a different live FX.
            if let Some((_, rate)) = series.first() {
                return Some(*rate);
            }
        }
        // Missing historical FX uses the live rate on every day. A foreign
        // currency is never treated as 1:1 with CHF.
        self.live.get(currency).copied()
    }
}

fn load_replay_book(
    conn: &Connection,
    selected_ids: &BTreeSet<i64>,
    today: NaiveDate,
) -> Result<ReplayBook> {
    let aliases = alias_map(conn)?;
    let mut all = Vec::new();
    for trade in load_trades(conn)? {
        let Some(raw_isin) = trade.isin.clone() else {
            continue;
        };
        let canonical = resolve_isin(&raw_isin, &aliases).unwrap_or(raw_isin);
        all.push(ReplayTrade {
            id: trade.id,
            account_id: trade.account_id,
            trade_date: trade.trade_date,
            kind: trade.kind,
            currency: trade.currency,
            price: trade.price,
            shares: trade.shares,
            amount: trade.amount,
            isin: canonical,
            value: trade.value,
            value_currency: trade.value_currency,
            security_name: trade.security_name,
            raw_type: trade.raw_type,
        });
    }
    all.sort_by(|left, right| {
        left.trade_date
            .cmp(&right.trade_date)
            .then(left.id.cmp(&right.id))
    });
    let fx = FxToChf::load(conn, today)?;
    let live_prices = live_prices(conn, today)?;
    let prices = usable_price_book(prices_by_isin(conn)?, &live_prices, &fx, today);
    // Anchors come from every depot, so narrowing the chart to one depot does
    // not change what a security was worth.
    let anchors = price_anchors(&all, &prices, &live_prices, today);
    let tails = outdated_tails(&all, &prices, &live_prices, today);
    all.retain(|trade| selected_ids.contains(&trade.account_id));
    Ok(ReplayBook {
        trades: all,
        prices,
        anchors,
        tails,
        live_prices,
        fx,
    })
}

/// Transaction prices of each security, closed by its first market close or,
/// without a usable series, by the live quote on `today`.
///
/// A security is left out when its prices cannot be joined by a line: they are
/// quoted in different currencies, or a split changed the unit in between.
fn price_anchors(
    trades: &[ReplayTrade],
    prices: &BTreeMap<String, Vec<Close>>,
    live_prices: &BTreeMap<String, LivePrice>,
    today: NaiveDate,
) -> BTreeMap<String, Vec<Close>> {
    let mut split = BTreeSet::new();
    let mut by_isin: BTreeMap<String, BTreeMap<NaiveDate, (Decimal, String)>> = BTreeMap::new();
    for trade in trades {
        if !matches!(trade.kind, TransactionKind::Buy | TransactionKind::Sell) {
            continue;
        }
        if is_split(&trade.raw_type) {
            split.insert(trade.isin.clone());
        } else if trade.price > Decimal::ZERO && trade.trade_date <= today {
            by_isin
                .entry(trade.isin.clone())
                .or_default()
                .insert(trade.trade_date, (trade.price, trade.currency.clone()));
        }
    }
    let mut anchors = BTreeMap::new();
    for (isin, known) in by_isin {
        if split.contains(&isin) {
            continue;
        }
        let end = match prices.get(&isin).and_then(|series| series.first()) {
            Some(close) => Some(close.clone()),
            None => live_prices
                .get(&isin)
                .map(|live| (today, live.price, live.currency.clone())),
        };
        let mut line: Vec<Close> = known
            .into_iter()
            .filter(|(date, _)| end.as_ref().is_none_or(|(last, _, _)| date < last))
            .map(|(date, (price, currency))| (date, price, currency))
            .collect();
        line.extend(end);
        let one_currency = line
            .windows(2)
            .all(|pair| pair[0].2.eq_ignore_ascii_case(&pair[1].2));
        if one_currency && !line.is_empty() {
            anchors.insert(isin, line);
        }
    }
    anchors
}

/// Line from the last close over the trades to the live quote where the closes
/// ended a while ago. Holding that close would book the whole change since then on `today`.
fn outdated_tails(
    trades: &[ReplayTrade],
    prices: &BTreeMap<String, Vec<Close>>,
    live_prices: &BTreeMap<String, LivePrice>,
    today: NaiveDate,
) -> BTreeMap<String, Vec<Close>> {
    let mut tails = BTreeMap::new();
    for (isin, series) in prices {
        let (Some(last), Some(live)) = (series.last(), live_prices.get(isin)) else {
            continue;
        };
        let later = trades.iter().filter(|trade| {
            trade.isin == *isin && trade.trade_date > last.0 && trade.trade_date <= today
        });
        if (today - last.0).num_days() <= STALE_CLOSE_DAYS
            || live.as_of <= last.0
            || !live.currency.eq_ignore_ascii_case(&last.2)
            || later.clone().any(|trade| is_split(&trade.raw_type))
        {
            continue;
        }
        let mut line = BTreeMap::from([(last.0, last.1)]);
        line.extend(
            later
                .filter(|trade| {
                    matches!(trade.kind, TransactionKind::Buy | TransactionKind::Sell)
                        && trade.price > Decimal::ZERO
                        && trade.currency.eq_ignore_ascii_case(&last.2)
                })
                .map(|trade| (trade.trade_date, trade.price)),
        );
        line.insert(live.as_of, live.price);
        let line = line
            .into_iter()
            .map(|(date, price)| (date, price, last.2.clone()));
        tails.insert(isin.clone(), line.collect());
    }
    tails
}

/// Price on `day` along the straight line between the two nearest anchors.
fn anchored_price(anchors: &[Close], day: NaiveDate) -> Option<(Decimal, String)> {
    let index = anchors.partition_point(|(date, _, _)| *date <= day);
    let next = anchors.get(index);
    let Some((from, price, currency)) = index.checked_sub(1).and_then(|at| anchors.get(at)) else {
        return next.map(|(_, price, currency)| (*price, currency.clone()));
    };
    let Some((to, target, _)) = next else {
        return Some((*price, currency.clone()));
    };
    let span = Decimal::from((*to - *from).num_days());
    let elapsed = Decimal::from((day - *from).num_days());
    let value = price + (target - price) * elapsed / span;
    Some((value.round_dp(8), currency.clone()))
}

/// One replayed day, per depot account.
pub(crate) struct DepotDay {
    pub(crate) date: NaiveDate,
    /// Market value in CHF.
    pub(crate) value: BTreeMap<i64, Decimal>,
    /// Buys minus sells in CHF since the first transaction.
    pub(crate) net_invested: BTreeMap<i64, Decimal>,
}

/// Every day from the first broker transaction to `today`, without gaps.
pub(crate) fn daily_depot_values(
    conn: &Connection,
    owner_id: Option<i64>,
    today: NaiveDate,
) -> Result<Vec<DepotDay>> {
    let selected = broker_accounts(conn)?
        .iter()
        .filter(|account| owner_matches(account.owner_id, owner_id))
        .map(|account| account.id)
        .collect();
    let book = load_replay_book(conn, &selected, today)?;
    let mut days = Vec::new();
    replay(&book, today, |day| {
        days.push(DepotDay {
            date: day.date,
            value: value_lots(day.lots, &book, day.date, today).by_account,
            net_invested: day.cashflows.net_invested_chf.clone(),
        });
    });
    Ok(days)
}

fn validate_category(category: Option<&str>) -> Result<()> {
    match category {
        None => Ok(()),
        Some(CATEGORY_FREE_ASSETS | CATEGORY_PILLAR3A | CATEGORY_PILLAR2) => Ok(()),
        Some(value) => Err(Error::InvalidAccountCategory(value.to_string())),
    }
}

fn owner_matches(account_owner: Option<i64>, filter: Option<i64>) -> bool {
    match filter {
        None => true,
        Some(owner) => account_owner == Some(owner),
    }
}

fn account_selected(account: &DepotAccountOption, filter: &DepotHistoryFilter) -> bool {
    if let Some(id) = filter.account_id {
        if account.id != id {
            return false;
        }
    }
    if let Some(key) = filter
        .account_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
    {
        if account.key != key {
            return false;
        }
    }
    if let Some(category) = filter.category.as_deref() {
        if account.category != category {
            return false;
        }
    }
    true
}

#[derive(Clone)]
struct ReplayTrade {
    id: i64,
    account_id: i64,
    trade_date: NaiveDate,
    kind: TransactionKind,
    currency: String,
    price: Decimal,
    shares: Option<Decimal>,
    amount: Decimal,
    isin: String,
    value: Decimal,
    value_currency: String,
    security_name: String,
    raw_type: String,
}

struct StoredTrade {
    id: i64,
    account_id: i64,
    trade_date: NaiveDate,
    kind: TransactionKind,
    currency: String,
    price: Decimal,
    shares: Option<Decimal>,
    amount: Decimal,
    isin: Option<String>,
    value: Decimal,
    value_currency: String,
    security_name: String,
    raw_type: String,
}

#[derive(Clone)]
struct Lot {
    shares: Decimal,
    cost_chf: Decimal,
    #[allow(dead_code)]
    incomplete: bool,
    name: String,
    unit_price: Decimal,
    unit_currency: String,
    has_unit_price: bool,
}

impl Default for Lot {
    fn default() -> Self {
        Self {
            shares: Decimal::ZERO,
            cost_chf: Decimal::ZERO,
            incomplete: false,
            name: String::new(),
            unit_price: Decimal::ZERO,
            unit_currency: "CHF".to_string(),
            has_unit_price: false,
        }
    }
}

struct BuiltSeries {
    points: Vec<DepotHistoryPoint>,
    market_series_count: u32,
    fallback_count: u32,
    fallback_positions: Vec<DepotFallbackPosition>,
    realized_gain_chf: Decimal,
    dividends_chf: Decimal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PriceOrigin {
    Market,
    Fallback,
}

struct DayQuote {
    price: Decimal,
    currency: String,
    origin: PriceOrigin,
}

/// Ledger state at the end of one replayed day.
struct ReplayDay<'a> {
    date: NaiveDate,
    traded: bool,
    lots: &'a BTreeMap<(i64, String), Lot>,
    cashflows: &'a CashflowTotals,
}

/// Apply the trades in date order and visit every day up to `today`.
fn replay(book: &ReplayBook, today: NaiveDate, mut visit: impl FnMut(ReplayDay<'_>)) {
    let Some(first) = book.trades.first().map(|trade| trade.trade_date) else {
        return;
    };
    let mut lots: BTreeMap<(i64, String), Lot> = BTreeMap::new();
    let mut cashflows = CashflowTotals::default();
    let mut cursor = 0usize;
    for date in first.iter_days().take_while(|day| *day <= today) {
        let start = cursor;
        while let Some(trade) = book
            .trades
            .get(cursor)
            .filter(|trade| trade.trade_date == date)
        {
            apply_trade(&mut lots, trade, &book.fx, date, &mut cashflows);
            cursor += 1;
        }
        visit(ReplayDay {
            date,
            traded: cursor > start,
            lots: &lots,
            cashflows: &cashflows,
        });
    }
}

fn build_series(book: &ReplayBook, range: DepotRange, today: NaiveDate) -> Result<BuiltSeries> {
    let Some(first) = book.trades.first().map(|trade| trade.trade_date) else {
        return Ok(empty_series());
    };
    let window_start = window_start(today, range, first);
    let mut points = Vec::new();
    let mut origins: BTreeMap<String, (bool, bool, String)> = BTreeMap::new();
    let mut saw_activity = false;
    let mut realized_gain_chf = Decimal::ZERO;
    let mut dividends_chf = Decimal::ZERO;
    replay(book, today, |day| {
        realized_gain_chf = day.cashflows.realized_gain_chf;
        dividends_chf = day.cashflows.dividends_chf;
        if day.date < window_start {
            return;
        }
        let valued = value_lots(day.lots, book, day.date, today);
        if day.traded || valued.shares_open {
            saw_activity = true;
        }
        for (isin, origin, name) in valued.origins {
            let entry = origins.entry(isin).or_insert((false, false, name.clone()));
            entry.2 = name;
            match origin {
                PriceOrigin::Market => entry.0 = true,
                PriceOrigin::Fallback => entry.1 = true,
            }
        }
        points.push(valued.point);
    });
    if !saw_activity {
        return Ok(empty_series());
    }
    let points = downsample(points, range.max_points());
    let mut market_series_count = 0u32;
    let mut fallback_positions = Vec::new();
    for (isin, (market, fallback, name)) in origins {
        if market {
            market_series_count += 1;
        }
        if fallback {
            fallback_positions.push(DepotFallbackPosition { isin, name });
        }
    }
    fallback_positions
        .sort_by(|left, right| left.name.cmp(&right.name).then(left.isin.cmp(&right.isin)));
    let fallback_count = fallback_positions.len() as u32;
    Ok(BuiltSeries {
        points,
        market_series_count,
        fallback_count,
        fallback_positions,
        realized_gain_chf,
        dividends_chf,
    })
}

fn empty_series() -> BuiltSeries {
    BuiltSeries {
        points: Vec::new(),
        market_series_count: 0,
        fallback_count: 0,
        fallback_positions: Vec::new(),
        realized_gain_chf: Decimal::ZERO,
        dividends_chf: Decimal::ZERO,
    }
}

struct ValuedDay {
    point: DepotHistoryPoint,
    by_account: BTreeMap<i64, Decimal>,
    shares_open: bool,
    origins: Vec<(String, PriceOrigin, String)>,
}

fn value_lots(
    lots: &BTreeMap<(i64, String), Lot>,
    book: &ReplayBook,
    day: NaiveDate,
    today: NaiveDate,
) -> ValuedDay {
    let mut market = Decimal::ZERO;
    let mut invested = Decimal::ZERO;
    let mut by_account: BTreeMap<i64, Decimal> = BTreeMap::new();
    let mut shares_open = false;
    let mut origins = Vec::new();
    for ((account_id, isin), lot) in lots {
        if lot.shares.is_zero() {
            continue;
        }
        shares_open = true;
        invested += lot.cost_chf;
        // A sell without a prior buy leaves a negative lot. Valuing it as
        // shares * price would subtract a market value from a positive cost
        // basis built from sale proceeds. Keep the proceeds in invested
        // capital and mark the lot at that same amount so P&L stays zero.
        let (contribution, origin) = if lot.shares.is_sign_negative() {
            (lot.cost_chf, PriceOrigin::Fallback)
        } else {
            quote_for(isin, lot, book, day, today)
                .and_then(|quote| {
                    let rate = book.fx.rate(&quote.currency, day)?;
                    Some((lot.shares * quote.price * rate, quote.origin))
                })
                .unwrap_or((lot.cost_chf, PriceOrigin::Fallback))
        };
        market += contribution;
        *by_account.entry(*account_id).or_default() += contribution;
        origins.push((isin.clone(), origin, lot.name.clone()));
    }
    let pnl = unrealized(market, invested);
    ValuedDay {
        point: DepotHistoryPoint {
            date: day,
            market_value_chf: market,
            invested_capital_chf: invested,
            unrealized_pnl_chf: pnl,
            return_pct: return_pct(pnl, invested),
        },
        by_account,
        shares_open,
        origins,
    }
}

fn quote_for(
    isin: &str,
    lot: &Lot,
    book: &ReplayBook,
    day: NaiveDate,
    today: NaiveDate,
) -> Option<DayQuote> {
    let series = book.prices.get(isin).filter(|series| !series.is_empty());
    let live = book.live_prices.get(isin);
    let origin = match series {
        Some(_) => PriceOrigin::Market,
        None => PriceOrigin::Fallback,
    };
    if day == today {
        if let Some(live) = live {
            return Some(live_quote(live, origin));
        }
    }
    if let Some((price, currency)) = book
        .tails
        .get(isin)
        .filter(|tail| tail.first().is_some_and(|last| last.0 < day))
        .and_then(|tail| anchored_price(tail, day))
    {
        return Some(DayQuote {
            price,
            currency,
            origin,
        });
    }
    if let Some(quote) = series.and_then(|series| historical_quote(series, day)) {
        return Some(quote);
    }
    // No close covers this day. Holding the last transaction price would draw
    // a cliff where the market data begins, and holding today's quote would
    // book the whole gain on the day of purchase.
    if let Some((price, currency)) = book
        .anchors
        .get(isin)
        .and_then(|anchors| anchored_price(anchors, day))
    {
        return Some(DayQuote {
            price,
            currency,
            origin,
        });
    }
    if let Some(live) = live {
        return Some(live_quote(live, origin));
    }
    if let Some(quote) = series.and_then(|series| first_historical_quote(series)) {
        return Some(quote);
    }
    if lot.has_unit_price && lot.unit_price > Decimal::ZERO {
        return Some(DayQuote {
            price: lot.unit_price,
            currency: lot.unit_currency.clone(),
            origin: PriceOrigin::Fallback,
        });
    }
    None
}

fn live_quote(live: &LivePrice, origin: PriceOrigin) -> DayQuote {
    DayQuote {
        price: live.price,
        currency: live.currency.clone(),
        origin,
    }
}

fn usable_price_book(
    prices: BTreeMap<String, Vec<(NaiveDate, Decimal, String)>>,
    live_prices: &BTreeMap<String, LivePrice>,
    fx: &FxToChf,
    today: NaiveDate,
) -> BTreeMap<String, Vec<(NaiveDate, Decimal, String)>> {
    prices
        .into_iter()
        .filter(|(isin, series)| {
            let live = live_prices.get(isin);
            !historical_series_is_unusable(
                series,
                live.map(|quote| quote.price),
                live.map(|quote| quote.currency.as_str()),
                today,
                |currency, day| fx.rate(currency, day),
            )
        })
        .collect()
}

#[derive(Default)]
struct CashflowTotals {
    realized_gain_chf: Decimal,
    dividends_chf: Decimal,
    /// Buys minus sells per account.
    net_invested_chf: BTreeMap<i64, Decimal>,
}

fn apply_trade(
    lots: &mut BTreeMap<(i64, String), Lot>,
    trade: &ReplayTrade,
    fx: &FxToChf,
    day: NaiveDate,
    cashflows: &mut CashflowTotals,
) {
    if trade.kind == TransactionKind::Dividend || is_distribution(&trade.raw_type) {
        if let Some(amount) = chf_flow(trade, fx, day) {
            cashflows.dividends_chf += amount;
        }
        return;
    }
    if !matches!(trade.kind, TransactionKind::Buy | TransactionKind::Sell) {
        return;
    }
    let key = (trade.account_id, trade.isin.clone());
    let lot = lots.entry(key).or_default();
    if !trade.security_name.is_empty() {
        lot.name = trade.security_name.clone();
    }
    if is_split(&trade.raw_type) && trade.price.is_zero() {
        if let Some(ratio) = trade.shares.filter(|shares| *shares > Decimal::ZERO) {
            if lot.has_unit_price {
                lot.unit_price /= ratio;
            }
            lot.shares *= ratio;
            if lot.shares.is_zero() {
                lot.cost_chf = Decimal::ZERO;
            }
        }
        return;
    }
    let Some(shares) = trade.shares.filter(|shares| *shares > Decimal::ZERO) else {
        lot.incomplete = true;
        return;
    };
    let flow = chf_flow(trade, fx, day);
    match (trade.kind, flow) {
        (TransactionKind::Buy, Some(cost)) => {
            *cashflows
                .net_invested_chf
                .entry(trade.account_id)
                .or_default() += cost;
            cashflows.realized_gain_chf += apply_buy(lot, shares, cost);
        }
        (TransactionKind::Sell, Some(proceeds)) => {
            *cashflows
                .net_invested_chf
                .entry(trade.account_id)
                .or_default() -= proceeds;
            cashflows.realized_gain_chf += apply_sell(lot, shares, proceeds);
        }
        (kind, None) => apply_unpriced(lot, kind, shares),
        _ => {}
    }
    if trade.price > Decimal::ZERO {
        lot.unit_price = trade.price;
        lot.unit_currency = trade.currency.clone();
        lot.has_unit_price = true;
    }
}

fn historical_quote(series: &[(NaiveDate, Decimal, String)], day: NaiveDate) -> Option<DayQuote> {
    let index = series.partition_point(|(date, _, _)| *date <= day);
    if index == 0 {
        return None;
    }
    let (_, price, currency) = &series[index - 1];
    Some(DayQuote {
        price: *price,
        currency: currency.clone(),
        origin: PriceOrigin::Market,
    })
}

fn first_historical_quote(series: &[(NaiveDate, Decimal, String)]) -> Option<DayQuote> {
    let (_, price, currency) = series.first()?;
    Some(DayQuote {
        price: *price,
        currency: currency.clone(),
        origin: PriceOrigin::Market,
    })
}

fn chf_flow(trade: &ReplayTrade, fx: &FxToChf, day: NaiveDate) -> Option<Decimal> {
    let convert = |amount: Decimal, currency: &str| Some(amount.abs() * fx.rate(currency, day)?);
    convert(trade.value, &trade.value_currency).or_else(|| convert(trade.amount, &trade.currency))
}

/// Buy cost is added in full. Covering a short closes it at average proceeds first.
/// This matches `positions::apply_buy`. Returns the realized gain from covering a short.
fn apply_buy(lot: &mut Lot, shares: Decimal, cost: Decimal) -> Decimal {
    if lot.shares.is_sign_negative() {
        let short = lot.shares.abs();
        let cover = shares.min(short);
        let proceeds_closed = if cover == short {
            lot.cost_chf
        } else {
            lot.cost_chf * cover / short
        };
        let cost_closed = if cover == shares {
            cost
        } else {
            cost * cover / shares
        };
        lot.cost_chf -= proceeds_closed;
        lot.shares += cover;
        let leftover = shares - cover;
        if leftover.is_zero() && lot.shares.is_zero() {
            lot.cost_chf = Decimal::ZERO;
        } else if !leftover.is_zero() {
            lot.shares += leftover;
            lot.cost_chf = cost - cost_closed;
        }
        proceeds_closed - cost_closed
    } else {
        lot.shares += shares;
        lot.cost_chf += cost;
        Decimal::ZERO
    }
}

/// A partial sell removes average cost. Proceeds do not change the remaining basis.
/// This matches `positions::apply_sell`. Returns the realized gain on the closed long.
fn apply_sell(lot: &mut Lot, shares: Decimal, proceeds: Decimal) -> Decimal {
    if lot.shares.is_sign_positive() {
        let close = shares.min(lot.shares);
        let cost_closed = if close == lot.shares {
            lot.cost_chf
        } else {
            lot.cost_chf * close / lot.shares
        };
        let proceeds_closed = if close == shares {
            proceeds
        } else {
            proceeds * close / shares
        };
        lot.cost_chf -= cost_closed;
        lot.shares -= close;
        let leftover = shares - close;
        if leftover.is_zero() && lot.shares.is_zero() {
            lot.cost_chf = Decimal::ZERO;
        } else if !leftover.is_zero() {
            lot.shares -= leftover;
            lot.cost_chf = proceeds - proceeds_closed;
        }
        proceeds_closed - cost_closed
    } else {
        lot.shares -= shares;
        lot.cost_chf += proceeds;
        Decimal::ZERO
    }
}

fn apply_unpriced(lot: &mut Lot, kind: TransactionKind, shares: Decimal) {
    lot.incomplete = true;
    match kind {
        TransactionKind::Buy => lot.shares += shares,
        TransactionKind::Sell => lot.shares -= shares,
        _ => {}
    }
    if lot.shares.is_zero() {
        lot.cost_chf = Decimal::ZERO;
    }
}

fn is_split(raw: &str) -> bool {
    raw.to_ascii_lowercase().contains("split")
}

fn is_distribution(raw: &str) -> bool {
    let label = raw.to_ascii_lowercase();
    label.contains("distribution") || label.contains("dividend")
}

fn unrealized(market: Decimal, invested: Decimal) -> Decimal {
    market - invested
}

fn return_pct(pnl: Decimal, invested: Decimal) -> Decimal {
    if invested.is_zero() {
        return Decimal::ZERO;
    }
    let ratio = pnl.checked_div(invested.abs()).unwrap_or(Decimal::ZERO);
    (ratio * Decimal::from(100)).round_dp(4)
}

fn window_start(today: NaiveDate, range: DepotRange, first: NaiveDate) -> NaiveDate {
    let start = match range {
        DepotRange::Max => first,
        DepotRange::YearToDate => NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap_or(first),
        DepotRange::OneMonth => sub_months(today, 1),
        DepotRange::ThreeMonths => sub_months(today, 3),
        DepotRange::SixMonths => sub_months(today, 6),
        DepotRange::OneYear => sub_months(today, 12),
    };
    if start < first {
        first
    } else {
        start
    }
}

fn sub_months(date: NaiveDate, months: u32) -> NaiveDate {
    date.checked_sub_months(Months::new(months)).unwrap_or(date)
}

fn downsample(points: Vec<DepotHistoryPoint>, max_points: usize) -> Vec<DepotHistoryPoint> {
    if points.len() <= max_points || max_points < 2 {
        return points;
    }
    let last = points.len() - 1;
    let mut indexes = Vec::new();
    for slot in 0..max_points - 1 {
        let index = slot * last / (max_points - 1);
        if indexes.last().copied() != Some(index) {
            indexes.push(index);
        }
    }
    if indexes.last().copied() != Some(last) {
        indexes.push(last);
    }
    indexes
        .into_iter()
        .map(|index| points[index].clone())
        .collect()
}

fn summary_from_point(point: &DepotHistoryPoint) -> DepotHistorySummary {
    DepotHistorySummary {
        market_value_chf: point.market_value_chf,
        invested_capital_chf: point.invested_capital_chf,
        unrealized_pnl_chf: point.unrealized_pnl_chf,
        return_pct: point.return_pct,
        realized_gain_chf: Decimal::ZERO,
        dividends_chf: Decimal::ZERO,
    }
}

impl Default for DepotHistorySummary {
    fn default() -> Self {
        Self {
            market_value_chf: Decimal::ZERO,
            invested_capital_chf: Decimal::ZERO,
            unrealized_pnl_chf: Decimal::ZERO,
            return_pct: Decimal::ZERO,
            realized_gain_chf: Decimal::ZERO,
            dividends_chf: Decimal::ZERO,
        }
    }
}

fn broker_accounts(conn: &Connection) -> Result<Vec<DepotAccountOption>> {
    let mut stmt = conn.prepare(
        "SELECT id, label, display_name, category, owner_id,
                COALESCE(
                    (SELECT institutions.name FROM institutions WHERE institutions.id = accounts.institution_id),
                    institution
                )
         FROM accounts
         WHERE kind = ?1
         ORDER BY id",
    )?;
    let rows = stmt.query_map(params![BROKER_ACCOUNT_KIND], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<i64>>(4)?,
            row.get::<_, Option<String>>(5)?,
        ))
    })?;
    let mut accounts = Vec::new();
    for row in rows {
        let (id, label, display_name, category, owner_id, institution) = row?;
        let name = display_name
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| label.clone());
        accounts.push(DepotAccountOption {
            id,
            key: label,
            name,
            category: category.unwrap_or_else(|| CATEGORY_FREE_ASSETS.to_string()),
            owner_id,
            institution: institution.filter(|value| !value.trim().is_empty()),
        });
    }
    Ok(accounts)
}

fn load_trades(conn: &Connection) -> Result<Vec<StoredTrade>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.account_id, t.trade_date, t.kind, t.currency, t.price, t.shares, t.amount,
                t.isin, t.value, t.value_currency, t.security_name, t.raw_type
         FROM transactions t
         JOIN accounts a ON a.id = t.account_id
         WHERE a.kind = ?1
         ORDER BY t.trade_date, t.id",
    )?;
    let rows = stmt.query_map(params![BROKER_ACCOUNT_KIND], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, Option<String>>(8)?,
            row.get::<_, String>(9)?,
            row.get::<_, String>(10)?,
            row.get::<_, String>(11)?,
            row.get::<_, String>(12)?,
        ))
    })?;
    let mut trades = Vec::new();
    for row in rows {
        let (
            id,
            account_id,
            trade_date,
            kind,
            currency,
            price,
            shares,
            amount,
            isin,
            value,
            value_currency,
            security_name,
            raw_type,
        ) = row?;
        let Some(kind) = TransactionKind::from_stored(&kind) else {
            continue;
        };
        trades.push(StoredTrade {
            id,
            account_id,
            trade_date: parse_date(&trade_date)?,
            kind,
            currency,
            price: parse_decimal(&price)?,
            shares: shares.map(|value| parse_decimal(&value)).transpose()?,
            amount: parse_decimal(&amount)?,
            isin: isin
                .map(|value| normalize_isin(&value))
                .transpose()
                .ok()
                .flatten(),
            value: parse_decimal(&value)?,
            value_currency,
            security_name,
            raw_type,
        });
    }
    Ok(trades)
}

struct LivePrice {
    as_of: NaiveDate,
    price: Decimal,
    currency: String,
    source: String,
    fetched_at: String,
}

fn live_prices(conn: &Connection, today: NaiveDate) -> Result<BTreeMap<String, LivePrice>> {
    let mut chosen: BTreeMap<String, LivePrice> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT isin, as_of_date, price, currency, source, fetched_at FROM market_prices",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;
    for row in rows {
        let (isin, as_of, price, currency, source, fetched_at) = row?;
        let Ok(as_of) = parse_date(&as_of) else {
            continue;
        };
        if as_of > today {
            continue;
        }
        let Ok(price) = parse_decimal(&price) else {
            continue;
        };
        let candidate = LivePrice {
            as_of,
            price,
            currency,
            source,
            fetched_at,
        };
        match chosen.get(&isin) {
            Some(current) if !prefer_live(current, &candidate) => {}
            _ => {
                chosen.insert(isin, candidate);
            }
        }
    }
    let mut stmt = conn.prepare("SELECT isin, price_chf, as_of, source FROM security_prices")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    for row in rows {
        let (isin, price, _as_of, _source) = row?;
        if chosen.contains_key(&isin) {
            continue;
        }
        let Ok(price) = parse_decimal(&price) else {
            continue;
        };
        chosen.insert(
            isin,
            LivePrice {
                as_of: today,
                price,
                currency: "CHF".to_string(),
                source: "security_prices".to_string(),
                fetched_at: String::new(),
            },
        );
    }
    let aliases = alias_map(conn)?;
    let mut out: BTreeMap<String, LivePrice> = BTreeMap::new();
    for (isin, price) in chosen {
        if normalize_isin(&isin).is_err() {
            continue;
        }
        let canonical = resolve_isin(&isin, &aliases).unwrap_or(isin);
        match out.get(&canonical) {
            Some(current) if !prefer_live(current, &price) => {}
            _ => {
                out.insert(canonical, price);
            }
        }
    }
    Ok(out)
}

fn prefer_live(current: &LivePrice, candidate: &LivePrice) -> bool {
    let current_manual = current.source == MANUAL_SOURCE;
    let candidate_manual = candidate.source == MANUAL_SOURCE;
    if candidate_manual != current_manual {
        return candidate_manual;
    }
    if candidate.as_of != current.as_of {
        return candidate.as_of > current.as_of;
    }
    candidate.fetched_at > current.fetched_at
}

fn live_fx_to_chf(conn: &Connection, today: NaiveDate) -> Result<BTreeMap<String, Decimal>> {
    let mut direct: BTreeMap<String, (NaiveDate, Decimal, bool)> = BTreeMap::new();
    let mut inverse: BTreeMap<String, (NaiveDate, Decimal, bool)> = BTreeMap::new();
    let mut stmt = conn
        .prepare("SELECT base_currency, quote_currency, as_of_date, rate, source FROM fx_rates")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    for row in rows {
        let (base, quote, as_of, rate, source) = row?;
        let Ok(as_of) = parse_date(&as_of) else {
            continue;
        };
        if as_of > today {
            continue;
        }
        let Ok(rate) = parse_decimal(&rate) else {
            continue;
        };
        if rate <= Decimal::ZERO {
            continue;
        }
        let manual = source == MANUAL_SOURCE;
        if quote == "CHF" {
            store_fx(&mut direct, base, as_of, rate, manual);
        } else if base == "CHF" {
            store_fx(&mut inverse, quote, as_of, rate, manual);
        }
    }
    let mut out = BTreeMap::new();
    for (currency, (_, rate, _)) in direct {
        out.insert(currency, rate);
    }
    for (currency, (_, rate, _)) in inverse {
        if out.contains_key(&currency) {
            continue;
        }
        if let Some(inverted) = Decimal::ONE.checked_div(rate) {
            out.insert(currency, inverted);
        }
    }
    Ok(out)
}

fn store_fx(
    book: &mut BTreeMap<String, (NaiveDate, Decimal, bool)>,
    currency: String,
    as_of: NaiveDate,
    rate: Decimal,
    manual: bool,
) {
    match book.get(&currency) {
        Some((current_date, _, current_manual)) => {
            let replace =
                (manual && !current_manual) || (manual == *current_manual && as_of > *current_date);
            if replace {
                book.insert(currency, (as_of, rate, manual));
            }
        }
        None => {
            book.insert(currency, (as_of, rate, manual));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{create_account, AccountInput};
    use crate::family::list_family_members;
    use crate::historical_market::{
        upsert_historical_fx, upsert_historical_price, HistoricalFxPoint, HistoricalPricePoint,
    };
    use crate::isin_alias::upsert_isin_alias;
    use crate::storage::open_in_memory;
    use std::str::FromStr;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    struct Book {
        conn: Connection,
    }

    impl Book {
        fn open() -> Self {
            Self {
                conn: open_in_memory().unwrap(),
            }
        }

        fn person(&self, name: &str) -> i64 {
            list_family_members(&self.conn)
                .unwrap()
                .into_iter()
                .find(|member| member.name == name)
                .unwrap()
                .id
        }

        fn depot(&self, name: &str, category: &str, owner_name: &str) -> i64 {
            let owner = self.person(owner_name);
            let account = create_account(
                &self.conn,
                AccountInput {
                    name: name.to_string(),
                    kind: "broker".to_string(),
                    category: Some(category.to_string()),
                    owner_id: Some(owner),
                    institution: None,
                },
            )
            .unwrap();
            self.conn
                .query_row(
                    "SELECT id FROM accounts WHERE label = ?1",
                    params![account.label],
                    |row| row.get(0),
                )
                .unwrap()
        }

        fn security(&self, isin: &str, name: &str) {
            self.conn
                .execute(
                    "INSERT INTO securities (isin, name, as_of) VALUES (?1, ?2, '2024-01-01')",
                    params![isin, name],
                )
                .unwrap();
        }

        fn trade(&self, account_id: i64, id_hint: &str, tx: Trade) {
            self.conn
                .execute(
                    "INSERT INTO transactions (
                        account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                        isin, value, value_currency, security_name, raw_type, imported_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?3)",
                    params![
                        account_id,
                        id_hint,
                        tx.date.to_string(),
                        tx.kind,
                        tx.currency,
                        tx.price,
                        tx.shares,
                        tx.amount,
                        tx.isin,
                        tx.value,
                        tx.value_currency,
                        tx.name,
                        tx.raw_type,
                    ],
                )
                .unwrap();
        }

        fn close_price(&self, isin: &str, day: NaiveDate, price: &str, currency: &str) {
            upsert_historical_price(
                &self.conn,
                &HistoricalPricePoint {
                    isin: isin.to_string(),
                    price_date: day,
                    price: dec(price),
                    currency: currency.to_string(),
                    source: "yahoo".to_string(),
                },
            )
            .unwrap();
        }

        fn fx(&self, currency: &str, day: NaiveDate, rate: &str) {
            upsert_historical_fx(
                &self.conn,
                &HistoricalFxPoint {
                    base_currency: currency.to_string(),
                    quote_currency: "CHF".to_string(),
                    rate_date: day,
                    rate: dec(rate),
                    source: "frankfurter".to_string(),
                },
            )
            .unwrap();
        }

        fn live_price(&self, isin: &str, day: NaiveDate, price: &str, currency: &str) {
            self.live_price_from(isin, day, price, currency, "yahoo", "2024-06-10T00:00:00Z");
        }

        fn live_fx(&self, currency: &str, day: NaiveDate, rate: &str) {
            self.conn
                .execute(
                    "INSERT INTO fx_rates (
                        base_currency, quote_currency, as_of_date, rate, source, fetched_at
                     ) VALUES (?1, 'CHF', ?2, ?3, 'frankfurter', '2024-06-10T00:00:00Z')",
                    params![currency, day.to_string(), rate],
                )
                .unwrap();
        }

        fn live_price_from(
            &self,
            isin: &str,
            day: NaiveDate,
            price: &str,
            currency: &str,
            source: &str,
            fetched_at: &str,
        ) {
            self.conn
                .execute(
                    "INSERT INTO market_prices (isin, as_of_date, price, currency, source, fetched_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![isin, day.to_string(), price, currency, source, fetched_at],
                )
                .unwrap();
        }

        fn history(&self, filter: DepotHistoryFilter, today: NaiveDate) -> DepotHistory {
            list_depot_history_on(&self.conn, &filter, today).unwrap()
        }
    }

    struct Trade {
        date: NaiveDate,
        kind: &'static str,
        currency: &'static str,
        price: &'static str,
        shares: Option<&'static str>,
        amount: &'static str,
        isin: &'static str,
        value: &'static str,
        value_currency: &'static str,
        name: &'static str,
        raw_type: &'static str,
    }

    fn buy(day: NaiveDate, shares: &'static str, value: &'static str) -> Trade {
        Trade {
            date: day,
            kind: "Buy",
            currency: "CHF",
            price: "100",
            shares: Some(shares),
            amount: value,
            isin: "IE00SYNTH001",
            value,
            value_currency: "CHF",
            name: "Synthetic Equity",
            raw_type: "Buy",
        }
    }

    fn filter_all(range: DepotRange) -> DepotHistoryFilter {
        DepotHistoryFilter {
            owner_id: None,
            category: None,
            account_id: None,
            account_key: None,
            range,
        }
    }

    fn point_on(history: &DepotHistory, day: NaiveDate) -> &DepotHistoryPoint {
        history
            .points
            .iter()
            .find(|point| point.date == day)
            .unwrap()
    }

    #[test]
    fn partial_sell_reduces_average_cost_and_keeps_proceeds_out_of_basis() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(depot, "b1", buy(date(2024, 6, 3), "10", "1000"));
        book.trade(
            depot,
            "s1",
            Trade {
                date: date(2024, 6, 5),
                kind: "Sell",
                currency: "CHF",
                price: "200",
                shares: Some("4"),
                amount: "800",
                isin: "IE00SYNTH001",
                value: "-800",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Sell",
            },
        );
        book.close_price("IE00SYNTH001", date(2024, 6, 5), "110", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 5));
        let point = point_on(&history, date(2024, 6, 5));
        assert_eq!(point.invested_capital_chf, dec("600"));
        assert_eq!(point.market_value_chf, dec("660"));
        assert_eq!(point.unrealized_pnl_chf, dec("60"));
    }

    #[test]
    fn isin_alias_keeps_one_continuous_holding() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        book.security("IE00SYNTH002", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(depot, "old", buy(date(2024, 6, 3), "10", "1000"));
        upsert_isin_alias(&book.conn, "IE00SYNTH001", "IE00SYNTH002", None).unwrap();
        book.trade(
            depot,
            "new",
            Trade {
                date: date(2024, 6, 4),
                kind: "Buy",
                currency: "CHF",
                price: "100",
                shares: Some("5"),
                amount: "500",
                isin: "IE00SYNTH002",
                value: "500",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        book.close_price("IE00SYNTH002", date(2024, 6, 3), "100", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 4));
        assert_eq!(
            point_on(&history, date(2024, 6, 3)).market_value_chf,
            dec("1000")
        );
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("1500")
        );
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).invested_capital_chf,
            dec("1500")
        );
        assert_ne!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("2500")
        );
        assert_ne!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("500")
        );
    }

    #[test]
    fn foreign_currency_cost_and_price_convert_with_historical_fx() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "eur",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "EUR",
                price: "100",
                shares: Some("10"),
                amount: "1000",
                isin: "IE00SYNTH001",
                value: "1000",
                value_currency: "EUR",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        book.fx("EUR", date(2024, 6, 3), "0.90");
        book.close_price("IE00SYNTH001", date(2024, 6, 3), "110", "EUR");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 3));
        let point = point_on(&history, date(2024, 6, 3));
        assert_eq!(point.invested_capital_chf, dec("900"));
        assert_eq!(point.market_value_chf, dec("990"));
        assert_eq!(point.unrealized_pnl_chf, dec("90"));
    }

    #[test]
    fn weekend_forward_fills_price_and_fx_from_friday() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "usd",
            Trade {
                date: date(2024, 6, 7),
                kind: "Buy",
                currency: "USD",
                price: "10",
                shares: Some("2"),
                amount: "20",
                isin: "IE00SYNTH001",
                value: "20",
                value_currency: "USD",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        book.fx("USD", date(2024, 6, 7), "0.90");
        book.close_price("IE00SYNTH001", date(2024, 6, 7), "12", "USD");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 9));
        let sunday = point_on(&history, date(2024, 6, 9));
        assert_eq!(sunday.market_value_chf, dec("21.6"));
        assert_eq!(sunday.invested_capital_chf, dec("18.0"));
    }

    #[test]
    fn missing_history_runs_from_the_purchase_price_to_the_live_quote() {
        let book = Book::open();
        book.security("IE00PENSION1", "Synthetic Pension");
        let depot = book.depot("Pension Depot", "pillar3a", "Person A");
        book.trade(
            depot,
            "pension",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "80",
                shares: Some("10"),
                amount: "800",
                isin: "IE00PENSION1",
                value: "800",
                value_currency: "CHF",
                name: "Synthetic Pension",
                raw_type: "Buy",
            },
        );
        book.live_price("IE00PENSION1", date(2024, 6, 10), "90", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(
            point_on(&history, date(2024, 6, 3)).market_value_chf,
            dec("800")
        );
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("814.2857143")
        );
        assert_eq!(history.points.last().unwrap().market_value_chf, dec("900"));
        assert_eq!(history.coverage.fallback_count, 1);
        assert_eq!(history.coverage.market_series_count, 0);
        assert_eq!(history.coverage.fallback_positions[0].isin, "IE00PENSION1");
        assert!(!history
            .points
            .iter()
            .any(|point| point.market_value_chf.is_zero()));
    }

    #[test]
    fn fallback_live_quote_does_not_jump_on_its_as_of_date() {
        let book = Book::open();
        book.security("IE00PENSION1", "Synthetic Pension");
        let depot = book.depot("Pension Depot", "pillar3a", "Person A");
        book.trade(
            depot,
            "pension",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "80",
                shares: Some("10"),
                amount: "800",
                isin: "IE00PENSION1",
                value: "800",
                value_currency: "CHF",
                name: "Synthetic Pension",
                raw_type: "Buy",
            },
        );
        book.live_price("IE00PENSION1", date(2024, 6, 7), "90", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        // A live quote without a daily series ends the line today, so its as-of
        // date does not create a one-day jump in period performance.
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("814.2857143")
        );
        assert_eq!(
            point_on(&history, date(2024, 6, 7)).market_value_chf,
            dec("857.1428571")
        );
        assert_eq!(history.points.last().unwrap().market_value_chf, dec("900"));
        assert_eq!(history.coverage.fallback_count, 1);
        assert_eq!(history.coverage.market_series_count, 0);
        assert_eq!(
            history.coverage.fallback_positions[0].name,
            "Synthetic Pension"
        );
    }

    #[test]
    fn historical_closes_under_a_predecessor_isin_value_the_canonical_lot() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        book.security("IE00SYNTH002", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "new",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "100",
                shares: Some("10"),
                amount: "1000",
                isin: "IE00SYNTH002",
                value: "1000",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        upsert_isin_alias(&book.conn, "IE00SYNTH001", "IE00SYNTH002", None).unwrap();
        book.close_price("IE00SYNTH001", date(2024, 6, 3), "110", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 3));
        let point = point_on(&history, date(2024, 6, 3));
        assert_eq!(point.market_value_chf, dec("1100"));
        assert_eq!(point.invested_capital_chf, dec("1000"));
    }

    #[test]
    fn aliased_live_price_does_not_overwrite_a_newer_or_manual_quote() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        book.security("IE00SYNTH002", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "buy",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "100",
                shares: Some("10"),
                amount: "1000",
                isin: "IE00SYNTH001",
                value: "1000",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        upsert_isin_alias(&book.conn, "IE00SYNTH002", "IE00SYNTH001", None).unwrap();
        book.live_price_from(
            "IE00SYNTH001",
            date(2024, 6, 10),
            "120",
            "CHF",
            "manual",
            "2024-06-10T00:00:00Z",
        );
        book.live_price_from(
            "IE00SYNTH002",
            date(2024, 6, 3),
            "80",
            "CHF",
            "yahoo",
            "2024-06-11T00:00:00Z",
        );
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(history.points.last().unwrap().market_value_chf, dec("1200"));
    }

    #[test]
    fn a_sell_without_a_prior_buy_does_not_create_negative_market_value() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "orphan-sell",
            Trade {
                date: date(2024, 6, 3),
                kind: "Sell",
                currency: "CHF",
                price: "100",
                shares: Some("10"),
                amount: "1000",
                isin: "IE00SYNTH001",
                value: "-1000",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Sell",
            },
        );
        book.close_price("IE00SYNTH001", date(2024, 6, 3), "110", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 3));
        let point = point_on(&history, date(2024, 6, 3));
        assert_eq!(point.invested_capital_chf, dec("1000"));
        assert_eq!(point.market_value_chf, dec("1000"));
        assert_eq!(point.unrealized_pnl_chf, Decimal::ZERO);
        assert!(!point.market_value_chf.is_sign_negative());
    }

    #[test]
    fn split_keeps_market_value_and_transfer_preserves_cost() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let source = book.depot("Sample Depot", "free_assets", "Person A");
        let target = book.depot("Second Depot", "free_assets", "Person A");
        book.trade(source, "buy", buy(date(2024, 6, 3), "10", "1000"));
        book.trade(
            source,
            "split",
            Trade {
                date: date(2024, 6, 4),
                kind: "Buy",
                currency: "CHF",
                price: "0",
                shares: Some("2"),
                amount: "0",
                isin: "IE00SYNTH001",
                value: "0",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Split",
            },
        );
        book.trade(
            source,
            "out",
            Trade {
                date: date(2024, 6, 5),
                kind: "Sell",
                currency: "CHF",
                price: "50",
                shares: Some("8"),
                amount: "0",
                isin: "IE00SYNTH001",
                value: "0",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Transfer",
            },
        );
        book.trade(
            target,
            "in",
            Trade {
                date: date(2024, 6, 5),
                kind: "Buy",
                currency: "CHF",
                price: "50",
                shares: Some("8"),
                amount: "400",
                isin: "IE00SYNTH001",
                value: "400",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Transfer",
            },
        );
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 5));
        let after_split = point_on(&history, date(2024, 6, 4));
        assert_eq!(after_split.invested_capital_chf, dec("1000"));
        assert_eq!(after_split.market_value_chf, dec("1000"));
        let after_transfer = point_on(&history, date(2024, 6, 5));
        assert_eq!(after_transfer.invested_capital_chf, dec("1000"));
        assert_eq!(after_transfer.market_value_chf, dec("1000"));
    }

    #[test]
    fn filters_owner_pillar_and_account_and_keeps_the_exact_last_point() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        book.security("IE00PENSION1", "Synthetic Pension");
        let free = book.depot("Sample Depot", "free_assets", "Person A");
        let pension = book.depot("Pension Depot", "pillar3a", "Person B");
        book.trade(free, "free", buy(date(2024, 1, 2), "1", "100"));
        book.trade(
            pension,
            "pension",
            Trade {
                date: date(2024, 1, 2),
                kind: "Buy",
                currency: "CHF",
                price: "50",
                shares: Some("1"),
                amount: "50",
                isin: "IE00PENSION1",
                value: "50",
                value_currency: "CHF",
                name: "Synthetic Pension",
                raw_type: "Buy",
            },
        );
        book.close_price("IE00SYNTH001", date(2024, 1, 2), "100", "CHF");
        book.close_price("IE00PENSION1", date(2024, 1, 2), "50", "CHF");
        let today = date(2024, 6, 10);
        book.live_price("IE00SYNTH001", today, "130", "CHF");
        book.live_price("IE00PENSION1", today, "50", "CHF");
        let owner = book.person("Person A");
        let person = book.history(
            DepotHistoryFilter {
                owner_id: Some(owner),
                category: None,
                account_id: None,
                account_key: None,
                range: DepotRange::Max,
            },
            today,
        );
        assert_eq!(person.points.last().unwrap().market_value_chf, dec("130"));
        assert!(person
            .accounts
            .iter()
            .all(|account| account.owner_id == Some(owner)));
        let pillar = book.history(
            DepotHistoryFilter {
                owner_id: None,
                category: Some("pillar3a".to_string()),
                account_id: None,
                account_key: None,
                range: DepotRange::OneMonth,
            },
            today,
        );
        assert_eq!(pillar.points.last().unwrap().market_value_chf, dec("50"));
        let one = book.history(
            DepotHistoryFilter {
                owner_id: None,
                category: None,
                account_id: Some(free),
                account_key: None,
                range: DepotRange::OneYear,
            },
            today,
        );
        assert_eq!(one.points.last().unwrap().market_value_chf, dec("130"));
        assert_eq!(one.points.last().unwrap().date, today);
        assert_ne!(
            point_on(&one, date(2024, 1, 2)).market_value_chf,
            dec("130")
        );
    }

    #[test]
    fn household_filter_aggregates_every_members_depot() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        book.security("IE00PENSION1", "Synthetic Pension");
        let free = book.depot("Sample Depot", "free_assets", "Person A");
        let pension = book.depot("Pension Depot", "pillar3a", "Person B");
        book.trade(free, "free", buy(date(2024, 1, 2), "1", "100"));
        book.trade(
            pension,
            "pension",
            Trade {
                date: date(2024, 1, 2),
                kind: "Buy",
                currency: "CHF",
                price: "50",
                shares: Some("1"),
                amount: "50",
                isin: "IE00PENSION1",
                value: "50",
                value_currency: "CHF",
                name: "Synthetic Pension",
                raw_type: "Buy",
            },
        );
        book.close_price("IE00SYNTH001", date(2024, 1, 2), "100", "CHF");
        book.close_price("IE00PENSION1", date(2024, 1, 2), "50", "CHF");
        let today = date(2024, 6, 10);
        book.live_price("IE00SYNTH001", today, "130", "CHF");
        book.live_price("IE00PENSION1", today, "70", "CHF");
        let household = book.history(filter_all(DepotRange::Max), today);
        assert_eq!(household.accounts.len(), 2);
        assert_eq!(
            household.points.last().unwrap().market_value_chf,
            dec("200")
        );
        let person_a = book.person("Person A");
        let scoped = book.history(
            DepotHistoryFilter {
                owner_id: Some(person_a),
                category: None,
                account_id: None,
                account_key: None,
                range: DepotRange::Max,
            },
            today,
        );
        assert_eq!(scoped.accounts.len(), 1);
        assert_eq!(scoped.points.last().unwrap().market_value_chf, dec("130"));
    }

    #[test]
    fn long_ranges_downsample_without_moving_the_latest_value() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        let first = date(2022, 1, 3);
        book.trade(depot, "seed", buy(first, "10", "1000"));
        book.close_price("IE00SYNTH001", first, "100", "CHF");
        let today = date(2024, 6, 10);
        book.live_price("IE00SYNTH001", today, "140", "CHF");
        let history = book.history(filter_all(DepotRange::Max), today);
        assert!(history.points.len() <= 260);
        assert!(history.points.len() > 2);
        let last = history.points.last().unwrap();
        assert_eq!(last.date, today);
        assert_eq!(last.market_value_chf, dec("1400"));
        assert_eq!(last.invested_capital_chf, dec("1000"));
    }

    #[test]
    fn cash_fx_and_dividends_do_not_change_the_security_book() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(depot, "buy", buy(date(2024, 6, 3), "2", "200"));
        book.trade(
            depot,
            "div",
            Trade {
                date: date(2024, 6, 4),
                kind: "Dividend",
                currency: "CHF",
                price: "0",
                shares: None,
                amount: "5",
                isin: "IE00SYNTH001",
                value: "5",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Dividend",
            },
        );
        book.trade(
            depot,
            "fx",
            Trade {
                date: date(2024, 6, 4),
                kind: "Fx",
                currency: "EUR",
                price: "1",
                shares: Some("10"),
                amount: "10",
                isin: "IE00SYNTH001",
                value: "9",
                value_currency: "CHF",
                name: "Cash",
                raw_type: "Fx",
            },
        );
        book.close_price("IE00SYNTH001", date(2024, 6, 3), "100", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 4));
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).invested_capital_chf,
            dec("200")
        );
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("200")
        );
        assert_eq!(history.summary.dividends_chf, dec("5"));
        assert_eq!(history.summary.realized_gain_chf, Decimal::ZERO);
    }

    #[test]
    fn no_broker_transactions_returns_an_empty_series() {
        let book = Book::open();
        let history = book.history(filter_all(DepotRange::OneYear), date(2024, 6, 10));
        assert!(history.points.is_empty());
        assert_eq!(history.summary.market_value_chf, Decimal::ZERO);
        assert!(!history.coverage.historical_fetched);
    }

    #[test]
    fn chf_value_is_used_when_the_trade_currency_is_foreign() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "mixed",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "USD",
                price: "50",
                shares: Some("10"),
                amount: "500",
                isin: "IE00SYNTH001",
                value: "450",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        book.fx("USD", date(2024, 6, 3), "0.80");
        book.close_price("IE00SYNTH001", date(2024, 6, 3), "50", "USD");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 3));
        let point = point_on(&history, date(2024, 6, 3));
        assert_eq!(point.invested_capital_chf, dec("450"));
        assert_eq!(point.market_value_chf, dec("400"));
    }

    #[test]
    fn history_that_starts_today_does_not_cliff_from_the_transaction_price() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(depot, "buy", buy(date(2024, 6, 3), "10", "1000"));
        book.close_price("IE00SYNTH001", date(2024, 6, 10), "120", "CHF");
        book.live_price("IE00SYNTH001", date(2024, 6, 10), "120", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(
            point_on(&history, date(2024, 6, 9)).market_value_chf,
            dec("1171.4285714")
        );
        assert_eq!(history.points.last().unwrap().market_value_chf, dec("1200"));
        assert_ne!(
            point_on(&history, date(2024, 6, 9)).market_value_chf,
            dec("1000")
        );
    }

    #[test]
    fn stale_historical_fx_is_not_replaced_by_live_fx_on_the_last_day() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "usd",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "USD",
                price: "10",
                shares: Some("10"),
                amount: "100",
                isin: "IE00SYNTH001",
                value: "100",
                value_currency: "USD",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        book.fx("USD", date(2024, 6, 7), "0.90");
        book.close_price("IE00SYNTH001", date(2024, 6, 3), "10", "USD");
        book.live_fx("USD", date(2024, 6, 10), "0.95");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        let previous = point_on(&history, date(2024, 6, 9));
        let last = history.points.last().unwrap();
        assert_eq!(previous.market_value_chf, dec("90"));
        assert_eq!(last.market_value_chf, dec("90"));
        assert_eq!(previous.invested_capital_chf, dec("90"));
        assert_eq!(last.invested_capital_chf, dec("90"));
    }

    #[test]
    fn missing_historical_fx_uses_live_fx_instead_of_a_one_to_one_rate() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "usd",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "USD",
                price: "10",
                shares: Some("10"),
                amount: "100",
                isin: "IE00SYNTH001",
                value: "100",
                value_currency: "USD",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        book.close_price("IE00SYNTH001", date(2024, 6, 3), "12", "USD");
        book.live_fx("USD", date(2024, 6, 10), "0.90");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("108")
        );
        assert_eq!(history.points.last().unwrap().market_value_chf, dec("108"));
        assert_ne!(history.points.last().unwrap().market_value_chf, dec("120"));
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).invested_capital_chf,
            dec("90")
        );
    }

    #[test]
    fn fallback_quote_dated_today_does_not_step_on_the_last_day() {
        let book = Book::open();
        book.security("IE00PENSION1", "Synthetic Pension");
        let depot = book.depot("Pension Depot", "pillar3a", "Person A");
        book.trade(
            depot,
            "pension",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "80",
                shares: Some("10"),
                amount: "800",
                isin: "IE00PENSION1",
                value: "800",
                value_currency: "CHF",
                name: "Synthetic Pension",
                raw_type: "Buy",
            },
        );
        book.live_price_from(
            "IE00PENSION1",
            date(2024, 6, 10),
            "90",
            "CHF",
            "fuw",
            "2024-06-10T08:15:00Z",
        );
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(
            point_on(&history, date(2024, 6, 9)).market_value_chf,
            dec("885.7142857")
        );
        assert_eq!(history.points.last().unwrap().market_value_chf, dec("900"));
        assert_eq!(history.coverage.fallback_count, 1);
        assert_eq!(history.coverage.fallback_positions[0].isin, "IE00PENSION1");
    }

    #[test]
    fn frozen_cached_series_is_ignored_without_a_one_day_jump() {
        let book = Book::open();
        book.security("XX0000000001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "frozen",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "50",
                shares: Some("10"),
                amount: "500",
                isin: "XX0000000001",
                value: "500",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        for day in 3..=10 {
            book.close_price("XX0000000001", date(2024, 6, day), "50", "CHF");
        }
        book.live_price("XX0000000001", date(2024, 6, 10), "62", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("517.1428571")
        );
        assert_eq!(
            point_on(&history, date(2024, 6, 9)).market_value_chf,
            dec("602.8571429")
        );
        assert_eq!(history.points.last().unwrap().market_value_chf, dec("620"));
        assert_eq!(history.coverage.fallback_count, 1);
        assert_eq!(history.coverage.market_series_count, 0);
        assert_eq!(history.coverage.fallback_positions[0].isin, "XX0000000001");
        assert_ne!(
            point_on(&history, date(2024, 6, 9)).market_value_chf,
            dec("500")
        );
    }

    #[test]
    fn closes_that_ended_a_while_ago_run_to_the_live_quote() {
        let book = Book::open();
        book.security("XX0000000001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "buy",
            Trade {
                isin: "XX0000000001",
                ..buy(date(2024, 6, 3), "10", "780")
            },
        );
        for (day, close) in (3..=9).zip(["78", "80", "81", "80.2", "79.9", "80.3", "80"]) {
            book.close_price("XX0000000001", date(2024, 6, day), close, "CHF");
        }
        book.live_price("XX0000000001", date(2024, 6, 29), "100", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 29));
        let value = |day| point_on(&history, date(2024, 6, day)).market_value_chf;
        assert_eq!(value(5), dec("810"));
        assert_eq!(value(9), dec("800"));
        assert_eq!(value(19), dec("900"));
        assert_eq!(value(28), dec("990"));
        assert_eq!(value(29), dec("1000"));
    }

    #[test]
    fn trades_after_the_last_close_are_points_of_the_line() {
        let book = Book::open();
        book.security("XX0000000001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        let bought = |day, price| Trade {
            isin: "XX0000000001",
            price,
            ..buy(day, "10", "1000")
        };
        book.trade(depot, "first", bought(date(2024, 6, 3), "100"));
        for (day, close) in (3..=7).zip(["100", "101", "99", "101", "100"]) {
            book.close_price("XX0000000001", date(2024, 6, day), close, "CHF");
        }
        book.trade(depot, "second", bought(date(2024, 6, 17), "50"));
        book.live_price("XX0000000001", date(2024, 6, 27), "120", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 27));
        let value = |day| point_on(&history, date(2024, 6, day)).market_value_chf;
        assert_eq!(value(12), dec("750"));
        assert_eq!(value(17), dec("1000"));
        assert_eq!(value(22), dec("1700"));
    }

    #[test]
    fn healthy_euro_history_converts_to_chf_with_daily_fx() {
        let book = Book::open();
        book.security("XX0000000001", "Synthetic Equity");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "euro-history",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "50",
                shares: Some("10"),
                amount: "500",
                isin: "XX0000000001",
                value: "500",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Buy",
            },
        );
        book.fx("EUR", date(2024, 6, 3), "0.95");
        book.close_price("XX0000000001", date(2024, 6, 3), "54.10", "EUR");
        book.close_price("XX0000000001", date(2024, 6, 10), "55.80", "EUR");
        book.live_price("XX0000000001", date(2024, 6, 10), "62", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("513.95")
        );
        assert_eq!(history.points.last().unwrap().market_value_chf, dec("620"));
        assert_eq!(history.coverage.fallback_count, 0);
        assert_eq!(history.coverage.market_series_count, 1);
    }

    #[test]
    fn low_volatility_series_without_live_divergence_stays_on_the_chart() {
        let book = Book::open();
        book.security("XX0000000002", "Synthetic Bond");
        let depot = book.depot("Sample Depot", "free_assets", "Person A");
        book.trade(
            depot,
            "bond",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "100",
                shares: Some("10"),
                amount: "1000",
                isin: "XX0000000002",
                value: "1000",
                value_currency: "CHF",
                name: "Synthetic Bond",
                raw_type: "Buy",
            },
        );
        book.close_price("XX0000000002", date(2024, 6, 3), "100.00", "CHF");
        book.close_price("XX0000000002", date(2024, 6, 4), "100.01", "CHF");
        book.close_price("XX0000000002", date(2024, 6, 5), "100.00", "CHF");
        book.close_price("XX0000000002", date(2024, 6, 6), "100.02", "CHF");
        book.close_price("XX0000000002", date(2024, 6, 7), "100.01", "CHF");
        book.close_price("XX0000000002", date(2024, 6, 10), "100.02", "CHF");
        book.live_price("XX0000000002", date(2024, 6, 10), "100.03", "CHF");
        let history = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(
            point_on(&history, date(2024, 6, 4)).market_value_chf,
            dec("1000.1")
        );
        assert_eq!(
            history.points.last().unwrap().market_value_chf,
            dec("1000.3")
        );
        assert_eq!(history.coverage.fallback_count, 0);
        assert_eq!(history.coverage.market_series_count, 1);
    }

    #[test]
    fn realized_gains_and_foreign_dividends_follow_the_active_scope() {
        let book = Book::open();
        book.security("IE00SYNTH001", "Synthetic Equity");
        book.security("IE00PENSION1", "Synthetic Pension");
        let free = book.depot("Sample Depot", "free_assets", "Person A");
        let pension = book.depot("Pension Depot", "pillar3a", "Person B");
        book.trade(free, "buy", buy(date(2024, 6, 3), "10", "1000"));
        book.trade(
            free,
            "sell",
            Trade {
                date: date(2024, 6, 5),
                kind: "Sell",
                currency: "CHF",
                price: "200",
                shares: Some("4"),
                amount: "800",
                isin: "IE00SYNTH001",
                value: "-800",
                value_currency: "CHF",
                name: "Synthetic Equity",
                raw_type: "Sell",
            },
        );
        book.trade(
            free,
            "div",
            Trade {
                date: date(2024, 6, 6),
                kind: "Dividend",
                currency: "USD",
                price: "0",
                shares: None,
                amount: "10",
                isin: "IE00SYNTH001",
                value: "10",
                value_currency: "USD",
                name: "Synthetic Equity",
                raw_type: "Dividend",
            },
        );
        book.trade(
            pension,
            "pension-buy",
            Trade {
                date: date(2024, 6, 3),
                kind: "Buy",
                currency: "CHF",
                price: "50",
                shares: Some("2"),
                amount: "100",
                isin: "IE00PENSION1",
                value: "100",
                value_currency: "CHF",
                name: "Synthetic Pension",
                raw_type: "Buy",
            },
        );
        book.trade(
            pension,
            "pension-div",
            Trade {
                date: date(2024, 6, 6),
                kind: "Dividend",
                currency: "CHF",
                price: "0",
                shares: None,
                amount: "4",
                isin: "IE00PENSION1",
                value: "4",
                value_currency: "CHF",
                name: "Synthetic Pension",
                raw_type: "Distribution",
            },
        );
        book.fx("USD", date(2024, 6, 6), "0.90");
        book.close_price("IE00SYNTH001", date(2024, 6, 3), "100", "CHF");
        book.close_price("IE00PENSION1", date(2024, 6, 3), "50", "CHF");
        let household = book.history(filter_all(DepotRange::Max), date(2024, 6, 10));
        assert_eq!(household.summary.realized_gain_chf, dec("400"));
        assert_eq!(household.summary.dividends_chf, dec("13"));
        let owner = book.person("Person A");
        let scoped = book.history(
            DepotHistoryFilter {
                owner_id: Some(owner),
                category: None,
                account_id: None,
                account_key: None,
                range: DepotRange::Max,
            },
            date(2024, 6, 10),
        );
        assert_eq!(scoped.summary.realized_gain_chf, dec("400"));
        assert_eq!(scoped.summary.dividends_chf, dec("9"));
        let pillar = book.history(
            DepotHistoryFilter {
                owner_id: None,
                category: Some("pillar3a".to_string()),
                account_id: None,
                account_key: None,
                range: DepotRange::OneMonth,
            },
            date(2024, 6, 10),
        );
        assert_eq!(pillar.summary.realized_gain_chf, Decimal::ZERO);
        assert_eq!(pillar.summary.dividends_chf, dec("4"));
    }
}
