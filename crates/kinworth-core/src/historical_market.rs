//! Local cache of historical daily security closes and FX rates into CHF.
//!
//! Reads come from SQLite. A refresh pulls free, no-key series: Yahoo Finance
//! daily closes for a resolved listing, and Frankfurter rates into CHF.
//! Weekends and holidays are not stored. Callers forward-fill the last prior
//! trading day when they value a calendar date.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use std::time::Duration;

use chrono::{Days, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;
use serde_json::Value;

use crate::currency::{major_unit, normalize_currency, normalize_isin};
use crate::db_util::{parse_date, parse_decimal, text_column, timestamp};
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::fund_price::DEFAULT_MAX_QUOTE_AGE_DAYS;
use crate::http::{get_ok, polite_pause, MarketHttp};
use crate::isin_alias::{alias_map, aliased_from_isins, resolve_isin};
use crate::listing_choice::{
    agrees, continues, has_ended, is_better, is_dead, is_doubtful, materially_apart,
    reaches_back_to, DatedClose, ListingHistory,
};
use crate::listings::{get_listing, listing_is_override};
use crate::pricing::{upsert_market_price, PriceQuote};
use crate::yahoo::{
    chart_bars, parse_chart_live_quote, parse_chart_misprints, rank_history_search_quotes,
    resolve_listing_from_yahoo_search, search_isin, yahoo_daily_history_url, yahoo_symbol,
    YAHOO_REQUEST_DELAY, YAHOO_SOURCE,
};

/// Relative gap versus the live quote that counts as a material divergence.
pub(crate) const MATERIAL_LIVE_DIVERGENCE: Decimal = Decimal::from_parts(3, 0, 0, false, 2);
/// Relative range inside the recent tail that still counts as a flat series.
const FLAT_TAIL_RANGE: Decimal = Decimal::from_parts(1, 0, 0, false, 3);
/// Valid closes inspected when looking for a frozen tail.
pub(crate) const FLAT_TAIL_LEN: usize = 5;
/// Calendar days after the last valid close before the series is treated as stale.
pub(crate) const STALE_CLOSE_DAYS: i64 = 5;
/// Other listings of a security that one refresh asks at most.
const MAX_OTHER_LISTINGS: usize = 5;

/// Frankfurter host for historical daily rates. No API key is required.
pub const FRANKFURTER_SERIES_ROOT: &str = "https://api.frankfurter.app";

/// Source stored on Frankfurter rows.
pub const FRANKFURTER_SOURCE: &str = "frankfurter";

/// A world fund that keeps its dividends. Its closes stand for the world index.
pub const WORLD_INDEX_ISIN: &str = "IE00B4L5Y983";
/// Its listing in Amsterdam, which reaches back to 2009.
const WORLD_INDEX_SYMBOL: &str = "IWDA.AS";
/// Other Yahoo listings of the same fund, tried when the primary listing fails
/// or returns no closes. EUR listings come first so a CHF ledger usually needs
/// only the euro rate.
const WORLD_INDEX_FALLBACKS: &[&str] = &["EUNL.DE", "SWDA.SW", "IWDA.L"];

const FETCHED_AT_KEY: &str = "historical_quotes_fetched_at";
const INCREMENTAL_OVERLAP_DAYS: u64 = 7;

const HISTORICAL_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS historical_security_prices (
    isin TEXT NOT NULL,
    price_date TEXT NOT NULL,
    price TEXT NOT NULL,
    currency TEXT NOT NULL,
    source TEXT NOT NULL,
    fetched_at TEXT NOT NULL,
    PRIMARY KEY (isin, price_date)
);

CREATE TABLE IF NOT EXISTS historical_fx_rates (
    base_currency TEXT NOT NULL,
    quote_currency TEXT NOT NULL,
    rate_date TEXT NOT NULL,
    rate TEXT NOT NULL,
    source TEXT NOT NULL,
    fetched_at TEXT NOT NULL,
    PRIMARY KEY (base_currency, quote_currency, rate_date)
);

CREATE TABLE IF NOT EXISTS historical_security_series (
    isin TEXT PRIMARY KEY,
    symbol TEXT NOT NULL,
    currency TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS historical_coverage (
    series TEXT PRIMARY KEY,
    requested_from TEXT NOT NULL
);
";

/// A cached series that starts this close to the first needed day covers it.
/// Weekends and holidays leave the first few days without a quote.
pub(crate) const START_TOLERANCE_DAYS: i64 = 10;

/// One cached daily close.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalPricePoint {
    pub isin: String,
    pub price_date: NaiveDate,
    pub price: Decimal,
    pub currency: String,
    pub source: String,
}

/// One cached daily FX rate. `rate` is quote-currency units per 1 base unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalFxPoint {
    pub base_currency: String,
    pub quote_currency: String,
    pub rate_date: NaiveDate,
    pub rate: Decimal,
    pub source: String,
}

/// One close parsed from a Yahoo chart payload, before it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedClose {
    pub date: NaiveDate,
    pub price: Decimal,
    pub currency: String,
}

/// How many rows a historical refresh wrote. Provider misses are counted, not fatal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HistoricalRefreshReport {
    pub prices_stored: u64,
    pub fx_stored: u64,
    pub securities_fetched: u64,
    pub securities_failed: u64,
    pub currencies_fetched: u64,
    pub currencies_failed: u64,
}

/// Create the historical cache tables. Existing rows are left in place.
///
/// Schema 16 added daily closes and FX rates. Schema 18 records which Yahoo
/// listing supplied each stored security series so incremental refreshes stay
/// on that listing. Schema 22 records how far back each series was requested.
pub fn ensure_historical_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(HISTORICAL_SCHEMA)?;
    Ok(())
}

/// Latest `price_date` on or before `day`. The input must be sorted by date.
pub fn latest_on_or_before<T>(
    points: &[(NaiveDate, T)],
    day: NaiveDate,
) -> Option<(NaiveDate, &T)> {
    let index = points.partition_point(|(date, _)| *date <= day);
    if index == 0 {
        None
    } else {
        let (date, value) = &points[index - 1];
        Some((*date, value))
    }
}

/// Insert or replace one daily close. The primary key is `(isin, price_date)`.
pub fn upsert_historical_price(conn: &Connection, point: &HistoricalPricePoint) -> Result<()> {
    let isin = normalize_isin(&point.isin)?;
    let currency = normalize_currency(&point.currency)?;
    if point.price <= Decimal::ZERO {
        return Err(Error::InvalidPrice);
    }
    conn.execute(
        "INSERT INTO historical_security_prices (
            isin, price_date, price, currency, source, fetched_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(isin, price_date) DO UPDATE SET
            price = excluded.price,
            currency = excluded.currency,
            source = excluded.source,
            fetched_at = excluded.fetched_at",
        params![
            isin,
            point.price_date.to_string(),
            canonical_decimal(point.price),
            currency,
            point.source,
            timestamp(),
        ],
    )?;
    Ok(())
}

/// Insert or replace one daily FX rate into the quote currency.
pub fn upsert_historical_fx(conn: &Connection, point: &HistoricalFxPoint) -> Result<()> {
    let base = normalize_currency(&point.base_currency)?;
    let quote = normalize_currency(&point.quote_currency)?;
    if point.rate <= Decimal::ZERO {
        return Err(Error::InvalidFxRate);
    }
    conn.execute(
        "INSERT INTO historical_fx_rates (
            base_currency, quote_currency, rate_date, rate, source, fetched_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(base_currency, quote_currency, rate_date) DO UPDATE SET
            rate = excluded.rate,
            source = excluded.source,
            fetched_at = excluded.fetched_at",
        params![
            base,
            quote,
            point.rate_date.to_string(),
            canonical_decimal(point.rate),
            point.source,
            timestamp(),
        ],
    )?;
    Ok(())
}

/// Every cached FX rate, ordered by pair then date.
pub fn list_historical_fx(conn: &Connection) -> Result<Vec<HistoricalFxPoint>> {
    let mut stmt = conn.prepare(
        "SELECT base_currency, quote_currency, rate_date, rate, source
         FROM historical_fx_rates
         ORDER BY base_currency, quote_currency, rate_date",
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
    let mut points = Vec::new();
    for row in rows {
        let (base_currency, quote_currency, rate_date, rate, source) = row?;
        points.push(HistoricalFxPoint {
            base_currency,
            quote_currency,
            rate_date: parse_date(&rate_date)?,
            rate: parse_decimal(&rate)?,
            source,
        });
    }
    Ok(points)
}

/// True once a refresh has been stored, or any historical row exists.
pub fn historical_quotes_fetched(conn: &Connection) -> Result<bool> {
    if historical_fetch_stamp(conn)?.is_some() {
        return Ok(true);
    }
    let prices: i64 = conn.query_row(
        "SELECT COUNT(*) FROM historical_security_prices",
        [],
        |row| row.get(0),
    )?;
    if prices > 0 {
        return Ok(true);
    }
    let rates: i64 = conn.query_row("SELECT COUNT(*) FROM historical_fx_rates", [], |row| {
        row.get(0)
    })?;
    Ok(rates > 0)
}

/// Record that a historical refresh finished, even when a provider had no series.
pub fn mark_historical_fetched(conn: &Connection) -> Result<()> {
    let now = timestamp();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![FETCHED_AT_KEY, now],
    )?;
    Ok(())
}

fn historical_fetch_stamp(conn: &Connection) -> Result<Option<String>> {
    let value = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![FETCHED_AT_KEY],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(value)
}

/// Parse every daily close in a Yahoo `v8/finance/chart` payload.
///
/// Null and non-positive closes are skipped. London pence (`GBp` / `GBX`) are
/// converted to pounds. An empty series is success: some funds have no Yahoo history.
pub fn parse_yahoo_daily_closes(body: &str) -> Result<Vec<ParsedClose>> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: YAHOO_SOURCE,
        message: err.to_string(),
    })?;
    let result = match value.pointer("/chart/result/0") {
        Some(result) => result,
        None => return Ok(Vec::new()),
    };
    let quoted_in = result
        .pointer("/meta/currency")
        .and_then(Value::as_str)
        .unwrap_or("");
    chart_bars(result)
        .closes
        .into_iter()
        .map(|(date, price)| {
            let (price, currency) = major_unit(price, quoted_in)?;
            Ok(ParsedClose {
                date,
                price,
                currency,
            })
        })
        .collect()
}

/// Parse a Frankfurter time-series payload of daily rates into CHF.
///
/// Each `rates` entry is either `{"CHF": "0.95"}` or a bare number when the
/// response has a single quote. Dates with no rate are omitted so callers can
/// forward-fill them.
pub fn parse_frankfurter_series(body: &str) -> Result<Vec<HistoricalFxPoint>> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: FRANKFURTER_SOURCE,
        message: err.to_string(),
    })?;
    let base = value
        .get("base")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let base_currency = normalize_currency(&base)?;
    let rates = value
        .get("rates")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Provider {
            provider: FRANKFURTER_SOURCE,
            message: "missing rates".to_string(),
        })?;
    let mut points = Vec::new();
    for (date_text, rate_value) in rates {
        let rate_date = NaiveDate::parse_from_str(date_text, "%Y-%m-%d")
            .map_err(|_| Error::InvalidDate(date_text.clone()))?;
        let rate = match rate_value {
            Value::Object(currencies) => {
                let quote = currencies
                    .get("CHF")
                    .or_else(|| currencies.values().next())
                    .ok_or_else(|| Error::Provider {
                        provider: FRANKFURTER_SOURCE,
                        message: format!("no CHF rate on {date_text}"),
                    })?;
                json_decimal(quote)?
            }
            other => json_decimal(other)?,
        };
        if rate <= Decimal::ZERO {
            continue;
        }
        points.push(HistoricalFxPoint {
            base_currency: base_currency.clone(),
            quote_currency: "CHF".to_string(),
            rate_date,
            rate,
            source: FRANKFURTER_SOURCE.to_string(),
        });
    }
    points.sort_by_key(|point| point.rate_date);
    Ok(points)
}

/// Frankfurter URL for daily `currency` to CHF rates from `start` through `end`.
pub fn frankfurter_series_url(start: NaiveDate, end: NaiveDate, currency: &str) -> String {
    format!("{FRANKFURTER_SERIES_ROOT}/{start}..{end}?from={currency}&to=CHF")
}

/// True when a daily series is empty, or frozen against a live quote.
///
/// A quiet money-market or bond series stays usable when the live quote still
/// matches the last close. A flat tail is rejected only when the live quote
/// has moved materially away from it.
pub fn historical_series_is_unusable<F>(
    series: &[DatedClose],
    live_price: Option<Decimal>,
    live_currency: Option<&str>,
    today: NaiveDate,
    mut to_chf: F,
) -> bool
where
    F: FnMut(&str, NaiveDate) -> Option<Decimal>,
{
    if series.is_empty() {
        return true;
    }
    let Some(live_price) = live_price.filter(|price| *price > Decimal::ZERO) else {
        return false;
    };
    let Some(live_currency) = live_currency.map(str::trim).filter(|code| !code.is_empty()) else {
        return false;
    };
    let Some((last_date, last_price, last_currency)) = series.last() else {
        return true;
    };
    let Some(last_chf) = price_in_chf(*last_price, last_currency, *last_date, &mut to_chf) else {
        return false;
    };
    let Some(live_chf) = price_in_chf(live_price, live_currency, today, &mut to_chf) else {
        return false;
    };
    if last_chf <= Decimal::ZERO {
        return true;
    }
    let Some(divergence) = relative_gap(live_chf, last_chf) else {
        return false;
    };
    if divergence < MATERIAL_LIVE_DIVERGENCE {
        return false;
    }
    tail_is_flat(series)
}

fn price_in_chf<F>(
    price: Decimal,
    currency: &str,
    day: NaiveDate,
    to_chf: &mut F,
) -> Option<Decimal>
where
    F: FnMut(&str, NaiveDate) -> Option<Decimal>,
{
    if currency.eq_ignore_ascii_case("CHF") {
        return Some(price);
    }
    let rate = to_chf(currency, day)?;
    price.checked_mul(rate)
}

pub(crate) fn relative_gap(left: Decimal, right: Decimal) -> Option<Decimal> {
    if right <= Decimal::ZERO {
        return None;
    }
    left.checked_sub(right)
        .map(|gap| gap.abs())
        .and_then(|gap| gap.checked_div(right))
}

fn tail_is_flat(series: &[DatedClose]) -> bool {
    if series.len() < FLAT_TAIL_LEN {
        return false;
    }
    let tail = &series[series.len() - FLAT_TAIL_LEN..];
    let first = tail[0].1;
    if first <= Decimal::ZERO {
        return false;
    }
    tail.iter().all(|(_, price, _)| {
        relative_gap(*price, first)
            .map(|gap| gap <= FLAT_TAIL_RANGE)
            .unwrap_or(false)
    })
}

