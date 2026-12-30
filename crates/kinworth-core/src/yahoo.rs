//! Best-effort Yahoo Finance chart prices. Requests stay sequential and polite.
//!
//! A cached close for today is reused. HTTP 429 and network errors fall back
//! to the latest cached quote so the ledger still values offline.
//!
//! When OpenFIGI misses an ISIN, or a mapped ticker returns HTTP 404 or no
//! close, a free Yahoo Finance search by ISIN is tried. A working symbol is
//! stored unless the user already saved a manual ticker override.

use std::str::FromStr;
use std::time::Duration;

use chrono::{NaiveDate, TimeZone, Utc};
use rusqlite::Connection;
use rust_decimal::Decimal;
use serde_json::Value;

use crate::currency::{major_unit, normalize_isin};
use crate::error::{Error, Result};
use crate::fund_price::DEFAULT_MAX_QUOTE_AGE_DAYS;
use crate::historical_market::{relative_gap, MATERIAL_LIVE_DIVERGENCE, STALE_CLOSE_DAYS};
use crate::http::{get_retrying, polite_pause, MarketHttp};
use crate::listings::{
    get_listing, listing_is_override, upsert_automatic_listing, InstrumentListing,
    YAHOO_LISTING_EXCHANGE, YAHOO_LISTING_SOURCE,
};
use crate::openfigi::currency_for_exchange;
use crate::pricing::PriceQuote;
use crate::storage::list_transactions;

/// Gap to both neighbors from which a close without a trade is a misprint.
const MISPRINT_GAP: Decimal = Decimal::from_parts(6, 0, 0, false, 2);
/// Gap between those neighbors up to which they confirm each other.
const NEIGHBOR_GAP: Decimal = Decimal::from_parts(25, 0, 0, false, 3);

/// Source label stored with Yahoo closes.
pub const YAHOO_SOURCE: &str = "yahoo";

const YAHOO_CHART_URL: &str = "https://query1.finance.yahoo.com/v8/finance/chart";

/// Free Yahoo Finance search endpoint. No API key is required.
pub const YAHOO_SEARCH_URL: &str = "https://query1.finance.yahoo.com/v1/finance/search";

/// Delay between Yahoo chart requests.
pub const YAHOO_REQUEST_DELAY: Duration = Duration::from_millis(350);

/// Fetch a live Yahoo close without reading or writing the price cache.
pub(crate) fn fetch_live_close(
    conn: &Connection,
    http: &impl MarketHttp,
    isin: &str,
) -> Result<PriceQuote> {
    let isin = normalize_isin(isin)?;
    let listing = match get_listing(conn, &isin)? {
        Some(listing) => listing,
        None => resolve_listing_from_yahoo_search(conn, http, &isin)?,
    };
    match fetch_chart(http, &listing) {
        Ok(quote) => Ok(quote),
        Err(err) if should_try_isin_search(&err) => {
            retry_with_yahoo_search(conn, http, &isin, &listing).map_err(|_| err)
        }
        Err(err) => Err(err),
    }
}

fn fetch_chart(http: &impl MarketHttp, listing: &InstrumentListing) -> Result<PriceQuote> {
    fetch_chart_symbol(
        http,
        &listing.isin,
        &yahoo_symbol(&listing.symbol, &listing.exchange),
    )
}

fn fetch_chart_symbol(http: &impl MarketHttp, isin: &str, symbol: &str) -> Result<PriceQuote> {
    let url = format!("{YAHOO_CHART_URL}/{symbol}?interval=1d&range=5d");
    let response = get_retrying(http, &url)?;
    if response.status == 429 {
        return Err(Error::Provider {
            provider: YAHOO_SOURCE,
            message: "rate limited".to_string(),
        });
    }
    if !(200..300).contains(&response.status) {
        return Err(Error::Provider {
            provider: YAHOO_SOURCE,
            message: format!("HTTP {}", response.status),
        });
    }
    parse_chart_close(isin, &response.body)
}

