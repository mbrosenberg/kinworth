//! Free fund-price fallbacks used when Yahoo Finance has no usable quote.
//!
//! Yahoo Finance stays the primary source. When it cannot resolve a symbol or
//! returns no live close, the waterfall tries Finanz und Wirtschaft,
//! Swiss Fund Data, then Onvista. Every fallback quote keeps the provider's native currency and is rejected when the quote date is missing
//! or older than [`QuotePolicy::max_age_days`].

use chrono::{NaiveDate, Utc};
use rusqlite::Connection;
use rust_decimal::Decimal;
use serde_json::Value;

use crate::currency::{major_unit, normalize_isin};
use crate::decimal_util::parse_localized_decimal;
use crate::error::{Error, Result};
use crate::http::{get_retrying, MarketHttp};
use crate::listings::get_listing;
use crate::pricing::{upsert_market_price, PriceQuote};
use crate::storage::list_transactions;
use crate::yahoo::{fetch_live_close, YAHOO_REQUEST_DELAY, YAHOO_SOURCE};

/// Source stored for a Finanz und Wirtschaft NAV quote.
pub const FUW_SOURCE: &str = "fuw";
/// Source stored for a Swiss Fund Data NAV quote.
pub const SWISS_FUND_DATA_SOURCE: &str = "swissfunddata";
/// Source stored for an Onvista quote.
pub const ONVISTA_SOURCE: &str = "onvista";

/// Automatic security-price sources written by refresh.
pub const AUTOMATIC_PRICE_SOURCES: &[&str] = &[
    YAHOO_SOURCE,
    FUW_SOURCE,
    SWISS_FUND_DATA_SOURCE,
    ONVISTA_SOURCE,
];

/// Default maximum quote age, in days, for fallback providers.
pub const DEFAULT_MAX_QUOTE_AGE_DAYS: i64 = 45;

/// Largest gap between a NAV and the exchange price of the same fund. Closer
/// than the exchange rate of the euro or the dollar is to one.
const FUW_NAV_TOLERANCE: Decimal = Decimal::from_parts(3, 0, 0, false, 2);
const FUW_FUND_URL: &str = "https://www.fuw.ch/boerse/fonds/x/isin-";
const SWISS_FUND_DATA_SUGGESTIONS_URL: &str =
    "https://www.swissfunddata.ch/sfdpub/api/funds/suggestions";
const SWISS_FUND_DATA_DETAILS_URL: &str = "https://www.swissfunddata.ch/sfdpub/api/funds";
const ONVISTA_SEARCH_URL: &str = "https://www.onvista.de/suche";

/// Freshness window applied to fallback quotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotePolicy {
    /// UTC calendar date used as "today".
    pub today: NaiveDate,
    /// Quotes older than this many days are rejected.
    pub max_age_days: i64,
}

impl QuotePolicy {
    /// Default 45-day window ending on `today`.
    pub fn new(today: NaiveDate) -> Self {
        Self {
            today,
            max_age_days: DEFAULT_MAX_QUOTE_AGE_DAYS,
        }
    }
}

/// Finanz und Wirtschaft fund page. The placeholder slug `x` works for any ISIN.
pub fn fuw_fund_url(isin: &str) -> String {
    format!("{FUW_FUND_URL}{}", isin.to_ascii_lowercase())
}

/// Swiss Fund Data share-class suggestion URL.
pub fn swiss_fund_data_suggestions_url(isin: &str) -> String {
    format!("{SWISS_FUND_DATA_SUGGESTIONS_URL}?q={isin}")
}

/// Swiss Fund Data details URL for one share-class UUID.
pub fn swiss_fund_data_details_url(id: &str) -> String {
    format!("{SWISS_FUND_DATA_DETAILS_URL}/{id}/details")
}

/// Onvista ISIN search URL. The client follows redirects to the fund page.
pub fn onvista_search_url(isin: &str) -> String {
    format!("{ONVISTA_SEARCH_URL}?searchValue={isin}")
}

/// Fetch a live security price and store it.
///
/// Yahoo Finance is tried first. A Yahoo miss walks the free fallback
/// providers. A failed waterfall leaves any previous cache untouched.
pub fn fetch_and_store_security_price(
    conn: &Connection,
    http: &impl MarketHttp,
    isin: &str,
    today: NaiveDate,
    pause: bool,
) -> Result<PriceQuote> {
    fetch_and_store_security_price_with_policy(conn, http, isin, QuotePolicy::new(today), pause)
}