/// Refresh historical closes and CHF rates for every broker security transaction.
///
/// Network failures are counted and skipped. Every series is fetched as a whole
/// once, and compared with other Yahoo listings when it is doubtful. After that
/// it is fetched from its latest stored date, with a short overlap. The settings
/// stamp is written only when at least one series succeeded.
pub fn refresh_historical_market(
    conn: &Connection,
    http: &impl MarketHttp,
) -> Result<HistoricalRefreshReport> {
    ensure_historical_tables(conn)?;
    let today = crate::settings::snapshot_today(conn)?;
    let aliases = alias_map(conn)?;
    let retired = aliased_from_isins(conn)?;
    let trades = broker_security_trades(conn)?;
    let mut isins = BTreeSet::new();
    let mut currencies = BTreeSet::new();
    let mut isin_starts: BTreeMap<String, NaiveDate> = BTreeMap::new();
    let mut currency_starts: BTreeMap<String, NaiveDate> = BTreeMap::new();
    let mut start = today;
    for trade in &trades {
        if trade.trade_date < start {
            start = trade.trade_date;
        }
        if let Some(isin) = trade.isin.as_deref() {
            remember_start(&mut isin_starts, isin, trade.trade_date);
            isins.insert(isin.to_string());
            if let Ok(canonical) = resolve_isin(isin, &aliases) {
                remember_start(&mut isin_starts, &canonical, trade.trade_date);
                isins.insert(canonical);
            }
        }
        if trade.currency != "CHF" {
            remember_start(&mut currency_starts, &trade.currency, trade.trade_date);
            currencies.insert(trade.currency.clone());
        }
        if trade.value_currency != "CHF" {
            remember_start(
                &mut currency_starts,
                &trade.value_currency,
                trade.trade_date,
            );
            currencies.insert(trade.value_currency.clone());
        }
    }
    for (currency, since) in crate::cash::foreign_cash_starts(conn)? {
        remember_start(&mut currency_starts, &currency, since);
        currencies.insert(currency);
    }
    let index_only = !trades.is_empty() && isins.insert(WORLD_INDEX_ISIN.to_string());
    if !trades.is_empty() {
        // A few days before the first trade, so a period that starts on a
        // weekend or holiday still has a close on or before its first day.
        remember_start(&mut isin_starts, WORLD_INDEX_ISIN, world_index_start(start));
    }
    let mut report = HistoricalRefreshReport::default();
    let mut first_yahoo = true;
    for isin in &isins {
        if !first_yahoo {
            pause_between_requests();
        }
        first_yahoo = false;
        let series_start = isin_starts.get(isin).copied().unwrap_or(start);
        let cached = historical_closes(conn, isin)?;
        let coverage_key = format!("isin:{isin}");
        let checked_key = format!("checked:{isin}");
        let checked = was_checked(conn, &checked_key)?;
        let full_fetch = series_has_mixed_currencies(&cached)
            || !checked
            || !reaches_back(
                conn,
                &coverage_key,
                series_start,
                cached.first().map(|(date, _, _)| *date),
            )?;
        let latest = if full_fetch {
            None
        } else {
            cached.last().map(|(date, _, _)| *date)
        };
        let fetch_start = incremental_start(series_start, latest, today);
        let span = FetchSpan {
            // Closes from before the first purchase are kept.
            series_start: cached
                .first()
                .map_or(series_start, |first| first.0.min(series_start)),
            fetch_start,
            end: today,
        };
        let fetched = if isin == WORLD_INDEX_ISIN {
            fetch_world_index_history(conn, http, span, full_fetch, checked)
        } else {
            fetch_security_history(conn, http, isin, span, full_fetch, checked)
        };
        match fetched {
            Ok((stored, complete)) => {
                if complete {
                    remember_coverage(conn, &coverage_key, series_start)?;
                    remember_coverage(conn, &checked_key, series_start)?;
                }
                if !retired.contains(isin) {
                    replace_outdated_live_quote(conn, isin)?;
                }
                // The index is not part of the ledger.
                if !(index_only && isin == WORLD_INDEX_ISIN) {
                    report.securities_fetched += 1;
                    report.prices_stored += stored;
                }
            }
            Err(err) if index_only && isin == WORLD_INDEX_ISIN => {
                tracing::warn!("could not fetch world index history: {err}");
            }
            Err(err) => {
                if isin == WORLD_INDEX_ISIN {
                    tracing::warn!("could not fetch world index history: {err}");
                }
                report.securities_failed += 1;
            }
        }
    }
    let quoted: Vec<(String, String)> = conn
        .prepare(
            "SELECT DISTINCT isin, currency FROM historical_security_prices
             WHERE currency <> 'CHF'",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (isin, currency) in quoted {
        if isins.contains(&isin) {
            remember_start(&mut currency_starts, &currency, start);
            currencies.insert(currency);
        }
    }
    // The world index is quoted in a foreign currency even when every depot
    // holding is in francs. Its rate series has to cover the same window.
    if let Some((_, _, currency)) = historical_closes(conn, WORLD_INDEX_ISIN)?.last() {
        if currency != "CHF" {
            remember_start(&mut currency_starts, currency, world_index_start(start));
            currencies.insert(currency.clone());
        }
    }
    for currency in &currencies {
        pause_between_requests();
        let series_start = currency_starts.get(currency).copied().unwrap_or(start);
        let coverage_key = format!("fx:{currency}");
        let cached = historical_fx_bounds(conn, currency)?;
        let latest = if reaches_back(
            conn,
            &coverage_key,
            series_start,
            cached.map(|(first, _)| first),
        )? {
            cached.map(|(_, last)| last)
        } else {
            None
        };
        let fetch_start = incremental_start(series_start, latest, today);
        match fetch_fx_history(conn, http, currency, fetch_start, today) {
            Ok(stored) => {
                remember_coverage(conn, &coverage_key, series_start)?;
                report.currencies_fetched += 1;
                report.fx_stored += stored;
            }
            Err(_) => report.currencies_failed += 1,
        }
    }
    if report.securities_fetched > 0 || report.currencies_fetched > 0 {
        mark_historical_fetched(conn)?;
    }
    Ok(report)
}

/// Store the last close as the live quote when that quote is outdated.
///
/// The quote comes from the primary listing. It gives way to the closes of
/// another listing that was preferred to it, and to closes that are much newer.
/// A price entered by hand still wins. A close in a currency without a live
/// rate is left out, because the position would lose its value.
fn replace_outdated_live_quote(conn: &Connection, isin: &str) -> Result<()> {
    let Some((as_of, _, _)) = latest_stored_live_quote(conn, isin)? else {
        return Ok(());
    };
    let primary =
        get_listing(conn, isin)?.map(|listing| yahoo_symbol(&listing.symbol, &listing.exchange));
    let chosen = history_series(conn, isin)?
        .zip(primary)
        .is_some_and(|((symbol, _), primary)| !same_symbol(&symbol, &primary));
    let closes = historical_closes(conn, isin)?;
    let newer = |date: NaiveDate| {
        (chosen && date >= as_of) || (date - as_of).num_days() > DEFAULT_MAX_QUOTE_AGE_DAYS
    };
    let Some((date, price, currency)) = closes.last().filter(|(date, _, _)| newer(*date)) else {
        return Ok(());
    };
    let convertible = currency == "CHF"
        || conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM fx_rates WHERE base_currency = ?1)",
            params![currency],
            |row| row.get(0),
        )?;
    if convertible {
        let quote = PriceQuote::new(isin, *date, *price, currency, YAHOO_SOURCE, Utc::now())?;
        upsert_market_price(conn, &quote)?;
    }
    Ok(())
}

fn remember_start(starts: &mut BTreeMap<String, NaiveDate>, key: &str, date: NaiveDate) {
    starts
        .entry(key.to_string())
        .and_modify(|current| {
            if date < *current {
                *current = date;
            }
        })
        .or_insert(date);
}

fn incremental_start(
    series_start: NaiveDate,
    latest: Option<NaiveDate>,
    today: NaiveDate,
) -> NaiveDate {
    let start = match latest {
        Some(latest) => latest
            .checked_sub_days(Days::new(INCREMENTAL_OVERLAP_DAYS))
            .unwrap_or(series_start)
            .max(series_start),
        None => series_start,
    };
    if start > today {
        today
    } else {
        start
    }
}

/// First and last cached rate date of one currency.
fn historical_fx_bounds(
    conn: &Connection,
    currency: &str,
) -> Result<Option<(NaiveDate, NaiveDate)>> {
    let (first, last): (Option<String>, Option<String>) = conn.query_row(
        "SELECT MIN(rate_date), MAX(rate_date) FROM historical_fx_rates
         WHERE base_currency = ?1 AND quote_currency = 'CHF'",
        params![currency],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    match (first, last) {
        (Some(first), Some(last)) => Ok(Some((parse_date(&first)?, parse_date(&last)?))),
        _ => Ok(None),
    }
}

/// True when the cache already answers for `start`.
///
/// Importing older transactions moves the needed start back. An incremental
/// refresh alone would never fetch the days before the first cached one. A
/// provider can also have no data that far back, so a start that was already
/// requested is not requested again.
fn reaches_back(
    conn: &Connection,
    series: &str,
    start: NaiveDate,
    first_cached: Option<NaiveDate>,
) -> Result<bool> {
    let Some(first_cached) = first_cached else {
        return Ok(false);
    };
    if (first_cached - start).num_days() <= START_TOLERANCE_DAYS {
        return Ok(true);
    }
    let requested: Option<String> = conn
        .query_row(
            "SELECT requested_from FROM historical_coverage WHERE series = ?1",
            params![series],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match requested {
        Some(text) => parse_date(&text)? <= start,
        None => false,
    })
}

/// Forget the daily closes in pounds, once, for ledgers before schema 23.
///
/// Earlier builds divided every pound close by 100, also those that Yahoo
/// quotes in pounds and not in pence. The stored rows do not show which is
/// which, so the next refresh fetches these series again.
pub(crate) fn forget_pound_history(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM historical_coverage WHERE series IN (
             SELECT 'isin:' || isin FROM historical_security_prices WHERE currency = 'GBP'
         );
         DELETE FROM historical_security_prices WHERE currency = 'GBP';",
    )?;
    Ok(())
}

/// True when the series was fetched as a whole and compared with the other
/// listings once. Series from before that check can hold misprints.
fn was_checked(conn: &Connection, key: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM historical_coverage WHERE series = ?1)",
        params![key],
        |row| row.get(0),
    )?)
}

fn remember_coverage(conn: &Connection, series: &str, start: NaiveDate) -> Result<()> {
    conn.execute(
        "INSERT INTO historical_coverage (series, requested_from) VALUES (?1, ?2)
         ON CONFLICT(series) DO UPDATE SET
            requested_from = MIN(requested_from, excluded.requested_from)",
        params![series, start.to_string()],
    )?;
    Ok(())
}

/// First day the world index is requested, a little before the first trade.
fn world_index_start(depot_start: NaiveDate) -> NaiveDate {
    depot_start
        .checked_sub_days(Days::new(START_TOLERANCE_DAYS as u64))
        .unwrap_or(depot_start)
}