fn yahoo_pause() {
    if cfg!(test) {
        return;
    }
    polite_pause(YAHOO_REQUEST_DELAY);
}

/// Daily Yahoo chart URL for one symbol. `period2` is exclusive, so callers
/// pass the day after the last close they want.
pub fn yahoo_daily_history_url(symbol: &str, period1: i64, period2: i64) -> String {
    format!("{YAHOO_CHART_URL}/{symbol}?period1={period1}&period2={period2}&interval=1d")
}

/// Map an OpenFIGI listing onto a Yahoo Finance symbol.
pub fn yahoo_symbol(symbol: &str, exchange: &str) -> String {
    if exchange == YAHOO_LISTING_EXCHANGE || has_yahoo_suffix(symbol) {
        return symbol.to_string();
    }
    let suffix = match exchange {
        "SW" | "SE" | "VX" => ".SW",
        "GY" | "GR" | "GF" => ".DE",
        "GD" => ".DU",
        "NA" => ".AS",
        "LN" | "LI" => ".L",
        "FP" => ".PA",
        "IM" => ".MI",
        "SM" => ".MC",
        "BB" => ".BR",
        "FH" => ".HE",
        "AV" => ".VI",
        "SS" => ".ST",
        "NO" => ".OL",
        "DC" => ".CO",
        "HK" => ".HK",
        "AU" => ".AX",
        "CN" => ".TO",
        "JT" | "JP" => ".T",
        "US" | "UW" | "UN" | "UA" | "UP" | "UQ" | "UR" => "",
        _ => "",
    };
    format!("{symbol}{suffix}")
}

fn has_yahoo_suffix(symbol: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        ".SW", ".DE", ".DU", ".AS", ".L", ".PA", ".MI", ".MC", ".BR", ".HE", ".VI", ".ST", ".OL",
        ".CO", ".HK", ".AX", ".TO", ".T", ".F", ".SG",
    ];
    let upper = symbol.to_ascii_uppercase();
    SUFFIXES.iter().any(|suffix| upper.ends_with(suffix))
}

/// One quote returned by Yahoo Finance search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YahooSearchQuote {
    pub symbol: String,
    pub quote_type: String,
    pub exchange: String,
    pub currency: Option<String>,
}

/// Build the free Yahoo Finance search URL for one ISIN.
pub fn yahoo_search_url(isin: &str) -> String {
    format!("{YAHOO_SEARCH_URL}?q={isin}&quotesCount=12&newsCount=0")
}

/// Parse Yahoo Finance search quotes from a JSON payload.
pub fn parse_search_quotes(body: &str) -> Result<Vec<YahooSearchQuote>> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: YAHOO_SOURCE,
        message: err.to_string(),
    })?;
    let Some(quotes) = value.get("quotes").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut parsed = Vec::new();
    for item in quotes {
        let Some(symbol) = item.get("symbol").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if symbol.is_empty() {
            continue;
        }
        let quote_type = item
            .get("quoteType")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let exchange = item
            .get("exchange")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let currency = item
            .get("currency")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|code| code.len() == 3)
            .map(|code| code.to_ascii_uppercase());
        parsed.push(YahooSearchQuote {
            symbol: symbol.to_string(),
            quote_type,
            exchange,
            currency,
        });
    }
    Ok(parsed)
}

/// Search Yahoo Finance by ISIN and persist the preferred working listing.
pub fn resolve_listing_from_yahoo_search(
    conn: &Connection,
    http: &impl MarketHttp,
    isin: &str,
) -> Result<InstrumentListing> {
    let isin = normalize_isin(isin)?;
    if let Some(existing) = get_listing(conn, &isin)? {
        if listing_is_override(&existing) {
            return Ok(existing);
        }
    }
    let preferred = preferred_currency(conn, &isin)?;
    let quotes = search_isin(http, &isin)?;
    let ranked = rank_search_quotes(&quotes, preferred.as_deref());
    let chosen = ranked.first().ok_or_else(|| Error::Provider {
        provider: YAHOO_SOURCE,
        message: format!("no Yahoo listing for {isin}"),
    })?;
    persist_yahoo_quote(conn, &isin, chosen, preferred.as_deref())
}