/// Same as [`fetch_and_store_security_price`] with an explicit freshness policy.
pub fn fetch_and_store_security_price_with_policy(
    conn: &Connection,
    http: &impl MarketHttp,
    isin: &str,
    policy: QuotePolicy,
    pause: bool,
) -> Result<PriceQuote> {
    let isin = normalize_isin(isin)?;
    if pause {
        crate::http::polite_pause(YAHOO_REQUEST_DELAY);
    }
    match fetch_live_close(conn, http, &isin) {
        Ok(quote) => upsert_market_price(conn, &quote),
        Err(yahoo_err) => {
            warn_provider(YAHOO_SOURCE, &isin, &yahoo_err);
            match fetch_fallback_quote(conn, http, &isin, policy) {
                Ok(quote) => upsert_market_price(conn, &quote),
                Err(_) => Err(yahoo_err),
            }
        }
    }
}

/// Try the fallback providers in order and return the first fresh native quote.
pub fn fetch_fallback_quote(
    conn: &Connection,
    http: &impl MarketHttp,
    isin: &str,
    policy: QuotePolicy,
) -> Result<PriceQuote> {
    let isin = normalize_isin(isin)?;
    let preferred = preferred_currency(conn, &isin)?;
    let preferred = preferred.as_deref();
    let mut last_error = Error::MissingPrice { isin: isin.clone() };
    for attempt in [
        fetch_fuw as fn(&dyn MarketHttp, &str, Option<&str>, QuotePolicy) -> Result<PriceQuote>,
        fetch_swiss_fund_data,
        fetch_onvista,
    ] {
        match attempt(http, &isin, preferred, policy) {
            Ok(quote) => return Ok(quote),
            Err(err) => {
                warn_provider(provider_name(&err), &isin, &err);
                last_error = err;
            }
        }
    }
    Err(last_error)
}

fn fetch_fuw(
    http: &dyn MarketHttp,
    isin: &str,
    _preferred: Option<&str>,
    policy: QuotePolicy,
) -> Result<PriceQuote> {
    let body = get_ok(http, FUW_SOURCE, &fuw_fund_url(isin))?;
    let quote = parse_fuw_nav(isin, &body)?;
    accept_fresh(quote, policy, FUW_SOURCE)
}

fn fetch_swiss_fund_data(
    http: &dyn MarketHttp,
    isin: &str,
    _preferred: Option<&str>,
    policy: QuotePolicy,
) -> Result<PriceQuote> {
    let suggestions = get_ok(
        http,
        SWISS_FUND_DATA_SOURCE,
        &swiss_fund_data_suggestions_url(isin),
    )?;
    let id = parse_swiss_fund_data_suggestion(isin, &suggestions)?;
    let details = get_ok(
        http,
        SWISS_FUND_DATA_SOURCE,
        &swiss_fund_data_details_url(&id),
    )?;
    let quote = parse_swiss_fund_data_details(isin, &details)?;
    accept_fresh(quote, policy, SWISS_FUND_DATA_SOURCE)
}

fn fetch_onvista(
    http: &dyn MarketHttp,
    isin: &str,
    preferred: Option<&str>,
    policy: QuotePolicy,
) -> Result<PriceQuote> {
    let body = get_ok(http, ONVISTA_SOURCE, &onvista_search_url(isin))?;
    match parse_onvista_quote(isin, &body, preferred) {
        Ok(quote) => accept_fresh(quote, policy, ONVISTA_SOURCE),
        Err(first) => {
            if let Some(url) = onvista_fund_url_from_html(&body, isin) {
                let page = get_ok(http, ONVISTA_SOURCE, &url)?;
                let quote = parse_onvista_quote(isin, &page, preferred)?;
                accept_fresh(quote, policy, ONVISTA_SOURCE)
            } else {
                Err(first)
            }
        }
    }
}

/// Parse a Finanz und Wirtschaft fund page. Uses NAV, never the separate Kurs.
///
/// The page also writes "NAV in CHF" above values in the currency of the fund.
/// The NAV is accepted only when the exchange price beside it, in the same
/// currency, confirms it.
pub fn parse_fuw_nav(isin: &str, html: &str) -> Result<PriceQuote> {
    let decoded = decode_html(html);
    let (currency, price) = labelled_price(&decoded, "NAV in ")
        .ok_or_else(|| provider_message(FUW_SOURCE, "NAV missing"))?;
    let confirmed = labelled_price(&decoded, "Kurs SIX").is_some_and(|(quoted_in, quoted)| {
        quoted_in == currency && (price - quoted).abs() <= quoted * FUW_NAV_TOLERANCE
    });
    if !confirmed {
        return Err(provider_message(
            FUW_SOURCE,
            format!("NAV labelled {currency} is not confirmed by an exchange price"),
        ));
    }
    let date_at = decoded
        .find("Kursdaten")
        .ok_or_else(|| provider_message(FUW_SOURCE, "Kursdaten missing"))?;
    let as_of = first_dmy_date(&decoded[date_at..])
        .ok_or_else(|| provider_message(FUW_SOURCE, "Kursdaten date missing"))?;
    PriceQuote::new(isin, as_of, price, &currency, FUW_SOURCE, Utc::now())
}