/// True when a ledger with depot trades still lacks world index closes, or the
/// CHF rates of the listing currency, for the depot history window.
///
/// An upgraded ledger can already hold historical depot prices from before the
/// world index was fetched. Scheduled refreshes use this to backfill it.
pub fn world_index_history_incomplete(conn: &Connection) -> Result<bool> {
    ensure_historical_tables(conn)?;
    let trades = broker_security_trades(conn)?;
    if trades.is_empty() {
        return Ok(false);
    }
    let Some(start) = trades.iter().map(|trade| trade.trade_date).min() else {
        return Ok(false);
    };
    let index_start = world_index_start(start);
    let closes = historical_closes(conn, WORLD_INDEX_ISIN)?;
    let Some((first, _, currency)) = closes.first() else {
        return Ok(true);
    };
    let coverage_key = format!("isin:{WORLD_INDEX_ISIN}");
    let checked_key = format!("checked:{WORLD_INDEX_ISIN}");
    if !was_checked(conn, &checked_key)?
        || !reaches_back(conn, &coverage_key, index_start, Some(*first))?
    {
        return Ok(true);
    }
    if currency != "CHF" {
        let fx_key = format!("fx:{currency}");
        let fx = historical_fx_bounds(conn, currency)?;
        if !reaches_back(conn, &fx_key, index_start, fx.map(|(first, _)| first))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// First day of a whole series and of its missing end, and the last day.
struct FetchSpan {
    series_start: NaiveDate,
    fetch_start: NaiveDate,
    end: NaiveDate,
}

/// Fetch the world index, trying other listings of the same fund when needed.
///
/// Returns the number of closes and whether the whole series was fetched.
fn fetch_world_index_history(
    conn: &Connection,
    http: &impl MarketHttp,
    span: FetchSpan,
    full_fetch: bool,
    checked: bool,
) -> Result<(u64, bool)> {
    let listing = get_listing(conn, WORLD_INDEX_ISIN)?;
    let series = history_series(conn, WORLD_INDEX_ISIN)?;
    let request = HistoryRequest {
        isin: WORLD_INDEX_ISIN,
        primary_symbol: listing.as_ref().map_or_else(
            || WORLD_INDEX_SYMBOL.to_string(),
            |listing| yahoo_symbol(&listing.symbol, &listing.exchange),
        ),
        // A ticker set by hand since the last fetch replaces the stored one.
        set_by_hand: listing.as_ref().zip(series.as_ref()).is_some_and(
            |(listing, (_, stored_at))| {
                listing_is_override(listing) && listing.updated_at > *stored_at
            },
        ),
        stored_symbol: series.map(|(symbol, _)| symbol),
        checked,
        start: span.series_start,
        end: span.end,
    };
    let updated = if full_fetch || request.set_by_hand {
        None
    } else {
        continue_history(conn, http, &request, span.fetch_start)?
    };
    match updated {
        Some((stored, false)) => Ok((stored, false)),
        // A flat or divergent series is compared with the other listings.
        Some((stored, true)) => {
            let chosen =
                choose_world_index_listing(conn, http, &request).map_or(0, |(stored, _)| stored);
            Ok((chosen.max(stored), false))
        }
        None => choose_world_index_listing(conn, http, &request),
    }
}

/// Fetch the whole world index series and keep the most complete credible listing.
///
/// Other listings of the same fund are tried when the current one fails, returns
/// no closes, stops short of the needed start, or looks doubtful. A shorter
/// answer never replaces a fuller stored series, unless the ticker was set by hand.
fn choose_world_index_listing(
    conn: &Connection,
    http: &impl MarketHttp,
    request: &HistoryRequest<'_>,
) -> Result<(u64, bool)> {
    let cached = historical_closes(conn, request.isin)?;
    let symbols = world_index_symbols(conn, request)?;
    let mut last_error = None;
    let mut chosen: Option<(String, ListingHistory)> = None;
    for (index, symbol) in symbols.iter().enumerate() {
        if index > 0 {
            pause_between_requests();
        }
        match fetch_symbol_history(http, symbol, request.start, request.end) {
            Ok(history) if history.closes.is_empty() => {
                tracing::warn!("world index listing {symbol} returned no closes");
            }
            Ok(history) => {
                let doubtful = is_doubtful(
                    &history.closes,
                    history.live.as_ref(),
                    request.end,
                    request.checked && !same_symbol(symbol, &request.primary_symbol),
                );
                let whole = reaches_back_to(&history.closes, Some(request.start));
                let better = chosen.as_ref().is_none_or(|(_, current)| {
                    world_index_candidate_is_better(current, &history, request.start, request.end)
                });
                if better {
                    chosen = Some((symbol.clone(), history));
                }
                if whole
                    && !doubtful
                    && chosen
                        .as_ref()
                        .is_some_and(|(kept, _)| same_symbol(kept, symbol))
                {
                    break;
                }
            }
            Err(err) => {
                tracing::warn!("world index listing {symbol} failed: {err}");
                last_error = Some(err);
            }
        }
    }
    let Some((symbol, history)) = chosen else {
        return Err(last_error.unwrap_or_else(|| Error::Provider {
            provider: YAHOO_SOURCE,
            message: "world index listings returned no closes".to_string(),
        }));
    };
    if !request.set_by_hand && world_index_would_shorten(&cached, &history.closes) {
        tracing::warn!(
            "world index listing {symbol} is shorter than the stored series, keeping the stored closes"
        );
        return Ok((0, false));
    }
    let stored_symbol = request.stored_symbol.as_deref();
    let same_listing = stored_symbol.is_some_and(|stored| same_symbol(stored, &symbol));
    let one_currency = cached.iter().all(|(_, _, currency)| {
        history
            .closes
            .first()
            .is_some_and(|(_, _, fetched)| currency.eq_ignore_ascii_case(fetched))
    });
    let range = (request.start, request.end);
    let replace = cached.is_empty()
        || request.set_by_hand
        || !same_listing
        || series_has_mixed_currencies(&cached)
        || !one_currency;
    let stored = if replace
        && (cached.is_empty()
            || request.set_by_hand
            || !world_index_would_shorten(&cached, &history.closes))
    {
        store_closes(conn, request.isin, &symbol, &history.closes, range, true)?
    } else if !cached.is_empty() && same_listing && one_currency {
        extend_closes(conn, request.isin, &symbol, &history, range)?
    } else {
        0
    };
    let whole = reaches_back_to(&history.closes, Some(request.start));
    Ok((stored, whole || request.set_by_hand))
}

/// True when `candidate` covers more of the needed window than `current`.
fn world_index_candidate_is_better(
    current: &ListingHistory,
    candidate: &ListingHistory,
    start: NaiveDate,
    end: NaiveDate,
) -> bool {
    let current_doubtful = is_doubtful(&current.closes, current.live.as_ref(), end, false);
    let candidate_doubtful = is_doubtful(&candidate.closes, candidate.live.as_ref(), end, false);
    if current_doubtful != candidate_doubtful {
        let oldest = current
            .closes
            .first()
            .map(|(date, _, _)| *date)
            .unwrap_or(start);
        return !candidate_doubtful && reaches_back_to(&candidate.closes, Some(oldest));
    }
    let current_whole = reaches_back_to(&current.closes, Some(start));
    let candidate_whole = reaches_back_to(&candidate.closes, Some(start));
    if candidate_whole != current_whole {
        return candidate_whole;
    }
    match (current.closes.first(), candidate.closes.first()) {
        (Some((current_first, _, _)), Some((candidate_first, _, _)))
            if candidate_first != current_first =>
        {
            candidate_first < current_first
        }
        _ => candidate.closes.len() > current.closes.len(),
    }
}

/// True when storing `candidate` would drop days the cache already has.
fn world_index_would_shorten(cached: &[DatedClose], candidate: &[DatedClose]) -> bool {
    let (Some((cached_first, _, _)), Some((candidate_first, _, _))) =
        (cached.first(), candidate.first())
    else {
        return false;
    };
    if candidate_first > cached_first
        && (*candidate_first - *cached_first).num_days() > START_TOLERANCE_DAYS
    {
        return true;
    }
    let cached_last = cached.last().map(|(date, _, _)| *date);
    let candidate_last = candidate.last().map(|(date, _, _)| *date);
    candidate.len() < cached.len() && candidate_last <= cached_last
}

/// Listings to try for the world index, preferred first.
fn world_index_symbols(conn: &Connection, request: &HistoryRequest<'_>) -> Result<Vec<String>> {
    let mut symbols = Vec::new();
    let mut push = |symbol: String| {
        if !symbol.trim().is_empty()
            && !symbols
                .iter()
                .any(|known: &String| same_symbol(known, &symbol))
        {
            symbols.push(symbol);
        }
    };
    push(request.current_symbol().to_string());
    if let Some(listing) = get_listing(conn, WORLD_INDEX_ISIN)? {
        push(yahoo_symbol(&listing.symbol, &listing.exchange));
    }
    if let Some(symbol) = request.stored_symbol.as_deref() {
        push(symbol.to_string());
    }
    push(WORLD_INDEX_SYMBOL.to_string());
    for symbol in WORLD_INDEX_FALLBACKS {
        push((*symbol).to_string());
    }
    Ok(symbols)
}

/// Bring one series up to date.
///
/// Returns the number of closes and whether the whole series was fetched.
fn fetch_security_history(
    conn: &Connection,
    http: &impl MarketHttp,
    isin: &str,
    span: FetchSpan,
    full_fetch: bool,
    checked: bool,
) -> Result<(u64, bool)> {
    let isin = normalize_isin(isin)?;
    let listing = match get_listing(conn, &isin)? {
        Some(listing) => Some(listing),
        None if isin == WORLD_INDEX_ISIN => None,
        None => Some(resolve_listing_from_yahoo_search(conn, http, &isin)?),
    };
    let series = history_series(conn, &isin)?;
    let request = HistoryRequest {
        isin: &isin,
        primary_symbol: listing.as_ref().map_or_else(
            || WORLD_INDEX_SYMBOL.to_string(),
            |listing| yahoo_symbol(&listing.symbol, &listing.exchange),
        ),
        // A ticker set by hand since the last fetch replaces the stored one.
        set_by_hand: listing.as_ref().zip(series.as_ref()).is_some_and(
            |(listing, (_, stored_at))| {
                listing_is_override(listing) && listing.updated_at > *stored_at
            },
        ),
        stored_symbol: series.map(|(symbol, _)| symbol),
        checked,
        start: span.series_start,
        end: span.end,
    };
    let updated = if full_fetch || request.set_by_hand {
        None
    } else {
        continue_history(conn, http, &request, span.fetch_start)?
    };
    match updated {
        Some((stored, false)) => Ok((stored, false)),
        // The stored series is up to date, also when no other listing answers.
        Some((stored, true)) => {
            let chosen = choose_history(conn, http, &request).map_or(0, |(stored, _)| stored);
            Ok((chosen.max(stored), false))
        }
        None => choose_history(conn, http, &request),
    }
}

struct HistoryRequest<'a> {
    isin: &'a str,
    primary_symbol: String,
    /// Listing that owns the stored series.
    stored_symbol: Option<String>,
    set_by_hand: bool,
    /// The stored series was compared with the other listings before.
    checked: bool,
    start: NaiveDate,
    end: NaiveDate,
}

impl HistoryRequest<'_> {
    /// Listing that owns the series, unless the ticker was changed by hand.
    fn current_symbol(&self) -> &str {
        match &self.stored_symbol {
            Some(symbol) if !self.set_by_hand => symbol,
            _ => &self.primary_symbol,
        }
    }

    /// True when the current listing was preferred to the primary one.
    fn is_chosen(&self) -> bool {
        self.checked && !same_symbol(self.current_symbol(), &self.primary_symbol)
    }
}

fn same_symbol(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

/// Fetch the overlap window from the listing that owns the stored series.
///
/// Returns the number of closes and whether the series is doubtful, or
/// `Ok(None)` when it cannot be continued: no answer, or closes in another
/// currency than before.
fn continue_history(
    conn: &Connection,
    http: &impl MarketHttp,
    request: &HistoryRequest<'_>,
    fetch_start: NaiveDate,
) -> Result<Option<(u64, bool)>> {
    let cached = historical_closes(conn, request.isin)?;
    let Some((first, _, currency)) = cached.first() else {
        return Ok(None);
    };
    let symbol = request.current_symbol();
    let Ok(mut fetched) = fetch_symbol_history(http, symbol, fetch_start, request.end) else {
        return Ok(None);
    };
    if fetched
        .closes
        .iter()
        .any(|close| !close.2.eq_ignore_ascii_case(currency))
    {
        return Ok(None);
    }
    // The first bar has no earlier neighbor that could expose a misprint, and
    // an earlier refresh has already seen it.
    if *first < fetch_start && fetched.closes.len() > 1 {
        fetched.closes.remove(0);
    }
    let range = (fetch_start, request.end);
    let stored = extend_closes(conn, request.isin, symbol, &fetched, range)?;
    let cached = historical_closes(conn, request.isin)?;
    let live = fetched.live.as_ref();
    let doubtful = is_doubtful(&cached, live, request.end, request.is_chosen());
    Ok(Some((stored, doubtful)))
}

/// Fetch the whole series and store the most credible listing.
///
/// The current listing stays unless there is a reason to doubt it and another
/// listing is better. A doubt alone never removes closes: a security can really
/// stand still for a week and then move, or have been delisted.
///
/// Returns the number of closes and whether the listing sent a whole series.
fn choose_history(
    conn: &Connection,
    http: &impl MarketHttp,
    request: &HistoryRequest<'_>,
) -> Result<(u64, bool)> {
    let (isin, end) = (request.isin, request.end);
    let range = (request.start, end);
    let mut cached = historical_closes(conn, isin)?;
    if series_has_mixed_currencies(&cached) {
        cached.clear();
    }
    let symbol = request.current_symbol();
    let from_cache = |live| ListingHistory {
        closes: cached.clone(),
        misprints: Vec::new(),
        live,
    };
    let answer = match fetch_symbol_history(http, symbol, request.start, end) {
        // Out of reach, perhaps only today.
        Err(err) if !has_ended(&cached, end) => return Err(err),
        answer => answer,
    };
    // Without an answer the closes from before stand for the listing.
    let (current, answered) = match answer {
        Ok(history) if history.closes.is_empty() => (from_cache(history.live), Ok(false)),
        Ok(history) => (history, Ok(true)),
        Err(err) => (from_cache(None), Err(err)),
    };
    let first = |series: &[DatedClose]| series.first().map(|(date, _, _)| *date);
    let live = current.live.as_ref();
    let other = if is_doubtful(&current.closes, live, end, request.is_chosen()) {
        let oldest = first(&cached).into_iter().chain(first(&current.closes));
        better_listing(conn, http, request, &current, oldest.min())
    } else {
        longer_primary(conn, http, request, &current)
    };
    if let Some((symbol, other)) = other {
        let stored = store_closes(conn, isin, &symbol, &other.closes, range, true)?;
        return Ok((stored, true));
    }
    if !answered? {
        return Ok((0, false));
    }
    let whole = reaches_back_to(&current.closes, first(&cached));
    let one_currency = cached
        .iter()
        .all(|(_, _, currency)| currency.eq_ignore_ascii_case(&current.closes[0].2));
    let stored = if !cached.is_empty()
        && one_currency
        && (!request.set_by_hand || continues(&cached, &current.closes))
    {
        extend_closes(conn, isin, symbol, &current, range)?
    } else if whole || request.set_by_hand {
        store_closes(conn, isin, symbol, &current.closes, range, true)?
    } else {
        0
    };
    Ok((stored, whole || request.set_by_hand))
}

/// The primary listing, when the preferred one is younger than the purchase
/// and both agree on the last days.
fn longer_primary(
    conn: &Connection,
    http: &impl MarketHttp,
    request: &HistoryRequest<'_>,
    current: &ListingHistory,
) -> Option<(String, ListingHistory)> {
    let symbol = &request.primary_symbol;
    if same_symbol(symbol, request.current_symbol())
        || reaches_back_to(&current.closes, Some(request.start))
    {
        return None;
    }
    pause_between_requests();
    let primary = fetch_symbol_history(http, symbol, request.start, request.end).ok()?;
    let mut rates = ComparisonRates::new(conn, http, request);
    let longer = primary.closes.first()?.0 < current.closes.first()?.0;
    let credible = longer
        && !is_dead(&primary.closes, primary.live.as_ref(), request.end)
        && agrees(&current.closes, &primary, |left, right| {
            rates.apart(left, right)
        });
    credible.then(|| (symbol.clone(), primary))
}

/// First other listing that is more credible than the doubtful current one.
fn better_listing(
    conn: &Connection,
    http: &impl MarketHttp,
    request: &HistoryRequest<'_>,
    current: &ListingHistory,
    oldest: Option<NaiveDate>,
) -> Option<(String, ListingHistory)> {
    let (start, end) = (request.start, request.end);
    let mut rates = ComparisonRates::new(conn, http, request);
    pause_between_requests();
    let mut found = search_isin(http, request.isin).unwrap_or_default();
    if found.is_empty() {
        // Yahoo now and then answers a search with an empty list.
        pause_between_requests();
        found = search_isin(http, request.isin).unwrap_or_default();
    }
    let others = rank_history_search_quotes(&found)
        .into_iter()
        .map(|quote| quote.symbol)
        .filter(|symbol| !same_symbol(symbol, &request.primary_symbol));
    std::iter::once(request.primary_symbol.clone())
        .chain(others)
        .filter(|symbol| !same_symbol(symbol, request.current_symbol()))
        .take(MAX_OTHER_LISTINGS)
        .find_map(|symbol| {
            pause_between_requests();
            let other = fetch_symbol_history(http, &symbol, start, end).ok()?;
            let apart = |left: &DatedClose, right: &DatedClose| rates.apart(left, right);
            is_better(current, &other, oldest, end, apart).then_some((symbol, other))
        })
}

/// Rates into CHF to compare two listings.
///
/// Fetched rates stay in memory. Stored, they would look like the series of a
/// currency that the ledger uses, and no later refresh would continue it.
struct ComparisonRates<'a, H> {
    conn: &'a Connection,
    http: &'a H,
    fetched: BTreeMap<String, Vec<HistoricalFxPoint>>,
    range: (NaiveDate, NaiveDate),
}