fn retry_with_yahoo_search(
    conn: &Connection,
    http: &impl MarketHttp,
    isin: &str,
    failed: &InstrumentListing,
) -> Result<PriceQuote> {
    let preferred = preferred_currency(conn, isin)?;
    let quotes = search_isin(http, isin)?;
    let failed_symbol = yahoo_symbol(&failed.symbol, &failed.exchange);
    for quote in rank_search_quotes(&quotes, preferred.as_deref()) {
        if quote.symbol.eq_ignore_ascii_case(&failed_symbol) {
            continue;
        }
        yahoo_pause();
        match fetch_chart_symbol(http, isin, &quote.symbol) {
            Ok(price) => {
                if !listing_is_override(failed) {
                    let _ = persist_yahoo_quote(conn, isin, &quote, preferred.as_deref());
                }
                return Ok(price);
            }
            Err(_) => continue,
        }
    }
    Err(Error::Provider {
        provider: YAHOO_SOURCE,
        message: format!("Yahoo ISIN search found no live price for {isin}"),
    })
}

/// Search Yahoo Finance by ISIN and return every parsed listing.
pub(crate) fn search_isin(http: &impl MarketHttp, isin: &str) -> Result<Vec<YahooSearchQuote>> {
    let url = yahoo_search_url(isin);
    let response = get_retrying(http, &url)?;
    if response.status == 429 {
        return Err(Error::Provider {
            provider: YAHOO_SOURCE,
            message: "rate limited".to_string(),
        });
    }
    if !(200..300).contains(&response.status) {
        return Err(Error::Provider {
            provider: YAHOO_SOURCE,
            message: format!("HTTP {}", response.status),
        });
    }
    parse_search_quotes(&response.body)
}

fn persist_yahoo_quote(
    conn: &Connection,
    isin: &str,
    quote: &YahooSearchQuote,
    preferred_currency: Option<&str>,
) -> Result<InstrumentListing> {
    let (exchange, symbol) = listing_parts_from_yahoo_symbol(&quote.symbol);
    let currency = quote
        .currency
        .clone()
        .or_else(|| preferred_currency.map(str::to_string))
        .or_else(|| currency_for_exchange(&exchange).map(str::to_string))
        .unwrap_or_else(|| "CHF".to_string());
    upsert_automatic_listing(
        conn,
        isin,
        &exchange,
        &symbol,
        &currency,
        YAHOO_LISTING_SOURCE,
    )
}

fn listing_parts_from_yahoo_symbol(symbol: &str) -> (String, String) {
    const SUFFIXES: &[(&str, &str)] = &[
        (".SW", "SW"),
        (".DE", "GY"),
        (".DU", "GD"),
        (".AS", "NA"),
        (".L", "LN"),
        (".PA", "FP"),
        (".MI", "IM"),
        (".MC", "SM"),
        (".BR", "BB"),
        (".HE", "FH"),
        (".VI", "AV"),
        (".ST", "SS"),
        (".OL", "NO"),
        (".CO", "DC"),
        (".HK", "HK"),
        (".AX", "AU"),
        (".TO", "CN"),
        (".T", "JT"),
    ];
    let upper = symbol.to_ascii_uppercase();
    for (suffix, exchange) in SUFFIXES {
        if let Some(base) = upper.strip_suffix(suffix) {
            if !base.is_empty() {
                return (exchange.to_string(), base.to_string());
            }
        }
    }
    if !upper.contains('.') {
        return ("US".to_string(), upper);
    }
    (YAHOO_LISTING_EXCHANGE.to_string(), symbol.to_string())
}