/// Forget the NAVs of exactly 1.
///
/// Earlier builds read a digit of the page's markup instead of the value.
pub(crate) fn forget_misread_nav(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM market_prices WHERE source = ?1 AND price = '1'",
        [FUW_SOURCE],
    )?;
    Ok(())
}

/// Currency and value of `<dt>{label} … in XXX</dt><dd …>value</dd>`.
fn labelled_price(html: &str, label: &str) -> Option<(String, Decimal)> {
    let row = &html[html.find(label)?..];
    let (term, rest) = row.split_once("</dt>")?;
    let currency = term.rsplit_once("in ")?.1.trim();
    if currency.len() != 3 || !currency.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return None;
    }
    let (_, value) = rest.split_once("<dd")?.1.split_once('>')?;
    let text = first_price_after(value.split('<').next()?)?;
    let price = parse_swiss_decimal(&text, FUW_SOURCE).ok()?;
    Some((currency.to_ascii_uppercase(), price))
}

/// Match a Swiss Fund Data suggestion to `isin` and return the share-class UUID.
pub fn parse_swiss_fund_data_suggestion(isin: &str, body: &str) -> Result<String> {
    let value: Value =
        serde_json::from_str(body).map_err(|err| provider_error(SWISS_FUND_DATA_SOURCE, err))?;
    let wanted = isin.trim().to_ascii_uppercase();
    let groups = value.get("groups").unwrap_or(&value);
    for key in ["shareClasses", "funds"] {
        if let Some(rows) = groups.get(key).and_then(Value::as_array) {
            if let Some(id) = matching_share_class_id(rows, &wanted) {
                return Ok(id);
            }
        }
    }
    if let Some(rows) = value.as_array() {
        if let Some(id) = matching_share_class_id(rows, &wanted) {
            return Ok(id);
        }
    }
    Err(provider_message(
        SWISS_FUND_DATA_SOURCE,
        format!("no share class for {wanted}"),
    ))
}

/// Parse Swiss Fund Data details JSON. Restricted funds are skipped.
pub fn parse_swiss_fund_data_details(isin: &str, body: &str) -> Result<PriceQuote> {
    let value: Value =
        serde_json::from_str(body).map_err(|err| provider_error(SWISS_FUND_DATA_SOURCE, err))?;
    if value
        .get("isAccessRestricted")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(provider_message(
            SWISS_FUND_DATA_SOURCE,
            "fund access is restricted",
        ));
    }
    let nav = value
        .pointer("/priceData/nav")
        .ok_or_else(|| provider_message(SWISS_FUND_DATA_SOURCE, "NAV missing"))?;
    let price = json_decimal(nav.get("value"), SWISS_FUND_DATA_SOURCE)?;
    let as_of = parse_provider_date(
        nav.get("referenceDate").and_then(Value::as_str),
        SWISS_FUND_DATA_SOURCE,
    )?;
    let currency = value
        .pointer("/staticData/shareClassCurrency")
        .and_then(Value::as_str)
        .ok_or_else(|| provider_message(SWISS_FUND_DATA_SOURCE, "share class currency missing"))?;
    PriceQuote::new(
        isin,
        as_of,
        price,
        currency,
        SWISS_FUND_DATA_SOURCE,
        Utc::now(),
    )
}

/// Parse Onvista `__NEXT_DATA__` and pick a quote in the preferred currency.
pub fn parse_onvista_quote(
    isin: &str,
    html: &str,
    preferred_currency: Option<&str>,
) -> Result<PriceQuote> {
    let json = extract_next_data(html)
        .ok_or_else(|| provider_message(ONVISTA_SOURCE, "__NEXT_DATA__ missing"))?;
    let value: Value =
        serde_json::from_str(json).map_err(|err| provider_error(ONVISTA_SOURCE, err))?;
    let snapshot = find_snapshot(&value)
        .ok_or_else(|| provider_message(ONVISTA_SOURCE, "fund snapshot missing"))?;
    let quotes = quote_entries(snapshot);
    let preferred = preferred_currency
        .map(str::trim)
        .filter(|code| code.len() == 3)
        .map(|code| code.to_ascii_uppercase());
    if let Some(code) = preferred.as_deref() {
        if let Some(quote) = quotes
            .iter()
            .find_map(|entry| onvista_entry(isin, entry, Some(code)))
        {
            return Ok(quote);
        }
    }
    if let Some(primary) = snapshot.get("quote") {
        if let Some(quote) = onvista_entry(isin, primary, None) {
            return Ok(quote);
        }
    }
    quotes
        .iter()
        .find_map(|entry| onvista_entry(isin, entry, None))
        .ok_or_else(|| provider_message(ONVISTA_SOURCE, "no usable quoteList entry"))
}