impl<'a, H: MarketHttp> ComparisonRates<'a, H> {
    fn new(conn: &'a Connection, http: &'a H, request: &HistoryRequest<'_>) -> Self {
        Self {
            conn,
            http,
            fetched: BTreeMap::new(),
            range: (request.start, request.end),
        }
    }

    /// Whether two prices differ materially. `None` without a rate.
    fn apart(&mut self, left: &DatedClose, right: &DatedClose) -> Option<bool> {
        if left.2.eq_ignore_ascii_case(&right.2) {
            return Some(materially_apart(left.1, right.1));
        }
        Some(materially_apart(self.in_chf(left)?, self.in_chf(right)?))
    }

    fn in_chf(&mut self, (day, price, currency): &DatedClose) -> Option<Decimal> {
        price_in_chf(*price, currency, *day, &mut |currency, day| {
            self.rate(currency, day)
        })
    }

    fn rate(&mut self, currency: &str, day: NaiveDate) -> Option<Decimal> {
        let (conn, http, (start, end)) = (self.conn, self.http, self.range);
        let points = self.fetched.entry(currency.to_string()).or_insert_with(|| {
            pause_between_requests();
            request_fx_history(http, currency, start, end).unwrap_or_default()
        });
        let known = points.partition_point(|point| point.rate_date <= day);
        match points[..known].last() {
            Some(point) => Some(point.rate),
            None => cached_fx_to_chf(conn, currency, day).ok().flatten(),
        }
    }
}