fn rank_search_quotes(
    quotes: &[YahooSearchQuote],
    preferred_currency: Option<&str>,
) -> Vec<YahooSearchQuote> {
    let mut ranked = quotes.to_vec();
    ranked.sort_by_key(|quote| search_rank(quote, preferred_currency));
    ranked
}

/// Rank Yahoo listings for historical closes. Liquid European venues come first
/// so a frozen primary series can fall back to a healthier chart.
pub(crate) fn rank_history_search_quotes(quotes: &[YahooSearchQuote]) -> Vec<YahooSearchQuote> {
    let mut ranked = quotes.to_vec();
    ranked.sort_by_key(history_search_rank);
    ranked
}

fn history_search_rank(quote: &YahooSearchQuote) -> usize {
    let mut rank = 100usize;
    if matches!(quote.quote_type.as_str(), "ETF" | "MUTUALFUND") {
        rank = rank.saturating_sub(40);
    }
    let symbol = quote.symbol.to_ascii_uppercase();
    const PREFERRED: &[&str] = &[".DE", ".SW", ".L", ".AS", ".PA", ".MI"];
    if let Some(index) = PREFERRED.iter().position(|suffix| symbol.ends_with(suffix)) {
        rank = rank.saturating_sub(20 - index);
    } else if [".MC", ".BR", ".F", ".SG"]
        .iter()
        .any(|suffix| symbol.ends_with(suffix))
    {
        rank = rank.saturating_sub(8);
    }
    rank
}

fn search_rank(quote: &YahooSearchQuote, preferred_currency: Option<&str>) -> usize {
    let mut rank = 100usize;
    if matches!(quote.quote_type.as_str(), "ETF" | "MUTUALFUND") {
        rank = rank.saturating_sub(40);
    }
    if preferred_currency.is_some_and(|code| quote.currency.as_deref() == Some(code)) {
        rank = rank.saturating_sub(30);
    }
    let symbol = quote.symbol.to_ascii_uppercase();
    if symbol.ends_with(".SW") {
        rank = rank.saturating_sub(20);
    } else if [".DE", ".AS", ".L", ".PA", ".MI", ".MC", ".BR", ".F", ".SG"]
        .iter()
        .any(|suffix| symbol.ends_with(suffix))
    {
        rank = rank.saturating_sub(10);
    }
    rank
}

fn preferred_currency(conn: &Connection, isin: &str) -> Result<Option<String>> {
    if let Some(listing) = get_listing(conn, isin)? {
        return Ok(Some(listing.currency));
    }
    let mut latest = None;
    for transaction in list_transactions(conn)? {
        if transaction.isin.as_deref() == Some(isin) {
            latest = Some(transaction.currency);
        }
    }
    Ok(latest)
}

fn should_try_isin_search(err: &Error) -> bool {
    match err {
        Error::MissingPrice { .. } => true,
        Error::Provider { message, .. } => {
            message.contains("HTTP 404") || message.contains("chart result missing")
        }
        _ => false,
    }
}

/// Latest Yahoo price and currency from a chart payload, when present.
pub fn parse_chart_live_quote(body: &str) -> Option<(NaiveDate, Decimal, String)> {
    let value: Value = serde_json::from_str(body).ok()?;
    let result = value.pointer("/chart/result/0")?;
    let currency = result
        .pointer("/meta/currency")
        .and_then(Value::as_str)
        .unwrap_or("");
    let (as_of_date, price) = latest_chart_price(result)?;
    let (price, currency) = major_unit(price, currency).ok()?;
    Some((as_of_date, price, currency))
}

/// The regular market price, or the last daily close when that price is outdated.
///
/// For some listings Yahoo keeps a market price that is months or years old
/// next to current closes. A close without a trade can be in another currency,
/// so it replaces only a price that is much older. The closes of a fund are its
/// published values, even though it never has a trade.
fn latest_chart_price(result: &Value) -> Option<(NaiveDate, Decimal)> {
    let meta = meta_regular_price(result);
    let chart = chart_bars(result);
    let limit = if chart.ends_with_trade || is_fund(result) {
        STALE_CLOSE_DAYS
    } else {
        DEFAULT_MAX_QUOTE_AGE_DAYS
    };
    match (meta, chart.closes.last().copied()) {
        (Some(meta), Some(close)) if (close.0 - meta.0).num_days() > limit => Some(close),
        (Some(meta), _) => Some(meta),
        (None, close) => close,
    }
}