fn matching_share_class_id(rows: &[Value], isin: &str) -> Option<String> {
    let mut fallback = None;
    for row in rows {
        let row_isin = row
            .get("shareClassIsin")
            .or_else(|| row.get("isin"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        if row_isin != isin {
            continue;
        }
        let Some(id) = row.get("id").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let active = row
            .get("shareClassLifecycle")
            .and_then(Value::as_str)
            .is_none_or(|status| status.eq_ignore_ascii_case("ACTIVE"));
        if active {
            return Some(id.to_string());
        }
        if fallback.is_none() {
            fallback = Some(id.to_string());
        }
    }
    fallback
}

fn onvista_entry(isin: &str, entry: &Value, required_currency: Option<&str>) -> Option<PriceQuote> {
    let price = json_decimal(entry.get("last"), ONVISTA_SOURCE).ok()?;
    let code = entry.get("isoCurrency").and_then(Value::as_str)?;
    let (price, currency) = major_unit(price, code).ok()?;
    if let Some(required) = required_currency {
        if !currency.eq_ignore_ascii_case(required) {
            return None;
        }
    }
    let as_of = parse_provider_date(
        entry.get("datetimeLast").and_then(Value::as_str),
        ONVISTA_SOURCE,
    )
    .ok()?;
    PriceQuote::new(isin, as_of, price, &currency, ONVISTA_SOURCE, Utc::now()).ok()
}

fn quote_entries(snapshot: &Value) -> Vec<&Value> {
    match snapshot.get("quoteList") {
        Some(Value::Array(rows)) => rows.iter().collect(),
        Some(Value::Object(map)) => map
            .get("list")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn find_snapshot(value: &Value) -> Option<&Value> {
    if value.get("quoteList").is_some() || value.get("quote").is_some() {
        return Some(value);
    }
    match value {
        Value::Object(map) => map.values().find_map(find_snapshot),
        Value::Array(rows) => rows.iter().find_map(find_snapshot),
        _ => None,
    }
}

fn extract_next_data(html: &str) -> Option<&str> {
    let marker = html.find("__NEXT_DATA__")?;
    let after = &html[marker..];
    let start = after.find('>')? + 1;
    let json = &after[start..];
    let end = json.find("</script>")?;
    Some(json[..end].trim())
}

fn onvista_fund_url_from_html(html: &str, isin: &str) -> Option<String> {
    let needle = isin.to_ascii_lowercase();
    for prefix in [
        "https://www.onvista.de/fonds/",
        "https://www.onvista.de/etf/",
    ] {
        if let Some(at) = html.to_ascii_lowercase().find(prefix) {
            let rest = &html[at..];
            let end = rest
                .find(|ch: char| ch == '"' || ch == '\'' || ch.is_whitespace())
                .unwrap_or(rest.len());
            let url = &rest[..end];
            if url.to_ascii_lowercase().contains(&needle) {
                return Some(url.to_string());
            }
        }
    }
    None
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

fn accept_fresh(
    quote: PriceQuote,
    policy: QuotePolicy,
    provider: &'static str,
) -> Result<PriceQuote> {
    let age = policy
        .today
        .signed_duration_since(quote.as_of_date)
        .num_days();
    if age > policy.max_age_days {
        return Err(provider_message(
            provider,
            format!(
                "quote dated {} is older than {} days",
                quote.as_of_date, policy.max_age_days
            ),
        ));
    }
    Ok(quote)
}

fn get_ok(http: &dyn MarketHttp, provider: &'static str, url: &str) -> Result<String> {
    let response = get_retrying(http, url)?;
    if !(200..300).contains(&response.status) {
        return Err(provider_message(
            provider,
            format!("HTTP {}", response.status),
        ));
    }
    Ok(response.body)
}

fn json_decimal(value: Option<&Value>, provider: &'static str) -> Result<Decimal> {
    let Some(value) = value else {
        return Err(provider_message(provider, "price missing"));
    };
    if value.is_null() {
        return Err(provider_message(provider, "price missing"));
    }
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => return Err(provider_message(provider, "price is not a number")),
    };
    parse_swiss_decimal(&text, provider)
}

fn parse_swiss_decimal(raw: &str, provider: &'static str) -> Result<Decimal> {
    let price = parse_localized_decimal(raw)
        .ok_or_else(|| provider_message(provider, format!("invalid price '{raw}'")))?;
    if price <= Decimal::ZERO {
        return Err(provider_message(provider, "price must be positive"));
    }
    Ok(price)
}

fn parse_provider_date(raw: Option<&str>, provider: &'static str) -> Result<NaiveDate> {
    let Some(raw) = raw.map(str::trim).filter(|text| !text.is_empty()) else {
        return Err(provider_message(provider, "quote date missing"));
    };
    if let Ok(date) = NaiveDate::parse_from_str(raw.get(..10).unwrap_or(raw), "%Y-%m-%d") {
        return Ok(date);
    }
    if let Some(date) = first_dmy_date(raw) {
        return Ok(date);
    }
    if let Some(inner) = raw
        .strip_prefix("/Date(")
        .and_then(|text| text.split(')').next())
    {
        let millis: i64 = inner
            .split(['+', '-'])
            .next()
            .unwrap_or("")
            .parse()
            .map_err(|_| provider_message(provider, format!("invalid quote date '{raw}'")))?;
        if let Some(datetime) = chrono::DateTime::from_timestamp_millis(millis) {
            return Ok(datetime.date_naive());
        }
    }
    Err(provider_message(
        provider,
        format!("invalid quote date '{raw}'"),
    ))
}

fn first_dmy_date(text: &str) -> Option<NaiveDate> {
    text.as_bytes()
        .windows(10)
        .filter(|window| window[2] == b'.' && window[5] == b'.')
        .filter_map(|window| std::str::from_utf8(window).ok())
        .find_map(|window| NaiveDate::parse_from_str(window, "%d.%m.%Y").ok())
}

fn first_price_after(text: &str) -> Option<String> {
    let mut started = false;
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            started = true;
            out.push(ch);
            continue;
        }
        if started && matches!(ch, '.' | '\'' | '\u{2019}' | ',' | ' ' | '\u{00a0}') {
            out.push(ch);
            continue;
        }
        if started {
            break;
        }
    }
    let trimmed = out
        .trim_matches(|ch: char| matches!(ch, '.' | '\'' | '\u{2019}' | ',' | ' ' | '\u{00a0}'))
        .to_string();
    if trimmed.chars().any(|ch| ch.is_ascii_digit()) {
        Some(trimmed)
    } else {
        None
    }
}

fn decode_html(html: &str) -> String {
    html.replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .replace("&amp;", "&")
}

fn provider_error(provider: &'static str, err: impl ToString) -> Error {
    provider_message(provider, err.to_string())
}

fn provider_message(provider: &'static str, message: impl Into<String>) -> Error {
    Error::Provider {
        provider,
        message: message.into(),
    }
}

fn provider_name(err: &Error) -> &'static str {
    match err {
        Error::Provider { provider, .. } => provider,
        _ => "fund",
    }
}

fn warn_provider(provider: &str, isin: &str, err: &Error) {
    eprintln!("warning: {provider} quote failed for {isin}: {err}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;
    use crate::listings::set_manual_listing;
    use crate::pricing::list_market_prices;
    use crate::storage::open_in_memory;
    use std::collections::HashMap;
    use std::str::FromStr;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }

    fn policy() -> QuotePolicy {
        QuotePolicy::new(today())
    }

    #[test]
    fn finds_a_date_between_accented_characters() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 18);
        assert_eq!(first_dmy_date("Kurs für März – 18.12.2026 é"), day);
        assert_eq!(first_dmy_date("ä.ö.üüü"), None);
    }

    #[test]
    fn fuw_reads_nav_not_kurs_and_swiss_thousands() {
        let html = r#"
            <span>Kursdaten</span><span>18.12.2026</span>
            <dt>Kurs SIX Swiss Exchange in CHF</dt><dd>11&#39;126.00</dd>
            <dt>NAV in CHF</dt><dd>10&#39;960.02</dd>
        "#;
        let quote = parse_fuw_nav("CH0000000001", html).unwrap();
        assert_eq!(quote.price, Decimal::from_str("10960.02").unwrap());
        assert_eq!(quote.currency, "CHF");
        assert_eq!(
            quote.as_of_date,
            NaiveDate::from_ymd_opt(2026, 12, 18).unwrap()
        );
        assert_eq!(quote.source, FUW_SOURCE);
    }

    #[test]
    fn fuw_reads_usd_nav() {
        let html = fuw_html("88.10", "USD", "17.12.2026");
        let quote = parse_fuw_nav("IE0000000001", &html).unwrap();
        assert_eq!(quote.currency, "USD");
        assert_eq!(quote.price, Decimal::from_str("88.10").unwrap());
    }

    #[test]
    fn fuw_rejects_a_nav_that_the_exchange_price_does_not_confirm() {
        let page = |quoted_in: &str, quoted: &str, nav: &str| {
            format!(
                r#"<span>Kursdaten</span><span>17.12.2026</span><dt>Kurs SIX Swiss Exchange in {quoted_in}</dt><dd>{quoted}</dd><dt>NAV in CHF</dt><dd>{nav}</dd>"#
            )
        };
        let price = |html: String| parse_fuw_nav("IE0000000001", &html).map(|quote| quote.price);
        assert!(price(page("CHF", "100.00", "100.50")).is_ok());
        // A value in dollars or euros below a label that says CHF.
        assert!(price(page("CHF", "100.00", "115.00")).is_err());
        assert!(price(page("CHF", "100.00", "108.20")).is_err());
        assert!(price(page("JPY", "33&#39;235.00", "31&#39;361.96")).is_err());
        let alone =
            r#"<span>Kursdaten</span><span>17.12.2026</span><dt>NAV in CHF</dt><dd>88.10</dd>"#;
        assert!(price(alone.to_string()).is_err());
    }

    #[test]
    fn fuw_rejects_a_page_without_nav() {
        let html = r#"<span>Kursdaten</span><span>17.12.2026</span><dt>Kurs</dt><dd>10.00</dd>"#;
        assert!(parse_fuw_nav("CH0000000001", html).is_err());
    }

    #[test]
    fn swiss_fund_data_matches_the_share_class_isin() {
        let body = r#"{"groups":{"shareClasses":[
            {"id":"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa","shareClassIsin":"CH0000000002","shareClassLifecycle":"ACTIVE"},
            {"id":"bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb","shareClassIsin":"CH0000000001","shareClassLifecycle":"ACTIVE"}
        ],"funds":[]}}"#;
        let id = parse_swiss_fund_data_suggestion("CH0000000001", body).unwrap();
        assert_eq!(id, "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb");
    }

    #[test]
    fn swiss_fund_data_reads_nav_and_native_currency() {
        let body = r#"{
            "isAccessRestricted": false,
            "priceData": {"nav": {"value": 10.3035, "referenceDate": "2026-12-17"}},
            "staticData": {"shareClassCurrency": "CHF"}
        }"#;
        let quote = parse_swiss_fund_data_details("CH0000000001", body).unwrap();
        assert_eq!(quote.price, Decimal::from_str("10.3035").unwrap());
        assert_eq!(quote.currency, "CHF");
        assert_eq!(quote.source, SWISS_FUND_DATA_SOURCE);
    }

    #[test]
    fn swiss_fund_data_skips_restricted_funds_and_missing_nav() {
        let restricted = r#"{
            "isAccessRestricted": true,
            "priceData": {"nav": {"value": 10.3, "referenceDate": "2026-12-17"}},
            "staticData": {"shareClassCurrency": "CHF"}
        }"#;
        assert!(parse_swiss_fund_data_details("CH0000000001", restricted).is_err());
        let missing = r#"{
            "isAccessRestricted": false,
            "priceData": {},
            "staticData": {"shareClassCurrency": "CHF"}
        }"#;
        assert!(parse_swiss_fund_data_details("CH0000000001", missing).is_err());
    }

    #[test]
    fn onvista_prefers_the_requested_currency() {
        let html = onvista_html(
            r#"{"isoCurrency":"EUR","last":11816.43,"datetimeLast":"2026-12-17T07:00:00.000+00:00"}"#,
            r#"[
                {"isoCurrency":"CHF","last":10996.12,"datetimeLast":"2026-12-17T07:00:00.000+00:00"},
                {"isoCurrency":"EUR","last":11816.43,"datetimeLast":"2026-12-17T07:00:00.000+00:00"}
            ]"#,
        );
        let chf = parse_onvista_quote("CH0000000001", &html, Some("CHF")).unwrap();
        assert_eq!(chf.currency, "CHF");
        assert_eq!(chf.price, Decimal::from_str("10996.12").unwrap());
        let primary = parse_onvista_quote("CH0000000001", &html, None).unwrap();
        assert_eq!(primary.currency, "EUR");
    }

    #[test]
    fn onvista_rejects_missing_next_data() {
        assert!(parse_onvista_quote("CH0000000001", "<html></html>", None).is_err());
    }

    #[test]
    fn stale_fallback_quotes_are_rejected() {
        let quote = PriceQuote::new(
            "CH0000000001",
            NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
            Decimal::from_str("10").unwrap(),
            "CHF",
            FUW_SOURCE,
            Utc::now(),
        )
        .unwrap();
        let err = accept_fresh(quote, policy(), FUW_SOURCE).unwrap_err();
        assert!(err.to_string().contains("older than 45 days"));
        let fresh = PriceQuote::new(
            "CH0000000001",
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            Decimal::from_str("10").unwrap(),
            "CHF",
            FUW_SOURCE,
            Utc::now(),
        )
        .unwrap();
        assert!(accept_fresh(fresh, policy(), FUW_SOURCE).is_ok());
        let custom = QuotePolicy {
            max_age_days: 10,
            ..policy()
        };
        let borderline = PriceQuote::new(
            "CH0000000001",
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            Decimal::from_str("10").unwrap(),
            "CHF",
            FUW_SOURCE,
            Utc::now(),
        )
        .unwrap();
        assert!(accept_fresh(borderline, custom, FUW_SOURCE).is_err());
    }

    struct MapHttp {
        gets: HashMap<String, HttpResponse>,
    }

    impl MarketHttp for MapHttp {
        fn get(&self, url: &str) -> Result<HttpResponse> {
            self.gets.get(url).cloned().ok_or_else(|| Error::Provider {
                provider: "http",
                message: format!("offline {url}"),
            })
        }

        fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse> {
            Ok(HttpResponse {
                status: 200,
                body: r#"[{"warning":"No identifier found."}]"#.to_string(),
            })
        }
    }

    fn fuw_html(nav: &str, currency: &str, date: &str) -> String {
        format!(
            r#"<span>Kursdaten</span><span>{date}</span><dt class="_key_1f89h_28">Kurs SIX Swiss Exchange in {currency}</dt><dd class="_value_1f89h_36">{nav}</dd><dt class="_key_1f89h_28">NAV in {currency}</dt><dd class="_value_1f89h_36">{nav}</dd>"#
        )
    }

    fn sfd_suggestion(isin: &str, id: &str) -> String {
        format!(
            r#"{{"groups":{{"shareClasses":[{{"id":"{id}","shareClassIsin":"{isin}","shareClassLifecycle":"ACTIVE"}}]}}}}"#
        )
    }

    fn sfd_details(price: &str, currency: &str, date: &str, restricted: bool) -> String {
        format!(
            r#"{{"isAccessRestricted":{restricted},"priceData":{{"nav":{{"value":{price},"referenceDate":"{date}"}}}},"staticData":{{"shareClassCurrency":"{currency}"}}}}"#
        )
    }

    fn onvista_html(primary: &str, list: &str) -> String {
        format!(
            "<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{{\"props\":{{\"pageProps\":{{\"data\":{{\"snapshot\":{{\"quote\":{primary},\"quoteList\":{{\"list\":{list}}}}}}}}}}}}}</script></html>"
        )
    }

    fn yahoo_miss_http(extra: HashMap<String, HttpResponse>) -> MapHttp {
        let mut gets = extra;
        gets.entry(crate::yahoo::yahoo_search_url("CH0000000001"))
            .or_insert(HttpResponse {
                status: 200,
                body: r#"{"quotes":[]}"#.to_string(),
            });
        gets.entry(crate::yahoo::yahoo_search_url("IE0000000001"))
            .or_insert(HttpResponse {
                status: 200,
                body: r#"{"quotes":[]}"#.to_string(),
            });
        MapHttp { gets }
    }

    #[test]
    fn yahoo_failure_falls_through_to_fuw() {
        let conn = open_in_memory().unwrap();
        let mut gets = HashMap::new();
        gets.insert(
            fuw_fund_url("IE0000000001"),
            HttpResponse {
                status: 200,
                body: fuw_html("139.07", "USD", "18.12.2026"),
            },
        );
        let http = yahoo_miss_http(gets);
        let quote = fetch_and_store_security_price_with_policy(
            &conn,
            &http,
            "IE0000000001",
            policy(),
            false,
        )
        .unwrap();
        assert_eq!(quote.source, FUW_SOURCE);
        assert_eq!(quote.currency, "USD");
        assert_eq!(quote.price, Decimal::from_str("139.07").unwrap());
        let stored = list_market_prices(&conn, Some("IE0000000001")).unwrap();
        assert_eq!(stored[0].source, FUW_SOURCE);
        assert_eq!(stored[0].currency, "USD");
    }

    #[test]
    fn stale_quote_falls_through_to_the_next_provider() {
        let conn = open_in_memory().unwrap();
        let id = "cccccccc-cccc-cccc-cccc-cccccccccccc";
        let mut gets = HashMap::new();
        gets.insert(
            fuw_fund_url("CH0000000001"),
            HttpResponse {
                status: 200,
                body: fuw_html("10.00", "CHF", "01.09.2026"),
            },
        );
        gets.insert(
            swiss_fund_data_suggestions_url("CH0000000001"),
            HttpResponse {
                status: 200,
                body: sfd_suggestion("CH0000000001", id),
            },
        );
        gets.insert(
            swiss_fund_data_details_url(id),
            HttpResponse {
                status: 200,
                body: sfd_details("11.25", "CHF", "2026-12-18", false),
            },
        );
        let http = yahoo_miss_http(gets);
        let quote = fetch_and_store_security_price_with_policy(
            &conn,
            &http,
            "CH0000000001",
            policy(),
            false,
        )
        .unwrap();
        assert_eq!(quote.source, SWISS_FUND_DATA_SOURCE);
        assert_eq!(quote.price, Decimal::from_str("11.25").unwrap());
    }

    #[test]
    fn swiss_fund_data_and_onvista_complete_the_waterfall() {
        let conn = open_in_memory().unwrap();
        set_manual_listing(&conn, "CH0000000001", "SW", "SAMP", "CHF").unwrap();
        let id = "cccccccc-cccc-cccc-cccc-cccccccccccc";
        let mut gets = HashMap::new();
        gets.insert(
            fuw_fund_url("CH0000000001"),
            HttpResponse {
                status: 404,
                body: "missing".to_string(),
            },
        );
        gets.insert(
            swiss_fund_data_suggestions_url("CH0000000001"),
            HttpResponse {
                status: 200,
                body: sfd_suggestion("CH0000000001", id),
            },
        );
        gets.insert(
            swiss_fund_data_details_url(id),
            HttpResponse {
                status: 200,
                body: sfd_details("10.50", "CHF", "2026-12-18", false),
            },
        );
        let http = yahoo_miss_http(gets);
        let quote = fetch_fallback_quote(&conn, &http, "CH0000000001", policy()).unwrap();
        assert_eq!(quote.source, SWISS_FUND_DATA_SOURCE);

        let mut onvista_gets = HashMap::new();
        onvista_gets.insert(
            fuw_fund_url("CH0000000001"),
            HttpResponse {
                status: 429,
                body: "slow".to_string(),
            },
        );
        onvista_gets.insert(
            swiss_fund_data_suggestions_url("CH0000000001"),
            HttpResponse {
                status: 200,
                body: sfd_suggestion("CH0000000001", id),
            },
        );
        onvista_gets.insert(
            swiss_fund_data_details_url(id),
            HttpResponse {
                status: 200,
                body: sfd_details("10.50", "CHF", "2026-12-18", true),
            },
        );
        onvista_gets.insert(
            onvista_search_url("CH0000000001"),
            HttpResponse {
                status: 200,
                body: onvista_html(
                    r#"{"isoCurrency":"EUR","last":12.0,"datetimeLast":"2026-12-18T07:00:00.000+00:00"}"#,
                    r#"[{"isoCurrency":"CHF","last":11.1,"datetimeLast":"2026-12-18T07:00:00.000+00:00"}]"#,
                ),
            },
        );
        let http = yahoo_miss_http(onvista_gets);
        let quote = fetch_fallback_quote(&conn, &http, "CH0000000001", policy()).unwrap();
        assert_eq!(quote.source, ONVISTA_SOURCE);
        assert_eq!(quote.currency, "CHF");
        assert_eq!(quote.price, Decimal::from_str("11.1").unwrap());
    }

    #[test]
    fn yahoo_success_does_not_call_fallbacks() {
        let conn = open_in_memory().unwrap();
        set_manual_listing(&conn, "IE0000000001", "SW", "SAMP", "CHF").unwrap();
        let mut gets = HashMap::new();
        gets.insert(
            "https://query1.finance.yahoo.com/v8/finance/chart/SAMP.SW?interval=1d&range=5d"
                .to_string(),
            HttpResponse {
                status: 200,
                body: r#"{"chart":{"result":[{"meta":{"currency":"CHF","symbol":"SAMP.SW","regularMarketPrice":12.34,"regularMarketTime":1797552000},"timestamp":[1797552000],"indicators":{"quote":[{"close":[12.34]}]}}]}}"#.to_string(),
            },
        );
        let http = MapHttp { gets };
        let quote = fetch_and_store_security_price_with_policy(
            &conn,
            &http,
            "IE0000000001",
            policy(),
            false,
        )
        .unwrap();
        assert_eq!(quote.source, YAHOO_SOURCE);
        assert_eq!(quote.price, Decimal::from_str("12.34").unwrap());
    }

    #[test]
    fn a_decimal_comma_is_not_a_grouping_mark() {
        let price = |raw: &str| parse_swiss_decimal(raw, FUW_SOURCE).unwrap().to_string();
        assert_eq!(price("12,50"), "12.50");
        assert_eq!(price("1'234.50"), "1234.50");
        assert_eq!(price("1,234.50"), "1234.50");
    }
}