fn fetch_symbol_history(
    http: &impl MarketHttp,
    symbol: &str,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<ListingHistory> {
    let period1 = unix_date(start);
    let period2 = unix_date(end.succ_opt().unwrap_or(end));
    let url = yahoo_daily_history_url(symbol, period1, period2);
    let body = get_ok(http, YAHOO_SOURCE, &url)?;
    Ok(ListingHistory {
        closes: parse_yahoo_daily_closes(&body)?
            .into_iter()
            .map(|close| (close.date, close.price, close.currency))
            .collect(),
        misprints: parse_chart_misprints(&body),
        live: parse_chart_live_quote(&body),
    })
}

/// Add closes to the stored series of the same listing.
///
/// Stored days that the answer lacks are kept, because a provider sometimes
/// sends a shorter chart. Only its misprints are removed. Closes from before a
/// split are kept as well: Yahoo adjusts them later, the transactions are not.
fn extend_closes(
    conn: &Connection,
    isin: &str,
    symbol: &str,
    history: &ListingHistory,
    range: (NaiveDate, NaiveDate),
) -> Result<u64> {
    for day in &history.misprints {
        conn.execute(
            "DELETE FROM historical_security_prices WHERE isin = ?1 AND price_date = ?2",
            params![isin, day.to_string()],
        )?;
    }
    let split: Option<String> = conn.query_row(
        "SELECT MAX(trade_date) FROM transactions
         WHERE isin = ?1 AND LOWER(raw_type) LIKE '%split%'",
        params![isin],
        |row| row.get(0),
    )?;
    let Some(split) = split else {
        return store_closes(conn, isin, symbol, &history.closes, range, false);
    };
    let split = parse_date(&split)?;
    let stored: BTreeSet<NaiveDate> = historical_closes(conn, isin)?
        .into_iter()
        .map(|(date, _, _)| date)
        .collect();
    let closes: Vec<DatedClose> = history
        .closes
        .iter()
        .filter(|(date, _, _)| *date >= split || !stored.contains(date))
        .cloned()
        .collect();
    store_closes(conn, isin, symbol, &closes, range, false)
}

fn store_closes(
    conn: &Connection,
    isin: &str,
    symbol: &str,
    closes: &[DatedClose],
    (start, end): (NaiveDate, NaiveDate),
    replace: bool,
) -> Result<u64> {
    let tx = conn.unchecked_transaction()?;
    if replace {
        delete_historical_prices(&tx, isin)?;
    }
    let mut stored = 0u64;
    let mut stored_currency = None;
    for (date, price, currency) in closes {
        if *date < start || *date > end {
            continue;
        }
        upsert_historical_price(
            &tx,
            &HistoricalPricePoint {
                isin: isin.to_string(),
                price_date: *date,
                price: *price,
                currency: currency.clone(),
                source: YAHOO_SOURCE.to_string(),
            },
        )?;
        stored_currency = Some(currency.clone());
        stored += 1;
    }
    if let Some(currency) = stored_currency {
        upsert_history_series(&tx, isin, symbol, &currency)?;
    }
    tx.commit()?;
    Ok(stored)
}

/// Drop every cached close for one ISIN so a replacement series can be stored.
pub fn delete_historical_prices(conn: &Connection, isin: &str) -> Result<()> {
    let isin = normalize_isin(isin)?;
    conn.execute(
        "DELETE FROM historical_security_prices WHERE isin = ?1",
        params![isin],
    )?;
    conn.execute(
        "DELETE FROM historical_security_series WHERE isin = ?1",
        params![isin],
    )?;
    Ok(())
}

fn upsert_history_series(
    conn: &Connection,
    isin: &str,
    symbol: &str,
    currency: &str,
) -> Result<()> {
    let isin = normalize_isin(isin)?;
    let currency = normalize_currency(currency)?;
    let symbol = symbol.trim();
    if symbol.is_empty() {
        return Err(Error::Data("history listing symbol is empty".to_string()));
    }
    conn.execute(
        "INSERT INTO historical_security_series (isin, symbol, currency, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(isin) DO UPDATE SET
            symbol = excluded.symbol,
            currency = excluded.currency,
            updated_at = excluded.updated_at",
        params![isin, symbol, currency, timestamp()],
    )?;
    Ok(())
}

/// Listing that owns the stored series, and when it was stored.
fn history_series(conn: &Connection, isin: &str) -> Result<Option<(String, String)>> {
    let isin = normalize_isin(isin)?;
    let series = conn
        .query_row(
            "SELECT symbol, updated_at FROM historical_security_series WHERE isin = ?1",
            params![isin],
            |row| Ok((row.get::<_, String>(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(series.filter(|(symbol, _)| !symbol.trim().is_empty()))
}

fn series_has_mixed_currencies(series: &[DatedClose]) -> bool {
    let Some((_, _, first)) = series.first() else {
        return false;
    };
    series
        .iter()
        .any(|(_, _, currency)| !currency.eq_ignore_ascii_case(first))
}

fn historical_closes(conn: &Connection, isin: &str) -> Result<Vec<DatedClose>> {
    let isin = normalize_isin(isin)?;
    let mut stmt = conn.prepare(
        "SELECT price_date, price, currency
         FROM historical_security_prices
         WHERE isin = ?1
         ORDER BY price_date",
    )?;
    let rows = stmt.query_map(params![isin], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut series = Vec::new();
    for row in rows {
        let (price_date, price, currency) = row?;
        series.push((parse_date(&price_date)?, parse_decimal(&price)?, currency));
    }
    Ok(series)
}

fn latest_stored_live_quote(conn: &Connection, isin: &str) -> Result<Option<DatedClose>> {
    let isin = normalize_isin(isin)?;
    let row = conn
        .query_row(
            "SELECT as_of_date, price, currency
             FROM market_prices
             WHERE isin = ?1
             ORDER BY as_of_date DESC, fetched_at DESC
             LIMIT 1",
            params![isin],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((as_of, price, currency)) = row else {
        return Ok(None);
    };
    Ok(Some((
        parse_date(&as_of)?,
        parse_decimal(&price)?,
        currency,
    )))
}

fn cached_fx_to_chf(conn: &Connection, currency: &str, day: NaiveDate) -> Result<Option<Decimal>> {
    let currency = normalize_currency(currency)?;
    let historical: Option<String> = conn
        .query_row(
            "SELECT rate FROM historical_fx_rates
             WHERE base_currency = ?1 AND quote_currency = 'CHF' AND rate_date <= ?2
             ORDER BY rate_date DESC
             LIMIT 1",
            params![currency, day.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(rate) = historical {
        return Ok(Some(parse_decimal(&rate)?));
    }
    let live: Option<String> = conn
        .query_row(
            "SELECT rate FROM fx_rates
             WHERE base_currency = ?1 AND quote_currency = 'CHF' AND as_of_date <= ?2
             ORDER BY as_of_date DESC
             LIMIT 1",
            params![currency, day.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    live.map(|rate| parse_decimal(&rate)).transpose()
}

fn fetch_fx_history(
    conn: &Connection,
    http: &impl MarketHttp,
    currency: &str,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<u64> {
    let currency = normalize_currency(currency)?;
    if currency == "CHF" {
        return Ok(0);
    }
    let points = request_fx_history(http, &currency, start, end)?;
    let tx = conn.unchecked_transaction()?;
    let mut stored = 0u64;
    for point in points {
        if point.rate_date < start || point.rate_date > end {
            continue;
        }
        upsert_historical_fx(&tx, &point)?;
        stored += 1;
    }
    tx.commit()?;
    Ok(stored)
}

fn request_fx_history(
    http: &impl MarketHttp,
    currency: &str,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<Vec<HistoricalFxPoint>> {
    let url = frankfurter_series_url(start, end, currency);
    parse_frankfurter_series(&get_ok(http, FRANKFURTER_SOURCE, &url)?)
}

struct SecurityTrade {
    trade_date: NaiveDate,
    currency: String,
    value_currency: String,
    isin: Option<String>,
}

fn broker_security_trades(conn: &Connection) -> Result<Vec<SecurityTrade>> {
    let mut stmt = conn.prepare(
        "SELECT t.trade_date, t.currency, t.value_currency, t.isin
         FROM transactions t
         JOIN accounts a ON a.id = t.account_id
         WHERE a.kind = 'broker'
           AND t.kind IN ('Buy', 'Sell')
           AND t.isin IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut trades = Vec::new();
    for row in rows {
        let (trade_date, currency, value_currency, isin) = row?;
        trades.push(SecurityTrade {
            trade_date: parse_date(&trade_date)?,
            currency,
            value_currency,
            isin,
        });
    }
    Ok(trades)
}

fn pause_between_requests() {
    if cfg!(test) {
        return;
    }
    polite_pause(YAHOO_REQUEST_DELAY.max(Duration::from_millis(1)));
}

fn unix_date(date: NaiveDate) -> i64 {
    date.and_hms_opt(0, 0, 0)
        .map(|time| time.and_utc().timestamp())
        .unwrap_or(0)
}

fn json_decimal(value: &Value) -> Result<Decimal> {
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => {
            return Err(Error::Provider {
                provider: FRANKFURTER_SOURCE,
                message: "value is not a number".to_string(),
            })
        }
    };
    Decimal::from_str(text.trim()).map_err(|_| Error::Data(format!("invalid decimal '{text}'")))
}

/// Group cached closes by canonical ISIN for forward-filled lookups.
///
/// Predecessor ISINs are resolved through the alias map so a close stored
/// under a retired identifier still values the successor holding. When both
/// identifiers have a close on the same date, the canonical row wins.
///
/// This runs for every chart, so it reads each row in place in key order.
pub fn prices_by_isin(conn: &Connection) -> Result<BTreeMap<String, Vec<DatedClose>>> {
    let mut stmt = conn.prepare(
        "SELECT isin, price_date, price, currency
         FROM historical_security_prices
         ORDER BY isin, price_date",
    )?;
    let mut rows = stmt.query([])?;
    let mut stored: Vec<(String, Vec<DatedClose>)> = Vec::new();
    while let Some(row) = rows.next()? {
        let isin = text_column(row, 0)?;
        if stored.last().is_none_or(|(last, _)| last != isin) {
            stored.push((isin.to_string(), Vec::new()));
        }
        if let Some((_, closes)) = stored.last_mut() {
            closes.push((
                parse_date(text_column(row, 1)?)?,
                parse_decimal(text_column(row, 2)?)?,
                row.get(3)?,
            ));
        }
    }

    let aliases = alias_map(conn)?;
    let mut series_of: BTreeMap<String, Vec<(bool, Vec<DatedClose>)>> = BTreeMap::new();
    for (isin, closes) in stored {
        let canonical = resolve_isin(&isin, &aliases).unwrap_or_else(|_| isin.clone());
        let from_canonical = isin == canonical;
        series_of
            .entry(canonical)
            .or_default()
            .push((from_canonical, closes));
    }
    Ok(series_of
        .into_iter()
        .map(|(isin, series)| (isin, merge_series(series)))
        .collect())
}

/// Join the series that resolve to one ISIN. On a shared date the canonical
/// series wins, and among predecessors the last ISIN does.
fn merge_series(mut series: Vec<(bool, Vec<DatedClose>)>) -> Vec<DatedClose> {
    if series.len() == 1 {
        return series.pop().map(|(_, closes)| closes).unwrap_or_default();
    }
    series.sort_by_key(|(from_canonical, _)| *from_canonical);
    let by_date: BTreeMap<NaiveDate, (Decimal, String)> = series
        .into_iter()
        .flat_map(|(_, closes)| closes)
        .map(|(date, price, currency)| (date, (price, currency)))
        .collect();
    by_date
        .into_iter()
        .map(|(date, (price, currency))| (date, price, currency))
        .collect()
}

/// True when at least one historical close of `isin` is cached.
pub(crate) fn has_history(conn: &Connection, isin: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM historical_security_prices WHERE isin = ?1)")?
        .query_row(params![isin], |row| row.get(0))?)
}

/// Group cached CHF rates by the foreign currency. Dates are sorted.
pub fn fx_to_chf_by_currency(
    conn: &Connection,
) -> Result<BTreeMap<String, Vec<(NaiveDate, Decimal)>>> {
    let mut grouped: BTreeMap<String, Vec<(NaiveDate, Decimal)>> = BTreeMap::new();
    for point in list_historical_fx(conn)? {
        if point.quote_currency != "CHF" {
            continue;
        }
        grouped
            .entry(point.base_currency)
            .or_default()
            .push((point.rate_date, point.rate));
    }
    Ok(grouped)
}

#[cfg(test)]
mod listing_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;
    use crate::listings::upsert_listing;
    use crate::storage::open_in_memory;
    use std::cell::RefCell;
    use std::collections::HashMap;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    /// Every cached close, ordered by ISIN then date.
    fn list_historical_prices(conn: &Connection) -> Result<Vec<HistoricalPricePoint>> {
        let mut stmt = conn.prepare(
            "SELECT isin, price_date, price, currency, source
             FROM historical_security_prices
             ORDER BY isin, price_date",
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
        let mut points = Vec::new();
        for row in rows {
            let (isin, price_date, price, currency, source) = row?;
            points.push(HistoricalPricePoint {
                isin,
                price_date: parse_date(&price_date)?,
                price: parse_decimal(&price)?,
                currency,
                source,
            });
        }
        Ok(points)
    }

    struct MapHttp {
        gets: HashMap<String, HttpResponse>,
        seen: RefCell<Vec<String>>,
    }

    impl MarketHttp for MapHttp {
        fn get(&self, url: &str) -> Result<HttpResponse> {
            self.seen.borrow_mut().push(url.to_string());
            self.gets.get(url).cloned().ok_or_else(|| Error::Provider {
                provider: "http",
                message: format!("missing {url}"),
            })
        }

        fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse> {
            Err(Error::Provider {
                provider: "http",
                message: "no post".to_string(),
            })
        }
    }

    #[test]
    fn parses_yahoo_closes_skips_nulls_and_converts_pence() {
        let friday = NaiveDate::from_ymd_opt(2024, 6, 7)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        let monday = NaiveDate::from_ymd_opt(2024, 6, 10)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        let body = format!(
            r#"{{"chart":{{"result":[{{"meta":{{"currency":"GBp"}},"timestamp":[{friday},{monday}],"indicators":{{"quote":[{{"close":[1234.0,null]}}]}}}}]}}}}"#
        );
        let closes = parse_yahoo_daily_closes(&body).unwrap();
        assert_eq!(closes.len(), 1);
        assert_eq!(closes[0].date, NaiveDate::from_ymd_opt(2024, 6, 7).unwrap());
        assert_eq!(closes[0].price, dec("12.34"));
        assert_eq!(closes[0].currency, "GBP");
    }

    #[test]
    fn parses_frankfurter_chf_series() {
        let body = r#"{"base":"USD","start_date":"2024-06-03","end_date":"2024-06-04","rates":{"2024-06-03":{"CHF":"0.90"},"2024-06-04":{"CHF":"0.91"}}}"#;
        let points = parse_frankfurter_series(body).unwrap();
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].base_currency, "USD");
        assert_eq!(points[0].quote_currency, "CHF");
        assert_eq!(points[0].rate, dec("0.90"));
        assert_eq!(
            points[1].rate_date,
            NaiveDate::from_ymd_opt(2024, 6, 4).unwrap()
        );
    }

    #[test]
    fn forward_fill_uses_the_prior_trading_day() {
        let friday = NaiveDate::from_ymd_opt(2024, 6, 7).unwrap();
        let sunday = NaiveDate::from_ymd_opt(2024, 6, 9).unwrap();
        let points = vec![(friday, dec("10"))];
        let (date, price) = latest_on_or_before(&points, sunday).unwrap();
        assert_eq!(date, friday);
        assert_eq!(*price, dec("10"));
        assert!(latest_on_or_before(&points, friday.pred_opt().unwrap()).is_none());
    }

    #[test]
    fn refresh_stores_yahoo_and_frankfurter_without_wiping_other_rows() {
        let conn = open_in_memory().unwrap();
        upsert_listing(&conn, "IE00SYNTH001", "YF", "SYNTH.SW", "CHF", "manual").unwrap();
        let account = crate::accounts::create_account(
            &conn,
            crate::accounts::AccountInput {
                name: "Sample Depot".to_string(),
                kind: "broker".to_string(),
                category: Some("free_assets".to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        let account_id: i64 = conn
            .query_row(
                "SELECT id FROM accounts WHERE label = ?1",
                params![account.label],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO securities (isin, name, as_of) VALUES ('IE00SYNTH001', 'Synthetic Equity', '2024-06-03')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                isin, value, value_currency, security_name, raw_type, imported_at
             ) VALUES (?1, 'hash-1', '2024-06-03', 'Buy', 'USD', '10', '2', '20',
                'IE00SYNTH001', '18', 'EUR', 'Synthetic Equity', 'Buy', '2024-06-03T00:00:00Z')",
            params![account_id],
        )
        .unwrap();
        upsert_historical_price(
            &conn,
            &HistoricalPricePoint {
                isin: "IE00SYNTH002".to_string(),
                price_date: NaiveDate::from_ymd_opt(2024, 1, 2).unwrap(),
                price: dec("5"),
                currency: "CHF".to_string(),
                source: "yahoo".to_string(),
            },
        )
        .unwrap();

        let start = NaiveDate::from_ymd_opt(2024, 6, 3).unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let chart_url = yahoo_daily_history_url(
            "SYNTH.SW",
            unix_date(start),
            unix_date(today.succ_opt().unwrap()),
        );
        let fx_usd = frankfurter_series_url(start, today, "USD");
        let fx_eur = frankfurter_series_url(start, today, "EUR");
        let stamp = NaiveDate::from_ymd_opt(2024, 6, 3)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        let chart = format!(
            r#"{{"chart":{{"result":[{{"meta":{{"currency":"CHF"}},"timestamp":[{stamp}],"indicators":{{"quote":[{{"close":[11.5]}}]}}}}]}}}}"#
        );
        let mut gets = HashMap::new();
        gets.insert(
            chart_url,
            HttpResponse {
                status: 200,
                body: chart,
            },
        );
        gets.insert(
            fx_usd,
            HttpResponse {
                status: 200,
                body: r#"{"base":"USD","rates":{"2024-06-03":{"CHF":"0.90"}}}"#.to_string(),
            },
        );
        gets.insert(
            fx_eur,
            HttpResponse {
                status: 200,
                body: r#"{"base":"EUR","rates":{"2024-06-03":{"CHF":"0.95"}}}"#.to_string(),
            },
        );
        let http = MapHttp {
            gets,
            seen: RefCell::new(Vec::new()),
        };
        let report = refresh_historical_market(&conn, &http).unwrap();
        assert_eq!(report.prices_stored, 1);
        assert_eq!(report.fx_stored, 2);
        assert!(historical_quotes_fetched(&conn).unwrap());
        let prices = list_historical_prices(&conn).unwrap();
        assert!(prices
            .iter()
            .any(|point| point.isin == "IE00SYNTH002" && point.price == dec("5")));
        assert!(prices
            .iter()
            .any(|point| point.isin == "IE00SYNTH001" && point.price == dec("11.5")));
        let fx = list_historical_fx(&conn).unwrap();
        assert_eq!(fx.len(), 2);
    }

    fn seed_broker_buy(conn: &Connection, isin: &str, trade_date: &str, currency: &str) {
        upsert_listing(conn, isin, "YF", "SYNTH.SW", "CHF", "manual").unwrap();
        let account = crate::accounts::create_account(
            conn,
            crate::accounts::AccountInput {
                name: "Sample Depot".to_string(),
                kind: "broker".to_string(),
                category: Some("free_assets".to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        let account_id: i64 = conn
            .query_row(
                "SELECT id FROM accounts WHERE label = ?1",
                params![account.label],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO securities (isin, name, as_of) VALUES (?1, 'Synthetic Equity', ?2)",
            params![isin, trade_date],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                isin, value, value_currency, security_name, raw_type, imported_at
             ) VALUES (?1, 'hash-1', ?2, 'Buy', ?3, '10', '2', '20',
                ?4, '20', 'CHF', 'Synthetic Equity', 'Buy', ?2)",
            params![account_id, trade_date, currency, isin],
        )
        .unwrap();
    }

    #[test]
    fn a_refresh_also_fetches_the_world_index() {
        let conn = open_in_memory().unwrap();
        let empty = MapHttp {
            gets: HashMap::new(),
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &empty).unwrap();
        assert!(empty.seen.borrow().is_empty(), "no trades, no request");

        conn.execute_batch(
            "INSERT INTO accounts (id, label, broker, kind, category, owner_id, created_at)
                VALUES (77, 'Depot', '', 'broker', 'free_assets', 1, '2024-06-03T00:00:00Z');
             INSERT INTO securities (isin, name, as_of)
                VALUES ('CH00SYNTH001', 'Synthetic Equity', '2024-06-03');
             INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                isin, value, value_currency, security_name, raw_type, imported_at
             ) VALUES (77, 'hash-1', '2024-06-03', 'Buy', 'CHF', '10', '2', '20',
                'CH00SYNTH001', '20', 'CHF', 'Synthetic Equity', 'Buy', '2024-06-03T00:00:00Z');",
        )
        .unwrap();
        let start = NaiveDate::from_ymd_opt(2024, 6, 3).unwrap();
        let index_start = world_index_start(start);
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let url = yahoo_daily_history_url(
            WORLD_INDEX_SYMBOL,
            unix_date(index_start),
            unix_date(today.succ_opt().unwrap()),
        );
        let stamp = unix_date(start);
        let body = format!(
            r#"{{"chart":{{"result":[{{"meta":{{"currency":"EUR"}},"timestamp":[{stamp}],"indicators":{{"quote":[{{"close":[90.5]}}]}}}}]}}}}"#
        );
        let http = MapHttp {
            gets: HashMap::from([(url, HttpResponse { status: 200, body })]),
            seen: RefCell::new(Vec::new()),
        };
        let report = refresh_historical_market(&conn, &http).unwrap();
        assert_eq!((report.securities_fetched, report.prices_stored), (0, 0));
        assert_eq!(
            report.securities_failed, 1,
            "the own security had no answer"
        );
        let prices = list_historical_prices(&conn).unwrap();
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].isin, WORLD_INDEX_ISIN);
        let fx = frankfurter_series_url(index_start, today, "EUR");
        assert!(http.seen.borrow().contains(&fx), "its currency is fetched");
    }

    fn yahoo_chart(currency: &str, day: NaiveDate, close: &str) -> String {
        yahoo_chart_days(currency, &[(day, close)])
    }

    fn yahoo_chart_days(currency: &str, days: &[(NaiveDate, &str)]) -> String {
        let stamps: Vec<String> = days
            .iter()
            .map(|(day, _)| unix_date(*day).to_string())
            .collect();
        let closes: Vec<&str> = days.iter().map(|(_, close)| *close).collect();
        let last = days.last().expect("chart days");
        format!(
            r#"{{"chart":{{"result":[{{"meta":{{"currency":"{currency}","regularMarketPrice":{},"regularMarketTime":{}}},"timestamp":[{}],"indicators":{{"quote":[{{"close":[{}]}}]}}}}]}}}}"#,
            last.1,
            unix_date(last.0),
            stamps.join(","),
            closes.join(",")
        )
    }

    fn seed_world_index_history(
        conn: &Connection,
        symbol: &str,
        currency: &str,
        days: &[(NaiveDate, &str)],
        start: NaiveDate,
    ) {
        for (day, close) in days {
            upsert_historical_price(
                conn,
                &HistoricalPricePoint {
                    isin: WORLD_INDEX_ISIN.to_string(),
                    price_date: *day,
                    price: dec(close),
                    currency: currency.to_string(),
                    source: "yahoo".to_string(),
                },
            )
            .unwrap();
        }
        upsert_history_series(conn, WORLD_INDEX_ISIN, symbol, currency).unwrap();
        remember_coverage(conn, &format!("isin:{WORLD_INDEX_ISIN}"), start).unwrap();
        remember_coverage(conn, &format!("checked:{WORLD_INDEX_ISIN}"), start).unwrap();
    }

    fn seed_depot_history_without_world_index(conn: &Connection, trade_date: NaiveDate) {
        conn.execute_batch(
            "INSERT INTO accounts (id, label, broker, kind, category, owner_id, created_at)
                VALUES (77, 'Depot', '', 'broker', 'free_assets', 1, '2024-06-03T00:00:00Z');
             INSERT INTO securities (isin, name, as_of)
                VALUES ('CH00SYNTH001', 'Synthetic Equity', '2024-06-03');
             INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                isin, value, value_currency, security_name, raw_type, imported_at
             ) VALUES (77, 'hash-1', '2024-06-03', 'Buy', 'CHF', '10', '2', '20',
                'CH00SYNTH001', '20', 'CHF', 'Synthetic Equity', 'Buy', '2024-06-03T00:00:00Z');",
        )
        .unwrap();
        upsert_listing(conn, "CH00SYNTH001", "SW", "SYNTH", "CHF", "manual").unwrap();
        upsert_historical_price(
            conn,
            &HistoricalPricePoint {
                isin: "CH00SYNTH001".to_string(),
                price_date: trade_date,
                price: dec("10"),
                currency: "CHF".to_string(),
                source: "yahoo".to_string(),
            },
        )
        .unwrap();
        upsert_history_series(conn, "CH00SYNTH001", "SYNTH.SW", "CHF").unwrap();
        remember_coverage(conn, "isin:CH00SYNTH001", trade_date).unwrap();
        remember_coverage(conn, "checked:CH00SYNTH001", trade_date).unwrap();
        mark_historical_fetched(conn).unwrap();
    }

    #[test]
    fn an_upgraded_ledger_backfills_the_world_index_and_its_franc_rates() {
        let conn = open_in_memory().unwrap();
        let trade_date = NaiveDate::from_ymd_opt(2024, 6, 3).unwrap();
        seed_depot_history_without_world_index(&conn, trade_date);
        assert!(world_index_history_incomplete(&conn).unwrap());

        let today = crate::settings::snapshot_today(&conn).unwrap();
        let index_start = world_index_start(trade_date);
        let overlap = incremental_start(trade_date, Some(trade_date), today);
        let depot_url = yahoo_daily_history_url(
            "SYNTH.SW",
            unix_date(overlap),
            unix_date(today.succ_opt().unwrap()),
        );
        let index_url = yahoo_daily_history_url(
            WORLD_INDEX_SYMBOL,
            unix_date(index_start),
            unix_date(today.succ_opt().unwrap()),
        );
        let fx_url = frankfurter_series_url(index_start, today, "EUR");
        let http = MapHttp {
            gets: HashMap::from([
                (
                    depot_url,
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart("CHF", trade_date, "10"),
                    },
                ),
                (
                    index_url,
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart("EUR", trade_date, "90.5"),
                    },
                ),
                (
                    fx_url.clone(),
                    HttpResponse {
                        status: 200,
                        body: format!(
                            r#"{{"base":"EUR","rates":{{"{trade_date}":{{"CHF":"0.95"}}}}}}"#
                        ),
                    },
                ),
            ]),
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &http).unwrap();
        let prices = list_historical_prices(&conn).unwrap();
        assert!(prices.iter().any(|point| point.isin == WORLD_INDEX_ISIN));
        let fx = list_historical_fx(&conn).unwrap();
        assert!(fx.iter().any(|point| point.base_currency == "EUR"));
        assert!(http.seen.borrow().contains(&fx_url));
        assert!(!world_index_history_incomplete(&conn).unwrap());
    }

    #[test]
    fn a_failing_world_index_listing_falls_back_to_another_exchange() {
        let conn = open_in_memory().unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (id, label, broker, kind, category, owner_id, created_at)
                VALUES (77, 'Depot', '', 'broker', 'free_assets', 1, '2024-06-03T00:00:00Z');
             INSERT INTO securities (isin, name, as_of)
                VALUES ('CH00SYNTH001', 'Synthetic Equity', '2024-06-03');
             INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                isin, value, value_currency, security_name, raw_type, imported_at
             ) VALUES (77, 'hash-1', '2024-06-03', 'Buy', 'CHF', '10', '2', '20',
                'CH00SYNTH001', '20', 'CHF', 'Synthetic Equity', 'Buy', '2024-06-03T00:00:00Z');",
        )
        .unwrap();
        let start = NaiveDate::from_ymd_opt(2024, 6, 3).unwrap();
        let index_start = world_index_start(start);
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let fallback = WORLD_INDEX_FALLBACKS[0];
        let url = yahoo_daily_history_url(
            fallback,
            unix_date(index_start),
            unix_date(today.succ_opt().unwrap()),
        );
        let fx_url = frankfurter_series_url(index_start, today, "EUR");
        let http = MapHttp {
            gets: HashMap::from([
                (
                    url.clone(),
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart("EUR", start, "88"),
                    },
                ),
                (
                    fx_url,
                    HttpResponse {
                        status: 200,
                        body: format!(r#"{{"base":"EUR","rates":{{"{start}":{{"CHF":"0.94"}}}}}}"#),
                    },
                ),
            ]),
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &http).unwrap();
        let prices = list_historical_prices(&conn).unwrap();
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].isin, WORLD_INDEX_ISIN);
        assert_eq!(prices[0].price, dec("88"));
        let seen = http.seen.borrow();
        assert!(seen.iter().any(|item| item.contains(WORLD_INDEX_SYMBOL)));
        assert!(seen.contains(&url));
        assert!(list_historical_fx(&conn)
            .unwrap()
            .iter()
            .any(|point| point.base_currency == "EUR"));
    }

    #[test]
    fn a_manual_world_index_ticker_replaces_the_stored_listing() {
        let conn = open_in_memory().unwrap();
        let trade_date = NaiveDate::from_ymd_opt(2024, 6, 3).unwrap();
        seed_depot_history_without_world_index(&conn, trade_date);
        conn.execute(
            "INSERT INTO securities (isin, name, as_of) VALUES (?1, 'World Fund', '2024-06-03')",
            params![WORLD_INDEX_ISIN],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                isin, value, value_currency, security_name, raw_type, imported_at
             ) VALUES (77, 'hash-world', '2024-06-03', 'Buy', 'EUR', '90', '1', '90',
                ?1, '90', 'EUR', 'World Fund', 'Buy', '2024-06-03T00:00:00Z')",
            params![WORLD_INDEX_ISIN],
        )
        .unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let index_start = world_index_start(trade_date);
        seed_world_index_history(
            &conn,
            WORLD_INDEX_SYMBOL,
            "EUR",
            &[(trade_date, "90"), (today, "91")],
            index_start,
        );
        crate::listings::set_manual_ticker(
            &conn,
            WORLD_INDEX_ISIN,
            "EUNL",
            Some("GY"),
            Some("EUR"),
        )
        .unwrap();
        conn.execute(
            "UPDATE instrument_listings SET updated_at = '2099-01-01T00:00:00Z' WHERE isin = ?1",
            params![WORLD_INDEX_ISIN],
        )
        .unwrap();
        let manual = "EUNL.DE";
        let manual_url = yahoo_daily_history_url(
            manual,
            unix_date(index_start),
            unix_date(today.succ_opt().unwrap()),
        );
        let stored_url = yahoo_daily_history_url(
            WORLD_INDEX_SYMBOL,
            unix_date(incremental_start(index_start, Some(today), today)),
            unix_date(today.succ_opt().unwrap()),
        );
        let depot_url = yahoo_daily_history_url(
            "SYNTH.SW",
            unix_date(incremental_start(trade_date, Some(trade_date), today)),
            unix_date(today.succ_opt().unwrap()),
        );
        let http = MapHttp {
            gets: HashMap::from([
                (
                    depot_url,
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart("CHF", trade_date, "10"),
                    },
                ),
                (
                    manual_url.clone(),
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart_days("EUR", &[(index_start, "90"), (today, "92")]),
                    },
                ),
                (
                    frankfurter_series_url(index_start, today, "EUR"),
                    HttpResponse {
                        status: 200,
                        body: format!(
                            r#"{{"base":"EUR","rates":{{"{trade_date}":{{"CHF":"0.95"}},"{today}":{{"CHF":"0.95"}}}}}}"#
                        ),
                    },
                ),
            ]),
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &http).unwrap();
        assert_eq!(
            history_series(&conn, WORLD_INDEX_ISIN).unwrap().unwrap().0,
            manual
        );
        let seen = http.seen.borrow();
        assert!(seen.contains(&manual_url), "{seen:?}");
        assert!(
            !seen.contains(&stored_url),
            "the stored listing must not win over the manual ticker: {seen:?}"
        );
        let closes = historical_closes(&conn, WORLD_INDEX_ISIN).unwrap();
        assert!(closes.iter().any(|(_, price, _)| *price == dec("92")));
    }

    #[test]
    fn a_shorter_world_index_listing_does_not_replace_fuller_history() {
        let conn = open_in_memory().unwrap();
        let trade_date = NaiveDate::from_ymd_opt(2024, 6, 3).unwrap();
        seed_depot_history_without_world_index(&conn, trade_date);
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let index_start = world_index_start(trade_date);
        let earlier = trade_date;
        seed_world_index_history(
            &conn,
            WORLD_INDEX_SYMBOL,
            "EUR",
            &[(earlier, "90"), (today, "93")],
            index_start,
        );
        // Force a full fetch: the stored listing cannot be continued.
        let short = WORLD_INDEX_FALLBACKS[0];
        let longer = WORLD_INDEX_FALLBACKS[1];
        let short_url = yahoo_daily_history_url(
            short,
            unix_date(index_start),
            unix_date(today.succ_opt().unwrap()),
        );
        let longer_url = yahoo_daily_history_url(
            longer,
            unix_date(index_start),
            unix_date(today.succ_opt().unwrap()),
        );
        let depot_url = yahoo_daily_history_url(
            "SYNTH.SW",
            unix_date(incremental_start(trade_date, Some(trade_date), today)),
            unix_date(today.succ_opt().unwrap()),
        );
        let http = MapHttp {
            gets: HashMap::from([
                (
                    depot_url,
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart("CHF", trade_date, "10"),
                    },
                ),
                (
                    short_url.clone(),
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart("EUR", today, "80"),
                    },
                ),
                (
                    longer_url.clone(),
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart_days(
                            "USD",
                            &[(index_start, "100"), (earlier, "101"), (today, "104")],
                        ),
                    },
                ),
                (
                    frankfurter_series_url(index_start, today, "EUR"),
                    HttpResponse {
                        status: 200,
                        body: format!(
                            r#"{{"base":"EUR","rates":{{"{trade_date}":{{"CHF":"0.95"}}}}}}"#
                        ),
                    },
                ),
                (
                    frankfurter_series_url(index_start, today, "USD"),
                    HttpResponse {
                        status: 200,
                        body: format!(
                            r#"{{"base":"USD","rates":{{"{index_start}":{{"CHF":"0.90"}},"{today}":{{"CHF":"0.90"}}}}}}"#
                        ),
                    },
                ),
            ]),
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &http).unwrap();
        let closes = historical_closes(&conn, WORLD_INDEX_ISIN).unwrap();
        assert!(
            closes.iter().any(|(date, _, _)| *date == earlier),
            "the earlier stored close must stay"
        );
        assert!(closes.len() >= 2, "{closes:?}");
        let seen = http.seen.borrow();
        assert!(seen.contains(&short_url), "{seen:?}");
        assert!(seen.contains(&longer_url), "{seen:?}");
        assert_ne!(
            historical_closes(&conn, WORLD_INDEX_ISIN).unwrap().len(),
            1,
            "a one-day fallback must not wipe the stored series"
        );
    }

    #[test]
    fn a_doubtful_world_index_series_is_compared_with_other_listings() {
        let conn = open_in_memory().unwrap();
        let trade_date = NaiveDate::from_ymd_opt(2024, 6, 3).unwrap();
        seed_depot_history_without_world_index(&conn, trade_date);
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let index_start = world_index_start(trade_date);
        let stale = today.checked_sub_days(Days::new(12)).unwrap_or(trade_date);
        seed_world_index_history(
            &conn,
            WORLD_INDEX_SYMBOL,
            "EUR",
            &[(index_start, "90"), (stale, "90")],
            index_start,
        );
        let overlap = incremental_start(index_start, Some(stale), today);
        let stored_url = yahoo_daily_history_url(
            WORLD_INDEX_SYMBOL,
            unix_date(overlap),
            unix_date(today.succ_opt().unwrap()),
        );
        let fallback = WORLD_INDEX_FALLBACKS[0];
        let fallback_url = yahoo_daily_history_url(
            fallback,
            unix_date(index_start),
            unix_date(today.succ_opt().unwrap()),
        );
        let depot_url = yahoo_daily_history_url(
            "SYNTH.SW",
            unix_date(incremental_start(trade_date, Some(trade_date), today)),
            unix_date(today.succ_opt().unwrap()),
        );
        let http = MapHttp {
            gets: HashMap::from([
                (
                    depot_url,
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart("CHF", trade_date, "10"),
                    },
                ),
                (
                    stored_url,
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart("EUR", stale, "90"),
                    },
                ),
                (
                    fallback_url.clone(),
                    HttpResponse {
                        status: 200,
                        body: yahoo_chart_days(
                            "EUR",
                            &[(index_start, "90"), (stale, "90"), (today, "94")],
                        ),
                    },
                ),
                (
                    frankfurter_series_url(index_start, today, "EUR"),
                    HttpResponse {
                        status: 200,
                        body: format!(
                            r#"{{"base":"EUR","rates":{{"{index_start}":{{"CHF":"0.95"}},"{today}":{{"CHF":"0.95"}}}}}}"#
                        ),
                    },
                ),
            ]),
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &http).unwrap();
        let closes = historical_closes(&conn, WORLD_INDEX_ISIN).unwrap();
        assert!(
            closes
                .iter()
                .any(|(date, price, _)| *date == today && *price == dec("94")),
            "{closes:?}"
        );
        assert_eq!(
            history_series(&conn, WORLD_INDEX_ISIN).unwrap().unwrap().0,
            fallback
        );
        assert!(http.seen.borrow().contains(&fallback_url));
    }

    #[test]
    fn prices_by_isin_resolves_predecessor_closes_onto_the_canonical_isin() {
        let conn = open_in_memory().unwrap();
        crate::isin_alias::upsert_isin_alias(&conn, "IE00SYNTH001", "IE00SYNTH002", None).unwrap();
        upsert_historical_price(
            &conn,
            &HistoricalPricePoint {
                isin: "IE00SYNTH001".to_string(),
                price_date: NaiveDate::from_ymd_opt(2024, 6, 3).unwrap(),
                price: dec("11"),
                currency: "CHF".to_string(),
                source: "yahoo".to_string(),
            },
        )
        .unwrap();
        upsert_historical_price(
            &conn,
            &HistoricalPricePoint {
                isin: "IE00SYNTH002".to_string(),
                price_date: NaiveDate::from_ymd_opt(2024, 6, 4).unwrap(),
                price: dec("12"),
                currency: "CHF".to_string(),
                source: "yahoo".to_string(),
            },
        )
        .unwrap();
        let grouped = prices_by_isin(&conn).unwrap();
        assert!(!grouped.contains_key("IE00SYNTH001"));
        let series = grouped.get("IE00SYNTH002").unwrap();
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].1, dec("11"));
        assert_eq!(series[1].1, dec("12"));
    }

    /// The plain way to group the closes: one map entry per row.
    fn grouped_row_by_row(conn: &Connection) -> BTreeMap<String, Vec<DatedClose>> {
        let aliases = alias_map(conn).unwrap();
        let mut grouped: BTreeMap<String, BTreeMap<NaiveDate, (Decimal, String, bool)>> =
            BTreeMap::new();
        for point in list_historical_prices(conn).unwrap() {
            let canonical =
                resolve_isin(&point.isin, &aliases).unwrap_or_else(|_| point.isin.clone());
            let from_canonical = point.isin == canonical;
            let dates = grouped.entry(canonical).or_default();
            match dates.get(&point.price_date) {
                Some((_, _, true)) if !from_canonical => {}
                _ => {
                    dates.insert(
                        point.price_date,
                        (point.price, point.currency, from_canonical),
                    );
                }
            }
        }
        let flat = |(date, (price, currency, _))| (date, price, currency);
        grouped
            .into_iter()
            .map(|(isin, dates)| (isin, dates.into_iter().map(flat).collect()))
            .collect()
    }

    #[test]
    fn prices_by_isin_equals_grouping_row_by_row() {
        let conn = open_in_memory().unwrap();
        assert!(prices_by_isin(&conn).unwrap().is_empty());
        // The canonical ISIN sorts between its two predecessors, and one
        // series has no alias at all. All of them share some dates.
        for (index, isin) in [
            "IE00SYNTH001",
            "IE00SYNTH002",
            "IE00SYNTH003",
            "IE00SYNTH004",
        ]
        .into_iter()
        .enumerate()
        {
            for day in 1 + index as u32..=6 {
                upsert_historical_price(
                    &conn,
                    &HistoricalPricePoint {
                        isin: isin.to_string(),
                        price_date: NaiveDate::from_ymd_opt(2024, 6, day).unwrap(),
                        price: Decimal::from(100 * (index as u32 + 1) + day),
                        currency: if index == 1 { "CHF" } else { "EUR" }.to_string(),
                        source: "yahoo".to_string(),
                    },
                )
                .unwrap();
            }
        }
        conn.execute(
            "DELETE FROM historical_security_prices
             WHERE isin = 'IE00SYNTH002' AND price_date = '2024-06-05'",
            [],
        )
        .unwrap();
        assert_eq!(prices_by_isin(&conn).unwrap(), grouped_row_by_row(&conn));

        for predecessor in ["IE00SYNTH001", "IE00SYNTH003"] {
            crate::isin_alias::upsert_isin_alias(&conn, predecessor, "IE00SYNTH002", None).unwrap();
        }
        let grouped = prices_by_isin(&conn).unwrap();
        assert_eq!(grouped, grouped_row_by_row(&conn));
        assert_eq!(grouped.len(), 2);
        let prices: Vec<String> = grouped["IE00SYNTH002"]
            .iter()
            .map(|(_, price, _)| price.to_string())
            .collect();
        assert_eq!(prices, ["101", "202", "203", "204", "305", "206"]);
    }

    #[test]
    fn failed_refresh_does_not_mark_history_as_fetched() {
        let conn = open_in_memory().unwrap();
        seed_broker_buy(&conn, "IE00SYNTH001", "2024-06-03", "CHF");
        let http = MapHttp {
            gets: HashMap::new(),
            seen: RefCell::new(Vec::new()),
        };
        let report = refresh_historical_market(&conn, &http).unwrap();
        assert_eq!(report.securities_fetched, 0);
        assert!(report.securities_failed >= 1);
        assert!(!historical_quotes_fetched(&conn).unwrap());
    }

    #[test]
    fn refresh_fetches_incrementally_from_the_latest_stored_date() {
        let conn = open_in_memory().unwrap();
        seed_broker_buy(&conn, "IE00SYNTH001", "2024-06-03", "USD");
        let latest = NaiveDate::from_ymd_opt(2024, 6, 20).unwrap();
        upsert_historical_price(
            &conn,
            &HistoricalPricePoint {
                isin: "IE00SYNTH001".to_string(),
                price_date: latest,
                price: dec("11"),
                currency: "USD".to_string(),
                source: "yahoo".to_string(),
            },
        )
        .unwrap();
        upsert_history_series(&conn, "IE00SYNTH001", "SYNTH.SW", "USD").unwrap();
        // The days since the purchase were requested before, so only the tail
        // is missing.
        let bought = NaiveDate::from_ymd_opt(2024, 6, 3).unwrap();
        remember_coverage(&conn, "isin:IE00SYNTH001", bought).unwrap();
        remember_coverage(&conn, "checked:IE00SYNTH001", bought).unwrap();
        remember_coverage(&conn, "fx:USD", bought).unwrap();
        upsert_historical_fx(
            &conn,
            &HistoricalFxPoint {
                base_currency: "USD".to_string(),
                quote_currency: "CHF".to_string(),
                rate_date: latest,
                rate: dec("0.90"),
                source: "frankfurter".to_string(),
            },
        )
        .unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let fetch_start = latest
            .checked_sub_days(Days::new(INCREMENTAL_OVERLAP_DAYS))
            .unwrap();
        let chart_url = yahoo_daily_history_url(
            "SYNTH.SW",
            unix_date(fetch_start),
            unix_date(today.succ_opt().unwrap()),
        );
        let fx_usd = frankfurter_series_url(fetch_start, today, "USD");
        let stamp = latest.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        let chart = format!(
            r#"{{"chart":{{"result":[{{"meta":{{"currency":"USD"}},"timestamp":[{stamp}],"indicators":{{"quote":[{{"close":[11.5]}}]}}}}]}}}}"#
        );
        let mut gets = HashMap::new();
        gets.insert(
            chart_url.clone(),
            HttpResponse {
                status: 200,
                body: chart,
            },
        );
        gets.insert(
            fx_usd.clone(),
            HttpResponse {
                status: 200,
                body: r#"{"base":"USD","rates":{"2024-06-20":{"CHF":"0.91"}}}"#.to_string(),
            },
        );
        let http = MapHttp {
            gets,
            seen: RefCell::new(Vec::new()),
        };
        let report = refresh_historical_market(&conn, &http).unwrap();
        assert_eq!(report.prices_stored, 1);
        assert_eq!(report.fx_stored, 1);
        let seen = http.seen.borrow().clone();
        assert!(seen.iter().any(|url| url == &chart_url), "{seen:?}");
        assert!(seen.iter().any(|url| url == &fx_usd), "{seen:?}");
        assert!(historical_quotes_fetched(&conn).unwrap());
    }

    #[test]
    fn an_older_start_is_requested_once() {
        let conn = open_in_memory().unwrap();
        let day = |m, d| NaiveDate::from_ymd_opt(2024, m, d).unwrap();
        let first_cached = Some(day(6, 3));
        let covered = |start| reaches_back(&conn, "fx:USD", start, first_cached).unwrap();
        assert!(covered(day(6, 1)));
        assert!(!covered(day(1, 2)));
        remember_coverage(&conn, "fx:USD", day(1, 2)).unwrap();
        // A later refresh with a newer start keeps the oldest request.
        remember_coverage(&conn, "fx:USD", day(6, 1)).unwrap();
        assert!(covered(day(1, 2)));
        assert!(!covered(day(1, 1)));
        assert!(!reaches_back(&conn, "fx:USD", day(6, 1), None).unwrap());
    }

    fn chf_identity(currency: &str, _day: NaiveDate) -> Option<Decimal> {
        if currency.eq_ignore_ascii_case("CHF") {
            Some(Decimal::ONE)
        } else {
            None
        }
    }

    fn day_offset(today: NaiveDate, days_ago: u64) -> NaiveDate {
        today.checked_sub_days(Days::new(days_ago)).unwrap()
    }

    fn unix_day(day: NaiveDate) -> i64 {
        day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp()
    }

    fn chart_payload(
        currency: &str,
        closes: &[(NaiveDate, &str)],
        live_price: Option<&str>,
        live_day: NaiveDate,
    ) -> String {
        let stamps = closes
            .iter()
            .map(|(day, _)| unix_day(*day).to_string())
            .collect::<Vec<_>>()
            .join(",");
        let prices = closes
            .iter()
            .map(|(_, price)| (*price).to_string())
            .collect::<Vec<_>>()
            .join(",");
        let live = live_price
            .map(|price| {
                format!(
                    r#","regularMarketPrice":{price},"regularMarketTime":{}"#,
                    unix_day(live_day)
                )
            })
            .unwrap_or_default();
        format!(
            r#"{{"chart":{{"result":[{{"meta":{{"currency":"{currency}"{live}}},"timestamp":[{stamps}],"indicators":{{"quote":[{{"close":[{prices}]}}]}}}}]}}}}"#
        )
    }

    fn seed_listed_buy(
        conn: &Connection,
        isin: &str,
        trade_date: NaiveDate,
        exchange: &str,
        symbol: &str,
        currency: &str,
    ) {
        upsert_listing(conn, isin, exchange, symbol, currency, "manual").unwrap();
        let account = crate::accounts::create_account(
            conn,
            crate::accounts::AccountInput {
                name: "Sample Depot".to_string(),
                kind: "broker".to_string(),
                category: Some("free_assets".to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        let account_id: i64 = conn
            .query_row(
                "SELECT id FROM accounts WHERE label = ?1",
                params![account.label],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO securities (isin, name, as_of) VALUES (?1, 'Synthetic Equity', ?2)",
            params![isin, trade_date.to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                isin, value, value_currency, security_name, raw_type, imported_at
             ) VALUES (?1, 'hash-syn', ?2, 'Buy', ?3, '50', '2', '100',
                ?4, '100', 'CHF', 'Synthetic Equity', 'Buy', ?2)",
            params![account_id, trade_date.to_string(), currency, isin],
        )
        .unwrap();
    }

    #[test]
    fn frozen_flat_series_with_divergent_live_quote_is_unusable() {
        let today = NaiveDate::from_ymd_opt(2024, 6, 10).unwrap();
        let series = (3..=10)
            .map(|day| {
                (
                    NaiveDate::from_ymd_opt(2024, 6, day).unwrap(),
                    dec("50"),
                    "CHF".to_string(),
                )
            })
            .collect::<Vec<_>>();
        assert!(historical_series_is_unusable(
            &series,
            Some(dec("62")),
            Some("CHF"),
            today,
            chf_identity,
        ));
    }

    #[test]
    fn low_volatility_series_without_live_divergence_is_kept() {
        let today = NaiveDate::from_ymd_opt(2024, 6, 10).unwrap();
        let series = vec![
            (
                NaiveDate::from_ymd_opt(2024, 6, 3).unwrap(),
                dec("100.00"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 6, 4).unwrap(),
                dec("100.01"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 6, 5).unwrap(),
                dec("100.00"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 6, 6).unwrap(),
                dec("100.02"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 6, 7).unwrap(),
                dec("100.01"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 6, 10).unwrap(),
                dec("100.02"),
                "CHF".to_string(),
            ),
        ];
        assert!(!historical_series_is_unusable(
            &series,
            Some(dec("100.03")),
            Some("CHF"),
            today,
            chf_identity,
        ));
        assert!(!historical_series_is_unusable(
            &series,
            Some(dec("100.03")),
            Some("CHF"),
            today,
            chf_identity,
        ));
        let flat_money_market = (3..=10)
            .map(|day| {
                (
                    NaiveDate::from_ymd_opt(2024, 6, day).unwrap(),
                    dec("1.00"),
                    "CHF".to_string(),
                )
            })
            .collect::<Vec<_>>();
        assert!(!historical_series_is_unusable(
            &flat_money_market,
            Some(dec("1.00")),
            Some("CHF"),
            today,
            chf_identity,
        ));
        let outdated_but_moving = vec![
            (
                NaiveDate::from_ymd_opt(2024, 5, 2).unwrap(),
                dec("90"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 5, 3).unwrap(),
                dec("91"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 5, 6).unwrap(),
                dec("92"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 5, 7).unwrap(),
                dec("93"),
                "CHF".to_string(),
            ),
            (
                NaiveDate::from_ymd_opt(2024, 5, 8).unwrap(),
                dec("94"),
                "CHF".to_string(),
            ),
        ];
        assert!(!historical_series_is_unusable(
            &outdated_but_moving,
            Some(dec("110")),
            Some("CHF"),
            today,
            chf_identity,
        ));
    }

    /// One primary listing and one in Frankfurt, both with a bar for today.
    fn two_listings(
        conn: &Connection,
        today: NaiveDate,
        primary: [&'static str; 7],
        second: [&'static str; 7],
    ) -> MapHttp {
        let start = day_offset(today, 6);
        seed_listed_buy(conn, "XX0000000001", start, "SW", "SYN1", "CHF");
        let dated = |prices: [&'static str; 7]| {
            (0..7)
                .map(|index| (day_offset(today, 6 - index as u64), prices[index]))
                .collect::<Vec<_>>()
        };
        let period2 = unix_date(today.succ_opt().unwrap());
        let body = |currency: &str, prices: [&'static str; 7]| HttpResponse {
            status: 200,
            body: chart_payload(currency, &dated(prices), Some(prices[6]), today),
        };
        let url = |symbol| yahoo_daily_history_url(symbol, unix_date(start), period2);
        let gets = HashMap::from([
            (url("SYN1.SW"), body("CHF", primary)),
            (url("SYN1.DE"), body("EUR", second)),
            (
                crate::yahoo::yahoo_search_url("XX0000000001"),
                HttpResponse {
                    status: 200,
                    body: r#"{"quotes":[
                        {"symbol":"SYN1.SW","quoteType":"ETF","exchange":"EBS","currency":"CHF"},
                        {"symbol":"SYN1.DE","quoteType":"ETF","exchange":"GER","currency":"EUR"}
                    ]}"#
                    .to_string(),
                },
            ),
            (
                frankfurter_series_url(start, today, "EUR"),
                HttpResponse {
                    status: 200,
                    body: format!(r#"{{"base":"EUR","rates":{{"{start}":{{"CHF":"0.92"}}}}}}"#),
                },
            ),
        ]);
        MapHttp {
            gets,
            seen: RefCell::new(Vec::new()),
        }
    }

    #[test]
    fn closes_in_another_currency_than_the_live_quote_are_replaced() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        // The primary listing prints euro closes and a franc quote, all as CHF.
        let euros = ["100", "101", "100", "102", "101", "100", "101"];
        let mut mixed = euros;
        mixed[6] = "92.92";
        let http = two_listings(&conn, today, mixed, euros);
        refresh_historical_market(&conn, &http).unwrap();
        let prices = list_historical_prices(&conn).unwrap();
        assert_eq!(prices.len(), 7);
        assert!(prices.iter().all(|point| point.currency == "EUR"));
    }

    #[test]
    fn a_real_market_move_keeps_the_primary_listing() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let francs = ["92", "92.92", "92", "93.84", "92.92", "92", "82.8"];
        let euros = ["100", "101", "100", "102", "101", "100", "90"];
        let http = two_listings(&conn, today, francs, euros);
        refresh_historical_market(&conn, &http).unwrap();
        let prices = list_historical_prices(&conn).unwrap();
        assert_eq!(prices.len(), 7);
        assert!(prices.iter().all(|point| point.currency == "CHF"));
        assert_eq!(prices.last().unwrap().price, dec("82.8"));
    }

    #[test]
    fn a_live_quote_older_than_the_last_close_is_replaced() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let francs = ["92", "92.92", "92", "93.84", "92.92", "92", "93"];
        let http = two_listings(&conn, today, francs, francs);
        let old = PriceQuote::new(
            "XX0000000001",
            day_offset(today, 700),
            dec("60"),
            "CHF",
            YAHOO_SOURCE,
            Utc::now(),
        )
        .unwrap();
        upsert_market_price(&conn, &old).unwrap();
        refresh_historical_market(&conn, &http).unwrap();
        let live = latest_stored_live_quote(&conn, "XX0000000001").unwrap();
        assert_eq!(live, Some((today, dec("93"), "CHF".to_string())));
    }

    /// Closes stored after a refresh in which the primary listing prints
    /// `primary` and, when given, Frankfurt prints `second`.
    fn stored_after(primary: [&'static str; 7], second: Option<[&'static str; 7]>) -> Vec<String> {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let mut http = two_listings(&conn, today, primary, second.unwrap_or(primary));
        if second.is_none() {
            http.gets.retain(|url, _| !url.contains("SYN1.DE"));
        }
        for _ in 0..2 {
            refresh_historical_market(&conn, &http).unwrap();
        }
        let prices = list_historical_prices(&conn).unwrap();
        prices
            .iter()
            .map(|point| format!("{} {}", point.price, point.currency))
            .collect()
    }

    #[test]
    fn a_doubtful_series_without_a_better_listing_is_kept() {
        // Unchanged closes and then a move, which one listing shows alone and
        // another one confirms.
        let francs = ["92", "92", "92", "92", "92", "92", "82.8"];
        let euros = ["100", "100", "100", "100", "100", "100", "90"];
        let moving = ["99", "101", "100", "101", "99", "100", "90"];
        for second in [None, Some(euros), Some(moving)] {
            let stored = stored_after(francs, second);
            assert_eq!(stored.len(), 7);
            assert_eq!(stored[6], "82.8 CHF");
        }
    }

    #[test]
    fn a_listing_that_repeats_one_price_is_replaced() {
        let frozen = ["92"; 7];
        let moving = ["99", "101", "100", "101", "100.5", "100", "101"];
        assert_eq!(stored_after(frozen, Some(moving))[6], "101 EUR");
    }

    #[test]
    fn the_smaller_step_wins_when_the_listings_contradict_each_other() {
        // Euro closes and a franc quote under one label, on a day on which the
        // price really fell by 11 %.
        let mixed = ["100", "101", "100", "102", "101", "101", "82.8"];
        let euros = ["100", "101", "100", "102", "101", "101", "90"];
        assert_eq!(stored_after(mixed, Some(euros))[6], "90 EUR");
        // The other way round: a real move of 4 %, and a mixed second listing.
        let francs = ["92", "92", "92.5", "92", "92.5", "92", "88.5"];
        let mixed = ["107", "107", "107.5", "107", "107.5", "107", "96.2"];
        assert_eq!(stored_after(francs, Some(mixed))[6], "88.5 CHF");
    }

    #[test]
    fn closes_that_ended_long_ago_are_kept_without_another_listing() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let start = day_offset(today, 40);
        seed_listed_buy(&conn, "XX0000000001", start, "SW", "SYN1", "CHF");
        let days = [40, 39, 38, 37, 36, 35, 34].map(|ago| day_offset(today, ago));
        let closes = ["99", "100", "101", "100", "99", "101", "105"];
        let dated: Vec<_> = days.into_iter().zip(closes).collect();
        let url = yahoo_daily_history_url(
            "SYN1.SW",
            unix_date(start),
            unix_date(today.succ_opt().unwrap()),
        );
        let body = chart_payload("CHF", &dated, Some("105"), days[6]);
        let http = MapHttp {
            gets: HashMap::from([(url, HttpResponse { status: 200, body })]),
            seen: RefCell::new(Vec::new()),
        };
        // A newer price by hand says nothing about the old closes.
        let by_hand = PriceQuote::new(
            "XX0000000001",
            today,
            dec("120"),
            "CHF",
            "manual",
            Utc::now(),
        );
        upsert_market_price(&conn, &by_hand.unwrap()).unwrap();
        refresh_historical_market(&conn, &http).unwrap();
        assert_eq!(list_historical_prices(&conn).unwrap().len(), 7);
        let live = latest_stored_live_quote(&conn, "XX0000000001").unwrap();
        assert_eq!(live, Some((today, dec("120"), "CHF".to_string())));
    }

    #[test]
    fn rates_for_a_comparison_are_not_stored() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let francs = ["92", "92.92", "92", "93.84", "92.92", "92", "82.8"];
        let euros = ["100", "101", "100", "102", "101", "100", "90"];
        let http = two_listings(&conn, today, francs, euros);
        refresh_historical_market(&conn, &http).unwrap();
        assert_eq!(historical_fx_bounds(&conn, "EUR").unwrap(), None);
    }

    #[test]
    fn a_close_without_a_live_rate_does_not_become_the_live_quote() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let quote = |days, price| {
            let day = day_offset(today, days);
            PriceQuote::new(
                "XX0000000001",
                day,
                dec(price),
                "CHF",
                YAHOO_SOURCE,
                Utc::now(),
            )
        };
        upsert_market_price(&conn, &quote(1, "62").unwrap()).unwrap();
        let moving = ["99", "101", "100", "101", "100.5", "100", "101"];
        let http = two_listings(&conn, today, ["92"; 7], moving);
        refresh_historical_market(&conn, &http).unwrap();
        let live = latest_stored_live_quote(&conn, "XX0000000001").unwrap();
        assert_eq!(live.unwrap().1, dec("62"));
    }

    #[test]
    fn a_misprint_without_trades_is_dropped() {
        let body = |volume: u32| {
            format!(
                r#"{{"chart":{{"result":[{{"meta":{{"currency":"CHF"}},"timestamp":[1717372800,1717459200,1717545600],"indicators":{{"quote":[{{"close":[90.6,120.8,91.1],"volume":[10,{volume},12]}}]}}}}]}}}}"#
            )
        };
        assert_eq!(parse_yahoo_daily_closes(&body(0)).unwrap().len(), 2);
        assert_eq!(parse_yahoo_daily_closes(&body(5)).unwrap().len(), 3);
    }

    #[test]
    fn frozen_primary_sw_series_falls_back_to_healthy_de_history() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let start = day_offset(today, 8);
        seed_listed_buy(&conn, "XX0000000001", start, "SW", "SYN1", "CHF");
        let days = (0..=8)
            .rev()
            .map(|ago| day_offset(today, ago))
            .collect::<Vec<_>>();
        let frozen = days.iter().map(|day| (*day, "50")).collect::<Vec<_>>();
        let healthy = days
            .iter()
            .enumerate()
            .map(|(index, day)| {
                let price = match index {
                    0 => "54.10",
                    1 => "54.40",
                    2 => "54.80",
                    3 => "55.00",
                    4 => "55.20",
                    5 => "55.10",
                    6 => "55.40",
                    7 => "55.60",
                    _ => "55.80",
                };
                (*day, price)
            })
            .collect::<Vec<_>>();
        let period2 = unix_date(today.succ_opt().unwrap());
        let sw_url = yahoo_daily_history_url("SYN1.SW", unix_date(start), period2);
        let de_url = yahoo_daily_history_url("SYN1.DE", unix_date(start), period2);
        let mut gets = HashMap::new();
        gets.insert(
            sw_url,
            HttpResponse {
                status: 200,
                body: chart_payload("CHF", &frozen, Some("62"), today),
            },
        );
        gets.insert(
            crate::yahoo::yahoo_search_url("XX0000000001"),
            HttpResponse {
                status: 200,
                body: r#"{"quotes":[
                    {"symbol":"SYN1.SW","quoteType":"ETF","exchange":"EBS","currency":"CHF"},
                    {"symbol":"SYN1.DE","quoteType":"ETF","exchange":"GER","currency":"EUR"}
                ]}"#
                .to_string(),
            },
        );
        gets.insert(
            de_url,
            HttpResponse {
                status: 200,
                body: chart_payload("EUR", &healthy, Some("55.80"), today),
            },
        );
        gets.insert(
            frankfurter_series_url(start, today, "EUR"),
            HttpResponse {
                status: 200,
                body: format!(
                    r#"{{"base":"EUR","rates":{{"{}":{{"CHF":"0.95"}}}}}}"#,
                    start
                ),
            },
        );
        let http = MapHttp {
            gets,
            seen: RefCell::new(Vec::new()),
        };
        let report = refresh_historical_market(&conn, &http).unwrap();
        assert!(report.prices_stored >= 8);
        let prices = list_historical_prices(&conn).unwrap();
        assert!(prices.iter().all(|point| point.isin == "XX0000000001"));
        assert!(prices.iter().all(|point| point.currency == "EUR"));
        assert!(prices.iter().any(|point| point.price == dec("55.80")));
        assert!(!prices.iter().any(|point| point.price == dec("50")));
        let listing = get_listing(&conn, "XX0000000001").unwrap().unwrap();
        assert_eq!(listing.symbol, "SYN1");
        assert_eq!(listing.exchange, "SW");
    }

    #[test]
    fn refresh_replaces_a_previously_cached_stale_series() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let start = day_offset(today, 8);
        seed_listed_buy(&conn, "XX0000000001", start, "SW", "SYN1", "CHF");
        for ago in 0..=8 {
            upsert_historical_price(
                &conn,
                &HistoricalPricePoint {
                    isin: "XX0000000001".to_string(),
                    price_date: day_offset(today, ago),
                    price: dec("50"),
                    currency: "CHF".to_string(),
                    source: "yahoo".to_string(),
                },
            )
            .unwrap();
        }
        crate::pricing::set_manual_price(
            &conn,
            "XX0000000001",
            &today.to_string(),
            dec("62"),
            "CHF",
            Some("yahoo"),
        )
        .unwrap();
        let days = (0..=8)
            .rev()
            .map(|ago| day_offset(today, ago))
            .collect::<Vec<_>>();
        let frozen = days.iter().map(|day| (*day, "50")).collect::<Vec<_>>();
        let healthy = days
            .iter()
            .enumerate()
            .map(|(index, day)| {
                let price = [
                    "54.10", "54.40", "54.80", "55.00", "55.20", "55.10", "55.40", "55.60", "55.80",
                ][index];
                (*day, price)
            })
            .collect::<Vec<_>>();
        let period2 = unix_date(today.succ_opt().unwrap());
        let mut gets = HashMap::new();
        gets.insert(
            yahoo_daily_history_url("SYN1.SW", unix_date(start), period2),
            HttpResponse {
                status: 200,
                body: chart_payload("CHF", &frozen, Some("62"), today),
            },
        );
        gets.insert(
            crate::yahoo::yahoo_search_url("XX0000000001"),
            HttpResponse {
                status: 200,
                body: r#"{"quotes":[
                    {"symbol":"SYN1.SW","quoteType":"ETF","currency":"CHF"},
                    {"symbol":"SYN1.DE","quoteType":"ETF","currency":"EUR"}
                ]}"#
                .to_string(),
            },
        );
        gets.insert(
            yahoo_daily_history_url("SYN1.DE", unix_date(start), period2),
            HttpResponse {
                status: 200,
                body: chart_payload("EUR", &healthy, Some("55.80"), today),
            },
        );
        gets.insert(
            frankfurter_series_url(start, today, "EUR"),
            HttpResponse {
                status: 200,
                body: format!(
                    r#"{{"base":"EUR","rates":{{"{}":{{"CHF":"0.95"}}}}}}"#,
                    start
                ),
            },
        );
        let http = MapHttp {
            gets,
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &http).unwrap();
        let prices = list_historical_prices(&conn).unwrap();
        assert!(!prices.iter().any(|point| point.price == dec("50")));
        assert!(prices.iter().all(|point| point.currency == "EUR"));
        assert!(prices
            .iter()
            .any(|point| point.price_date == today && point.price == dec("55.80")));
    }

    #[test]
    fn incremental_refresh_keeps_replaced_de_series_across_a_short_holiday_window() {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        let start = day_offset(today, 10);
        seed_listed_buy(&conn, "XX0000000001", start, "SW", "SYN1", "CHF");
        let days = (0..=10)
            .rev()
            .map(|ago| day_offset(today, ago))
            .collect::<Vec<_>>();
        let frozen = days.iter().map(|day| (*day, "50")).collect::<Vec<_>>();
        let healthy = days
            .iter()
            .enumerate()
            .map(|(index, day)| {
                let price = [
                    "54.10", "54.20", "54.40", "54.60", "54.80", "55.00", "55.20", "55.10",
                    "55.40", "55.60", "55.80",
                ][index];
                (*day, price)
            })
            .collect::<Vec<_>>();
        let period2 = unix_date(today.succ_opt().unwrap());
        let mut first_gets = HashMap::new();
        first_gets.insert(
            yahoo_daily_history_url("SYN1.SW", unix_date(start), period2),
            HttpResponse {
                status: 200,
                body: chart_payload("CHF", &frozen, Some("62"), today),
            },
        );
        first_gets.insert(
            crate::yahoo::yahoo_search_url("XX0000000001"),
            HttpResponse {
                status: 200,
                body: r#"{"quotes":[
                    {"symbol":"SYN1.SW","quoteType":"ETF","currency":"CHF"},
                    {"symbol":"SYN1.DE","quoteType":"ETF","currency":"EUR"}
                ]}"#
                .to_string(),
            },
        );
        first_gets.insert(
            yahoo_daily_history_url("SYN1.DE", unix_date(start), period2),
            HttpResponse {
                status: 200,
                body: chart_payload("EUR", &healthy, Some("55.80"), today),
            },
        );
        first_gets.insert(
            frankfurter_series_url(start, today, "EUR"),
            HttpResponse {
                status: 200,
                body: format!(
                    r#"{{"base":"EUR","rates":{{"{}":{{"CHF":"0.95"}}}}}}"#,
                    start
                ),
            },
        );
        let first_http = MapHttp {
            gets: first_gets,
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &first_http).unwrap();
        let replaced = list_historical_prices(&conn).unwrap();
        assert!(replaced.iter().all(|point| point.currency == "EUR"));
        assert_eq!(
            history_series(&conn, "XX0000000001")
                .unwrap()
                .map(|(symbol, _)| symbol)
                .as_deref(),
            Some("SYN1.DE")
        );

        let fetch_start = today
            .checked_sub_days(Days::new(INCREMENTAL_OVERLAP_DAYS))
            .unwrap();
        let holiday_tail = vec![
            (day_offset(today, 2), "55.40"),
            (day_offset(today, 1), "55.60"),
            (today, "55.90"),
        ];
        let frozen_tail = vec![
            (day_offset(today, 2), "50"),
            (day_offset(today, 1), "50"),
            (today, "50"),
        ];
        let mut second_gets = HashMap::new();
        second_gets.insert(
            yahoo_daily_history_url("SYN1.SW", unix_date(fetch_start), period2),
            HttpResponse {
                status: 200,
                body: chart_payload("CHF", &frozen_tail, Some("62"), today),
            },
        );
        second_gets.insert(
            yahoo_daily_history_url("SYN1.DE", unix_date(fetch_start), period2),
            HttpResponse {
                status: 200,
                body: chart_payload("EUR", &holiday_tail, Some("55.90"), today),
            },
        );
        second_gets.insert(
            frankfurter_series_url(fetch_start, today, "EUR"),
            HttpResponse {
                status: 200,
                body: format!(
                    r#"{{"base":"EUR","rates":{{"{}":{{"CHF":"0.95"}}}}}}"#,
                    today
                ),
            },
        );
        let second_http = MapHttp {
            gets: second_gets,
            seen: RefCell::new(Vec::new()),
        };
        refresh_historical_market(&conn, &second_http).unwrap();
        let prices = list_historical_prices(&conn).unwrap();
        assert!(prices.iter().all(|point| point.isin == "XX0000000001"));
        assert!(prices.iter().all(|point| point.currency == "EUR"));
        assert!(!prices.iter().any(|point| point.price == dec("50")));
        assert!(prices
            .iter()
            .any(|point| point.price_date == today && point.price == dec("55.90")));
        let seen = second_http.seen.borrow().clone();
        let de_incremental = yahoo_daily_history_url("SYN1.DE", unix_date(fetch_start), period2);
        let sw_incremental = yahoo_daily_history_url("SYN1.SW", unix_date(fetch_start), period2);
        assert!(seen.iter().any(|url| url == &de_incremental), "{seen:?}");
        assert!(!seen.iter().any(|url| url == &sw_incremental), "{seen:?}");
        let listing = get_listing(&conn, "XX0000000001").unwrap().unwrap();
        assert_eq!(listing.symbol, "SYN1");
        assert_eq!(listing.exchange, "SW");
    }
}