fn is_fund(result: &Value) -> bool {
    result
        .pointer("/meta/instrumentType")
        .and_then(Value::as_str)
        == Some("MUTUALFUND")
}

/// The daily closes of one chart.
#[derive(Default)]
pub(crate) struct ChartBars {
    pub(crate) closes: Vec<(NaiveDate, Decimal)>,
    /// Days whose close was left out as a misprint.
    pub(crate) misprints: Vec<NaiveDate>,
    /// The last close was not printed without a trade.
    ends_with_trade: bool,
}

/// Days of a chart payload whose close is a misprint.
pub(crate) fn parse_chart_misprints(body: &str) -> Vec<NaiveDate> {
    let value: Value = serde_json::from_str(body).unwrap_or_default();
    let result = value.pointer("/chart/result/0");
    result.map(chart_bars).unwrap_or_default().misprints
}

/// The daily closes of a chart, without empty bars and misprints.
///
/// Yahoo prints single closes in another currency, without any trade. A bar
/// without one is left out when it is far away from two neighbors that agree,
/// or when it follows the market price of the last trade and contradicts it.
/// The market price of a fund can lag behind its closes and proves nothing.
pub(crate) fn chart_bars(result: &Value) -> ChartBars {
    let list = |path| result.pointer(path).and_then(Value::as_array);
    let (Some(timestamps), Some(closes)) = (list("/timestamp"), list("/indicators/quote/0/close"))
    else {
        return ChartBars::default();
    };
    let volumes = list("/indicators/quote/0/volume");
    let bars: Vec<(NaiveDate, Decimal, bool)> = timestamps
        .iter()
        .zip(closes)
        .enumerate()
        .filter_map(|(index, (stamp, close))| {
            let day = Utc.timestamp_opt(stamp.as_i64()?, 0).single()?;
            let price = json_decimal(close).ok()?;
            let volume = volumes.and_then(|volumes| volumes.get(index)?.as_i64());
            (price > Decimal::ZERO).then_some((day.date_naive(), price, volume == Some(0)))
        })
        .collect();
    let apart = |left, right, limit| relative_gap(left, right).is_some_and(|gap| gap >= limit);
    let market = meta_regular_price(result).filter(|_| !is_fund(result));
    let mut chart = ChartBars::default();
    for (index, (day, price, untraded)) in bars.iter().copied().enumerate() {
        let before = chart.closes.last().map(|close| close.1);
        let after = bars.get(index + 1).map(|bar| bar.1);
        let between = before.zip(after).is_some_and(|(before, after)| {
            apart(price, before, MISPRINT_GAP)
                && apart(price, after, MISPRINT_GAP)
                && !apart(after, before, NEIGHBOR_GAP)
        });
        let contradicts_market = market.is_some_and(|(market_day, market_price)| {
            (1..=STALE_CLOSE_DAYS).contains(&(day - market_day).num_days())
                && apart(price, market_price, MATERIAL_LIVE_DIVERGENCE)
        });
        if untraded && (between || contradicts_market) {
            chart.misprints.push(day);
        } else {
            chart.closes.push((day, price));
            chart.ends_with_trade = !untraded;
        }
    }
    chart
}

/// Parse Yahoo's latest price from a chart payload.
///
/// `meta.regularMarketPrice` is Yahoo's authoritative latest price for the
/// symbol. When it is present, finite, and positive, that quote is used with
/// `meta.regularMarketTime` converted to a UTC `YYYY-MM-DD` date. A missing
/// timestamp falls back to today's UTC date. The last non-null daily `close`
/// is used when the meta price is absent, invalid, or more than five days older.
pub fn parse_chart_close(isin: &str, body: &str) -> Result<PriceQuote> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: YAHOO_SOURCE,
        message: err.to_string(),
    })?;
    let result = value
        .pointer("/chart/result/0")
        .ok_or_else(|| Error::Provider {
            provider: YAHOO_SOURCE,
            message: "chart result missing".to_string(),
        })?;
    let currency = result
        .pointer("/meta/currency")
        .and_then(Value::as_str)
        .unwrap_or("");
    if let Some((as_of_date, price)) = latest_chart_price(result) {
        return PriceQuote::new(isin, as_of_date, price, currency, YAHOO_SOURCE, Utc::now());
    }
    Err(Error::MissingPrice {
        isin: isin.to_string(),
    })
}

fn meta_regular_price(result: &Value) -> Option<(NaiveDate, Decimal)> {
    let price_value = result.pointer("/meta/regularMarketPrice")?;
    if price_value.is_null() {
        return None;
    }
    let price = json_decimal(price_value).ok()?;
    if price <= Decimal::ZERO {
        return None;
    }
    let as_of_date = result
        .pointer("/meta/regularMarketTime")
        .and_then(Value::as_i64)
        .and_then(|seconds| Utc.timestamp_opt(seconds, 0).single())
        .map(|datetime| datetime.date_naive())
        .unwrap_or_else(|| Utc::now().date_naive());
    Some((as_of_date, price))
}

fn json_decimal(value: &Value) -> Result<Decimal> {
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => {
            return Err(Error::Provider {
                provider: YAHOO_SOURCE,
                message: "close is not a number".to_string(),
            })
        }
    };
    Decimal::from_str(&text).map_err(|_| Error::Data(format!("invalid Yahoo close '{text}'")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;
    use crate::listings::set_manual_listing;

    use crate::storage::open_in_memory;

    fn chart_body() -> String {
        r#"{"chart":{"result":[{"meta":{"currency":"CHF","symbol":"SAMP.SW"},"timestamp":[1717200000,1717286400],"indicators":{"quote":[{"close":[10.5,11.25]}]}}]}}"#.to_string()
    }

    #[test]
    fn a_close_newer_than_the_market_price_wins() {
        let body = |market_time: i64| {
            format!(
                r#"{{"chart":{{"result":[{{"meta":{{"currency":"CHF","regularMarketPrice":140.8,"regularMarketTime":{market_time}}},"timestamp":[1717372800,1717459200],"indicators":{{"quote":[{{"close":[225.1,226.7]}}]}}}}]}}}}"#
            )
        };
        // The market price is from December 2023, the closes from June 2024.
        let old = parse_chart_close("CH0000000001", &body(1701907200)).unwrap();
        assert_eq!(old.price, Decimal::from_str("226.7").unwrap());
        assert_eq!(old.as_of_date.to_string(), "2024-06-04");
        let live = parse_chart_live_quote(&body(1701907200)).unwrap();
        assert_eq!(live.1, Decimal::from_str("226.7").unwrap());
        // On the same day the market price is the newer one.
        let current = parse_chart_close("CH0000000001", &body(1717488000)).unwrap();
        assert_eq!(current.price, Decimal::from_str("140.8").unwrap());
    }

    #[test]
    fn prefers_regular_market_price_when_daily_close_is_stale() {
        let body = r#"{"chart":{"result":[{"meta":{"currency":"CHF","symbol":"SAMP.SW","regularMarketPrice":12.34,"regularMarketTime":1717286400},"timestamp":[1609459200],"indicators":{"quote":[{"close":[1.00],"volume":[0]}]}}]}}"#;
        let quote = parse_chart_close("IE00SYNTH001", body).unwrap();
        assert_eq!(quote.price, Decimal::from_str("12.34").unwrap());
        assert_eq!(
            quote.as_of_date,
            NaiveDate::from_ymd_opt(2024, 6, 2).unwrap()
        );
        assert_eq!(quote.currency, "CHF");
        assert_eq!(quote.source, YAHOO_SOURCE);
    }

    #[test]
    fn falls_back_to_last_daily_close_when_regular_market_price_is_missing() {
        let quote = parse_chart_close("IE00SYNTH001", &chart_body()).unwrap();
        assert_eq!(quote.price, Decimal::from_str("11.25").unwrap());
        assert_eq!(
            quote.as_of_date,
            NaiveDate::from_ymd_opt(2024, 6, 2).unwrap()
        );
        assert_eq!(quote.currency, "CHF");
    }

    #[test]
    fn yahoo_suffixes_cover_common_venues() {
        assert_eq!(yahoo_symbol("SAMP", "SW"), "SAMP.SW");
        assert_eq!(yahoo_symbol("SAMP", "GY"), "SAMP.DE");
        assert_eq!(yahoo_symbol("SAMP", "LN"), "SAMP.L");
        assert_eq!(yahoo_symbol("SAMP", "US"), "SAMP");
        assert_eq!(yahoo_symbol("SAMP", "NA"), "SAMP.AS");
        assert_eq!(yahoo_symbol("SAMP.SW", "YF"), "SAMP.SW");
        assert_eq!(yahoo_symbol("0P00SYNTH.F", "YF"), "0P00SYNTH.F");
    }

    struct MapHttp {
        gets: std::collections::HashMap<String, HttpResponse>,
    }

    impl MarketHttp for MapHttp {
        fn get(&self, url: &str) -> Result<HttpResponse> {
            self.gets.get(url).cloned().ok_or_else(|| Error::Provider {
                provider: "fake",
                message: format!("no stub for {url}"),
            })
        }

        fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse> {
            unreachable!()
        }
    }

    fn search_body() -> String {
        r#"{"quotes":[
            {"symbol":"SAMP.SW","quoteType":"ETF","exchange":"EBS","currency":"CHF"},
            {"symbol":"SAMP.DE","quoteType":"ETF","exchange":"GER","currency":"EUR"}
        ]}"#
        .to_string()
    }

    fn chart_url(symbol: &str) -> String {
        format!("{YAHOO_CHART_URL}/{symbol}?interval=1d&range=5d")
    }

    #[test]
    fn openfigi_miss_falls_back_to_yahoo_isin_search() {
        let conn = open_in_memory().unwrap();
        let mut gets = std::collections::HashMap::new();
        gets.insert(
            yahoo_search_url("IE00SYNTH001"),
            HttpResponse {
                status: 200,
                body: search_body(),
            },
        );
        gets.insert(
            chart_url("SAMP.SW"),
            HttpResponse {
                status: 200,
                body: chart_body(),
            },
        );
        let http = MapHttp { gets };
        let quote = fetch_live_close(&conn, &http, "IE00SYNTH001").unwrap();
        assert_eq!(quote.price, Decimal::from_str("11.25").unwrap());
        let listing = get_listing(&conn, "IE00SYNTH001").unwrap().unwrap();
        assert_eq!(listing.symbol, "SAMP");
        assert_eq!(listing.exchange, "SW");
        assert_eq!(listing.source, YAHOO_LISTING_SOURCE);
    }

    #[test]
    fn yahoo_404_on_openfigi_ticker_retries_isin_search() {
        let conn = open_in_memory().unwrap();
        crate::listings::upsert_listing(
            &conn,
            "IE00SYNTH001",
            "SW",
            "SAMP",
            "CHF",
            crate::listings::OPENFIGI_LISTING_SOURCE,
        )
        .unwrap();
        let mut gets = std::collections::HashMap::new();
        gets.insert(
            chart_url("SAMP.SW"),
            HttpResponse {
                status: 404,
                body: "missing".to_string(),
            },
        );
        gets.insert(
            yahoo_search_url("IE00SYNTH001"),
            HttpResponse {
                status: 200,
                body: r#"{"quotes":[{"symbol":"SAMP.DE","quoteType":"ETF","currency":"EUR"}]}"#
                    .to_string(),
            },
        );
        gets.insert(
            chart_url("SAMP.DE"),
            HttpResponse {
                status: 200,
                body: r#"{"chart":{"result":[{"meta":{"currency":"EUR","symbol":"SAMP.DE"},"timestamp":[1717286400],"indicators":{"quote":[{"close":[12.5]}]}}]}}"#.to_string(),
            },
        );
        let http = MapHttp { gets };
        let quote = fetch_live_close(&conn, &http, "IE00SYNTH001").unwrap();
        assert_eq!(quote.price, Decimal::from_str("12.5").unwrap());
        assert_eq!(quote.currency, "EUR");
        let listing = get_listing(&conn, "IE00SYNTH001").unwrap().unwrap();
        assert_eq!(listing.symbol, "SAMP");
        assert_eq!(listing.exchange, "GY");
        assert_eq!(listing.source, YAHOO_LISTING_SOURCE);
    }

    #[test]
    fn manual_ticker_override_is_never_replaced_by_yahoo_search() {
        let conn = open_in_memory().unwrap();
        set_manual_listing(&conn, "IE00SYNTH001", "SW", "SAMP", "CHF").unwrap();
        let mut gets = std::collections::HashMap::new();
        gets.insert(
            chart_url("SAMP.SW"),
            HttpResponse {
                status: 404,
                body: "missing".to_string(),
            },
        );
        gets.insert(
            yahoo_search_url("IE00SYNTH001"),
            HttpResponse {
                status: 200,
                body: r#"{"quotes":[{"symbol":"SAMP.DE","quoteType":"ETF","currency":"EUR"}]}"#
                    .to_string(),
            },
        );
        gets.insert(
            chart_url("SAMP.DE"),
            HttpResponse {
                status: 200,
                body: r#"{"chart":{"result":[{"meta":{"currency":"EUR","symbol":"SAMP.DE"},"timestamp":[1717286400],"indicators":{"quote":[{"close":[12.5]}]}}]}}"#.to_string(),
            },
        );
        let http = MapHttp { gets };
        let quote = fetch_live_close(&conn, &http, "IE00SYNTH001").unwrap();
        assert_eq!(quote.price, Decimal::from_str("12.5").unwrap());
        let listing = get_listing(&conn, "IE00SYNTH001").unwrap().unwrap();
        assert_eq!(listing.exchange, "SW");
        assert_eq!(listing.symbol, "SAMP");
        assert_eq!(listing.source, "manual");
    }

    #[test]
    fn a_fund_that_never_trades_keeps_its_closes() {
        let bars = |closes: &str| {
            let body = format!(
                r#"{{"timestamp":[1704103200,1704189600,1704276000],
                    "indicators":{{"quote":[{{"close":[{closes}],"volume":[0,0,0]}}]}}}}"#
            );
            chart_bars(&serde_json::from_str(&body).unwrap()).closes
        };
        assert_eq!(bars("100,110,120").len(), 3);
        assert_eq!(bars("100,110,100").len(), 2);
    }

    #[test]
    fn a_lagging_market_price_does_not_remove_fund_values() {
        let chart = |kind: &str| {
            let body = format!(
                r#"{{"meta":{{"currency":"USD","instrumentType":"{kind}",
                        "regularMarketPrice":100,"regularMarketTime":1704103200}},
                    "timestamp":[1704103200,1704189600,1704276000,1704880800],
                    "indicators":{{"quote":[{{"close":[100,103.2,105.4,106],"volume":[0,0,0,0]}}]}}}}"#
            );
            let result = serde_json::from_str(&body).unwrap();
            (
                chart_bars(&result).closes.len(),
                latest_chart_price(&result).unwrap().1,
            )
        };
        assert_eq!(chart("MUTUALFUND"), (4, Decimal::from(106)));
        assert_eq!(chart("ETF"), (2, Decimal::from(100)));
    }
}
