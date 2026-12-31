//! On-demand refresh of listings, daily closes, and FX rates.
//!
//! Nothing here runs on a timer. Callers invoke [`refresh_market_data`] from
//! the CLI or the HTTP server. Failures keep the previous cache.
//!
//! An instrument with a manual price override is left alone: no listing
//! lookup, no quote fetch, and no failure report. It counts as skipped until
//! the override is cleared.
//!
//! A [`RefreshMode::Scheduled`] run also skips every instrument that already
//! has an automatic price from today. A run the user asks for fetches it again.
//!
//! The network calls are slow. The server runs a refresh on a connection of
//! its own, so the connection that serves requests is never held across them.

use std::collections::BTreeSet;

use chrono::NaiveDate;
use rusqlite::Connection;

use crate::cash::list_account_cash;
use crate::cashflow::{list_member_incomes, list_recurring_expenses};
use crate::crypto::list_crypto_holdings;
use crate::crypto_price::{
    fetch_and_store_crypto_price, held_crypto_symbols, AUTOMATIC_CRYPTO_SOURCES,
};
use crate::currency::crypto_instrument_id;
use crate::db_util::parse_date;
use crate::error::Result;
use crate::fund_price::{
    fetch_and_store_security_price, AUTOMATIC_PRICE_SOURCES, FUW_SOURCE, ONVISTA_SOURCE,
    SWISS_FUND_DATA_SOURCE,
};
use crate::fx_provider::EcbFxProvider;
use crate::historical_market::has_history;
use crate::http::MarketHttp;
use crate::listings::{get_listing, list_listings};
use crate::manual::list_manual_items;
use crate::openfigi::resolve_listings;
use crate::pricing::{
    latest_fx_date, latest_price_date, list_market_prices, manual_price_override, upsert_fx_rate,
    FxRateProvider,
};
use crate::settings::get_base_currency;
use crate::storage::{list_positions, list_transactions};
use crate::yahoo::resolve_listing_from_yahoo_search;

/// Who asked for a refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshMode {
    /// The user. Every price is fetched again.
    Explicit,
    /// The scheduler. Prices of today are kept, to spare the providers.
    Scheduled,
}

/// One instrument that could not be priced during refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshFailure {
    pub instrument: String,
    pub reason: String,
}

/// Compact freshness snapshot of cached quotes and FX rates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketFreshness {
    pub last_market_refresh_at: Option<String>,
    pub cached_quote_count: u64,
    pub fallback_quote_count: u64,
    pub missing_historical_count: u64,
}

/// Outcome of one on-demand refresh. Counts never include invented quotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshReport {
    pub listings_resolved: u64,
    pub prices_updated: u64,
    pub prices_skipped: u64,
    pub prices_failed: u64,
    pub crypto_updated: u64,
    pub crypto_skipped: u64,
    pub crypto_failed: u64,
    pub fx_updated: u64,
    pub fx_failed: u64,
    pub prices_as_of: Option<NaiveDate>,
    pub fx_as_of: Option<NaiveDate>,
    pub failed_prices: Vec<RefreshFailure>,
    pub failed_crypto: Vec<RefreshFailure>,
    pub fx_ok: bool,
    pub fx_error: Option<String>,
}

/// Resolve missing listings, fetch daily closes, then fetch needed FX pairs.
pub fn refresh_market_data(
    conn: &Connection,
    http: &impl MarketHttp,
    mode: RefreshMode,
) -> Result<RefreshReport> {
    let today = crate::settings::snapshot_today(conn)?;
    let aliases = crate::isin_alias::alias_map(conn)?;
    let retired = crate::isin_alias::aliased_from_isins(conn)?;
    crate::fund_price::forget_misread_nav(conn)?;
    let mut isins = BTreeSet::new();
    for position in list_positions(conn)? {
        if position.shares.is_zero() {
            continue;
        }
        let canonical = crate::isin_alias::resolve_isin(&position.isin, &aliases)
            .unwrap_or_else(|_| position.isin.clone());
        if retired.contains(&canonical) {
            continue;
        }
        isins.insert(canonical);
    }
    let mut prices_skipped = 0u64;
    let mut isin_list: Vec<String> = Vec::new();
    for isin in isins {
        if manual_price_override(conn, &isin)?.is_some() {
            prices_skipped += 1;
        } else {
            isin_list.push(isin);
        }
    }
    let before = list_listings(conn)?.len() as u64;
    let _ = resolve_listings(conn, http, &isin_list);
    for isin in &isin_list {
        if get_listing(conn, isin)?.is_none() {
            let _ = resolve_listing_from_yahoo_search(conn, http, isin);
        }
    }
    let listings_resolved = (list_listings(conn)?.len() as u64).saturating_sub(before);

    let mut prices_updated = 0u64;
    let mut prices_failed = 0u64;
    let mut failed_prices = Vec::new();
    for (index, isin) in isin_list.iter().enumerate() {
        if mode == RefreshMode::Scheduled
            && priced_today(conn, isin, today, AUTOMATIC_PRICE_SOURCES)?
        {
            prices_skipped += 1;
            continue;
        }
        let pause = index > 0;
        match fetch_and_store_security_price(conn, http, isin, today, pause) {
            Ok(_) => prices_updated += 1,
            Err(err) => {
                prices_failed += 1;
                failed_prices.push(RefreshFailure {
                    instrument: isin.clone(),
                    reason: concise_reason(&err),
                });
            }
        }
    }

    let mut crypto_updated = 0u64;
    let mut crypto_skipped = 0u64;
    let mut crypto_failed = 0u64;
    let mut failed_crypto = Vec::new();
    for holding in held_crypto_symbols(conn)? {
        let instrument = crypto_instrument_id(&holding.symbol)?;
        if manual_price_override(conn, &instrument)?.is_some() {
            crypto_skipped += 1;
            continue;
        }
        if mode == RefreshMode::Scheduled
            && priced_today(conn, &instrument, today, AUTOMATIC_CRYPTO_SOURCES)?
        {
            crypto_skipped += 1;
            continue;
        }
        match fetch_and_store_crypto_price(conn, http, &holding, today) {
            Ok(_) => crypto_updated += 1,
            Err(err) => {
                crypto_failed += 1;
                failed_crypto.push(RefreshFailure {
                    instrument: holding.symbol.clone(),
                    reason: concise_reason(&err),
                });
            }
        }
    }

    let fx = EcbFxProvider::new(http);
    let needed = needed_currencies(conn)?;
    let base = get_base_currency(conn)?;
    let mut fx_updated = 0u64;
    let mut fx_failed = 0u64;
    let mut fx_error = None;
    if needed.iter().any(|code| code != &base) {
        match fx.daily_table() {
            Ok(_) => {
                for currency in &needed {
                    if currency == &base {
                        continue;
                    }
                    match fx.fetch_rate(currency, &base, None) {
                        Ok(quote) => {
                            upsert_fx_rate(conn, &quote)?;
                            fx_updated += 1;
                        }
                        Err(err) => {
                            fx_failed += 1;
                            if fx_error.is_none() {
                                fx_error = Some(concise_reason(&err));
                            }
                        }
                    }
                    if currency != "CHF" && base != "CHF" {
                        if let Ok(quote) = fx.fetch_rate("CHF", &base, None) {
                            upsert_fx_rate(conn, &quote)?;
                        }
                    }
                }
                if base != "CHF" {
                    match fx.fetch_rate("CHF", &base, None) {
                        Ok(quote) => {
                            upsert_fx_rate(conn, &quote)?;
                            fx_updated += 1;
                        }
                        Err(err) => {
                            fx_failed += 1;
                            if fx_error.is_none() {
                                fx_error = Some(concise_reason(&err));
                            }
                        }
                    }
                }
            }
            Err(err) => {
                fx_failed += 1;
                fx_error = Some(concise_reason(&err));
            }
        }
    }

    let _ = crate::history::record_snapshot_if_complete(conn)?;

    Ok(RefreshReport {
        listings_resolved,
        prices_updated,
        prices_skipped,
        prices_failed,
        crypto_updated,
        crypto_skipped,
        crypto_failed,
        fx_updated,
        fx_failed,
        prices_as_of: latest_price_date(conn)?,
        fx_as_of: latest_fx_date(conn)?,
        failed_prices,
        failed_crypto,
        fx_ok: fx_failed == 0,
        fx_error,
    })
}

/// True when one of `sources` already has a price of `today`.
fn priced_today(
    conn: &Connection,
    instrument: &str,
    today: NaiveDate,
    sources: &[&str],
) -> Result<bool> {
    Ok(list_market_prices(conn, Some(instrument))?
        .iter()
        .any(|quote| quote.as_of_date == today && sources.contains(&quote.source.as_str())))
}

fn needed_currencies(conn: &Connection) -> Result<BTreeSet<String>> {
    let mut codes = BTreeSet::new();
    codes.insert(get_base_currency(conn)?);
    codes.insert("CHF".to_string());
    codes.insert("EUR".to_string());
    codes.insert("USD".to_string());
    for balance in list_account_cash(conn, None)? {
        codes.insert(balance.currency);
    }
    for quote in list_market_prices(conn, None)? {
        codes.insert(quote.currency);
    }
    for listing in list_listings(conn)? {
        codes.insert(listing.currency);
    }
    for transaction in list_transactions(conn)? {
        codes.insert(transaction.currency);
        codes.insert(transaction.value_currency);
    }
    for item in list_manual_items(conn)? {
        codes.insert(item.currency);
    }
    for income in list_member_incomes(conn)? {
        codes.insert(income.currency);
    }
    for expense in list_recurring_expenses(conn)? {
        codes.insert(expense.currency);
    }
    for saving in crate::cashflow::list_recurring_savings(conn)? {
        codes.insert(saving.currency);
    }
    for tax in crate::cashflow::list_recurring_taxes(conn)? {
        codes.insert(tax.currency);
    }
    for holding in list_crypto_holdings(conn)? {
        if let Some(currency) = holding.cost_currency {
            codes.insert(currency);
        }
        codes.insert("USD".to_string());
    }
    Ok(codes)
}

/// Summarize quote freshness for the dashboard header.
pub fn market_freshness(conn: &Connection) -> Result<MarketFreshness> {
    let today = crate::settings::snapshot_today(conn)?;
    let last_refresh: Option<String> = conn.query_row(
        "SELECT MAX(fetched_at) FROM (
             SELECT MAX(fetched_at) AS fetched_at FROM market_prices
             UNION ALL
             SELECT MAX(fetched_at) FROM fx_rates
         )",
        [],
        |row| row.get(0),
    )?;
    let mut cached_quote_count = 0u64;
    let mut fallback_quote_count = 0u64;
    // SQLite takes the other columns of a MAX() query from the row that holds
    // the maximum, so this is the newest quote of each instrument. The newest
    // day comes from an index, and only the rows of that day are read.
    let mut newest = conn.prepare(
        "SELECT m.as_of_date, m.source, MAX(m.fetched_at)
         FROM (SELECT isin, MAX(as_of_date) AS newest FROM market_prices GROUP BY isin) n
         JOIN market_prices m ON m.isin = n.isin AND m.as_of_date = n.newest
         GROUP BY m.isin",
    )?;
    let rows = newest.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (as_of, source) = row?;
        if parse_date(&as_of)? < today {
            cached_quote_count += 1;
        }
        if is_fallback_source(&source) {
            fallback_quote_count += 1;
        }
    }
    let mut missing_historical_count = 0u64;
    let mut seen = BTreeSet::new();
    for position in list_positions(conn)? {
        if position.shares.is_zero() || !seen.insert(position.isin.clone()) {
            continue;
        }
        if !has_history(conn, &position.isin)? {
            missing_historical_count += 1;
        }
    }
    Ok(MarketFreshness {
        last_market_refresh_at: last_refresh,
        cached_quote_count,
        fallback_quote_count,
        missing_historical_count,
    })
}

fn is_fallback_source(source: &str) -> bool {
    matches!(source, FUW_SOURCE | SWISS_FUND_DATA_SOURCE | ONVISTA_SOURCE)
}

fn concise_reason(err: &crate::error::Error) -> String {
    let text = err.to_string();
    if text.chars().count() <= 120 {
        text
    } else {
        let clipped: String = text.chars().take(117).collect();
        format!("{clipped}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::DepotCsvParser;
    use crate::cash::set_account_cash;
    use crate::cashflow::{upsert_member_income, MemberIncomeInput};
    use crate::fx_provider::{ECB_DAILY_XML_URL, FRANKFURTER_LATEST_URL};
    use crate::http::HttpResponse;
    use crate::manual::{create_manual_item, ManualItemInput, CATEGORY_PILLAR2};
    use crate::pricing::list_fx_rates;
    use crate::storage::{import_bytes, open_in_memory};
    use rust_decimal::Decimal;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::str::FromStr;

    struct OfflineHttp;

    impl MarketHttp for OfflineHttp {
        fn get(&self, url: &str) -> Result<HttpResponse> {
            if url == FRANKFURTER_LATEST_URL || url == ECB_DAILY_XML_URL {
                return Err(crate::error::Error::Provider {
                    provider: "http",
                    message: "offline".to_string(),
                });
            }
            Err(crate::error::Error::Provider {
                provider: "http",
                message: "offline".to_string(),
            })
        }

        fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse> {
            Err(crate::error::Error::Provider {
                provider: "http",
                message: "offline".to_string(),
            })
        }
    }

    struct RecordingHttp {
        gets: HashMap<String, HttpResponse>,
        seen: RefCell<Vec<String>>,
    }

    impl MarketHttp for RecordingHttp {
        fn get(&self, url: &str) -> Result<HttpResponse> {
            self.seen.borrow_mut().push(url.to_string());
            self.gets
                .get(url)
                .cloned()
                .ok_or_else(|| crate::error::Error::Provider {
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

    fn frankfurter_body() -> String {
        r#"{"amount":1.0,"base":"EUR","date":"2024-06-03","rates":{"CHF":0.97,"USD":1.08,"GBP":0.85}}"#
            .to_string()
    }

    #[test]
    fn offline_refresh_leaves_an_empty_cache_empty() {
        let conn = open_in_memory().unwrap();
        let report = refresh_market_data(&conn, &OfflineHttp, RefreshMode::Scheduled).unwrap();
        assert_eq!(report.prices_updated, 0);
        assert_eq!(report.fx_updated, 0);
        assert!(report.prices_as_of.is_none());
        assert!(list_market_prices(&conn, None).unwrap().is_empty());
        assert!(list_fx_rates(&conn).unwrap().is_empty());
        assert_eq!(
            crate::history::list_net_worth_history(&conn).unwrap().len(),
            1
        );
        assert!(!report.fx_ok);
    }

    #[test]
    fn refresh_leaves_manual_price_overrides_alone() {
        let mut conn = open_in_memory().unwrap();
        import_bytes(
            &mut conn,
            &DepotCsvParser,
            "Sample",
            Some("synthetic.csv"),
            b"date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n2024-01-15,Buy,CHF,9,4,36,,,CH00SYNTH001,36,CHF,Sample Unlisted Fund\n",
        )
        .unwrap();
        crate::crypto::create_crypto_holding(
            &conn,
            crate::crypto::CryptoHoldingInput {
                symbol: "BTC".to_string(),
                name: None,
                quantity: Decimal::ONE,
                avg_buy_price: None,
                cost_currency: None,
                account_key: None,
                wallet_label: None,
                coingecko_id: None,
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        let manual_price = Decimal::from_str("12.5").unwrap();
        crate::pricing::set_manual_price(
            &conn,
            "CH00SYNTH001",
            "2024-06-01",
            manual_price,
            "CHF",
            None,
        )
        .unwrap();
        crate::pricing::set_manual_price(
            &conn,
            "CRYPTO:BTC",
            "2024-06-01",
            Decimal::from_str("50000").unwrap(),
            "CHF",
            None,
        )
        .unwrap();

        let http = RecordingHttp {
            gets: HashMap::new(),
            seen: RefCell::new(Vec::new()),
        };
        let report = refresh_market_data(&conn, &http, RefreshMode::Scheduled).unwrap();
        assert_eq!(report.prices_skipped, 1);
        assert_eq!(report.prices_updated, 0);
        assert_eq!(report.prices_failed, 0);
        assert!(report.failed_prices.is_empty());
        assert_eq!(report.crypto_skipped, 1);
        assert_eq!(report.crypto_failed, 0);
        assert!(report.failed_crypto.is_empty());
        let fetched = http.seen.borrow().clone();
        assert!(
            fetched.iter().all(|url| {
                !url.contains("CH00SYNTH001")
                    && !url.to_ascii_lowercase().contains("bitcoin")
                    && !url.to_ascii_uppercase().contains("BTC")
            }),
            "an overridden instrument must not be fetched: {fetched:?}"
        );
        let prices = list_market_prices(&conn, Some("CH00SYNTH001")).unwrap();
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].price, manual_price);
        assert_eq!(prices[0].source, crate::pricing::MANUAL_SOURCE);

        crate::pricing::clear_manual_price(&conn, "CH00SYNTH001").unwrap();
        let after_clear = refresh_market_data(&conn, &http, RefreshMode::Scheduled).unwrap();
        assert_eq!(after_clear.prices_skipped, 0);
        assert_eq!(after_clear.prices_failed, 1);
        assert!(http
            .seen
            .borrow()
            .iter()
            .any(|url| url.contains("CH00SYNTH001")));
    }

    #[test]
    fn fx_refresh_covers_holding_and_cash_currencies_before_prices_exist() {
        let mut conn = open_in_memory().unwrap();
        import_bytes(
            &mut conn,
            &DepotCsvParser,
            "Sample",
            Some("synthetic.csv"),
            b"date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund\n",
        )
        .unwrap();
        set_account_cash(&conn, "Sample", "GBP", Decimal::from_str("25").unwrap()).unwrap();
        create_manual_item(
            &conn,
            ManualItemInput {
                name: "Sample pension".to_string(),
                category: CATEGORY_PILLAR2.to_string(),
                is_liability: None,
                amount: Decimal::from_str("100").unwrap(),
                currency: "EUR".to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let person = members
            .iter()
            .find(|member| member.kind == crate::family::MEMBER_KIND_PERSON)
            .unwrap();
        upsert_member_income(
            &conn,
            person.id,
            MemberIncomeInput {
                monthly_gross: Decimal::from_str("1000").unwrap(),
                monthly_net: Decimal::from_str("800").unwrap(),
                salary_months: 12,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: Decimal::ZERO,
                monthly_allowance: Decimal::ZERO,
                currency: "EUR".to_string(),
            },
        )
        .unwrap();
        crate::cashflow::create_recurring_expense(
            &conn,
            crate::cashflow::RecurringExpenseInput {
                name: "Sample rent".to_string(),
                category: crate::cashflow::CATEGORY_HOUSING.to_string(),
                amount: Decimal::from_str("50").unwrap(),
                currency: "GBP".to_string(),
                frequency: crate::cashflow::FREQUENCY_MONTHLY.to_string(),
                owner_id: None,
                notes: None,
            },
        )
        .unwrap();

        let mut gets = HashMap::new();
        gets.insert(
            FRANKFURTER_LATEST_URL.to_string(),
            HttpResponse {
                status: 200,
                body: frankfurter_body(),
            },
        );
        let http = RecordingHttp {
            gets,
            seen: RefCell::new(Vec::new()),
        };
        assert!(list_market_prices(&conn, None).unwrap().is_empty());
        let report = refresh_market_data(&conn, &http, RefreshMode::Scheduled).unwrap();
        assert!(report.prices_failed >= 1);
        assert!(report
            .failed_prices
            .iter()
            .any(|failure| failure.instrument == "US00SYNTH001"));
        let stored = list_fx_rates(&conn).unwrap();
        let pairs: Vec<(String, String)> = stored
            .iter()
            .map(|quote| (quote.base_currency.clone(), quote.quote_currency.clone()))
            .collect();
        assert!(pairs
            .iter()
            .any(|(base, quote)| base == "USD" && quote == "CHF"));
        assert!(pairs
            .iter()
            .any(|(base, quote)| base == "EUR" && quote == "CHF"));
        assert!(pairs
            .iter()
            .any(|(base, quote)| base == "GBP" && quote == "CHF"));
        assert!(report.fx_updated >= 3);
        assert!(report.fx_ok);
        assert!(http
            .seen
            .borrow()
            .iter()
            .any(|url| url == FRANKFURTER_LATEST_URL));
    }

    #[test]
    fn needed_currencies_include_a_tax_only_currency() {
        let conn = open_in_memory().unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let person = members
            .iter()
            .find(|member| member.kind == crate::family::MEMBER_KIND_PERSON)
            .unwrap();
        crate::cashflow::create_recurring_tax(
            &conn,
            crate::cashflow::RecurringTaxInput {
                name: "Foreign levy".to_string(),
                category: crate::cashflow::CATEGORY_TAXES.to_string(),
                amount: Decimal::from_str("40").unwrap(),
                currency: "GBP".to_string(),
                frequency: crate::cashflow::FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person.id),
                notes: None,
                splits: Vec::new(),
            },
        )
        .unwrap();
        let codes = needed_currencies(&conn).unwrap();
        assert!(codes.contains("GBP"));
    }

    #[test]
    fn refresh_dates_today_in_the_snapshot_time_zone() {
        let mut conn = open_in_memory().unwrap();
        import_bytes(
            &mut conn,
            &DepotCsvParser,
            "Sample",
            Some("synthetic.csv"),
            b"date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n2024-01-15,Buy,CHF,9,4,36,,,CH00SYNTH001,36,CHF,Sample CHF Fund\n",
        )
        .unwrap();
        crate::listings::upsert_listing(&conn, "CH00SYNTH001", "SW", "SAMP", "CHF", "manual")
            .unwrap();
        let utc_today = chrono::Utc::now().date_naive();
        let east = crate::settings::set_snapshot_timezone(&conn, "Pacific/Kiritimati").unwrap();
        let mut local_today = crate::settings::local_date(chrono::Utc::now(), east);
        if local_today == utc_today {
            let west = crate::settings::set_snapshot_timezone(&conn, "Pacific/Pago_Pago").unwrap();
            local_today = crate::settings::local_date(chrono::Utc::now(), west);
        }
        assert_ne!(local_today, utc_today);
        crate::pricing::upsert_market_price(
            &conn,
            &crate::pricing::PriceQuote {
                isin: "CH00SYNTH001".to_string(),
                as_of_date: local_today,
                price: Decimal::from_str("11").unwrap(),
                currency: "CHF".to_string(),
                source: crate::yahoo::YAHOO_SOURCE.to_string(),
                fetched_at: chrono::Utc::now(),
            },
        )
        .unwrap();
        let http = RecordingHttp {
            gets: HashMap::new(),
            seen: RefCell::new(Vec::new()),
        };
        let report = refresh_market_data(&conn, &http, RefreshMode::Scheduled).unwrap();
        assert_eq!(report.prices_skipped, 1);
        assert_eq!(report.prices_failed, 0);
        assert!(http
            .seen
            .borrow()
            .iter()
            .all(|url| !url.contains("SAMP") && !url.contains("CH00SYNTH001")));
    }

    #[test]
    fn only_a_scheduled_refresh_keeps_the_prices_of_today() {
        let mut conn = open_in_memory().unwrap();
        import_bytes(
            &mut conn,
            &DepotCsvParser,
            "Sample",
            Some("synthetic.csv"),
            b"date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n2024-01-15,Buy,CHF,9,4,36,,,CH00SYNTH001,36,CHF,Sample CHF Fund\n",
        )
        .unwrap();
        crate::crypto::create_crypto_holding(
            &conn,
            crate::crypto::CryptoHoldingInput {
                symbol: "BTC".to_string(),
                name: None,
                quantity: Decimal::ONE,
                avg_buy_price: None,
                cost_currency: None,
                account_key: None,
                wallet_label: None,
                coingecko_id: None,
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        crate::listings::set_manual_ticker(&conn, "CH00SYNTH001", "SAMP", None, None).unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        for (instrument, source) in [
            ("CH00SYNTH001", crate::yahoo::YAHOO_SOURCE),
            ("CRYPTO:BTC", crate::crypto_price::COINGECKO_SOURCE),
        ] {
            crate::pricing::set_manual_price(
                &conn,
                instrument,
                &today.to_string(),
                Decimal::from_str("11").unwrap(),
                "CHF",
                Some(source),
            )
            .unwrap();
        }
        let http = RecordingHttp {
            gets: HashMap::new(),
            seen: RefCell::new(Vec::new()),
        };
        let asked = |needle: &str| http.seen.borrow().iter().any(|url| url.contains(needle));

        let scheduled = refresh_market_data(&conn, &http, RefreshMode::Scheduled).unwrap();
        assert_eq!((scheduled.prices_skipped, scheduled.crypto_skipped), (1, 1));
        assert!(!asked("SAMP") && !asked("bitcoin"));

        let explicit = refresh_market_data(&conn, &http, RefreshMode::Explicit).unwrap();
        assert_eq!((explicit.prices_skipped, explicit.crypto_skipped), (0, 0));
        assert!(asked("SAMP") && asked("bitcoin"));
        let kept = list_market_prices(&conn, Some("CH00SYNTH001")).unwrap();
        assert_eq!(kept.len(), 1, "a failed fetch keeps the cached price");
    }

    #[test]
    fn market_freshness_counts_cached_fallback_and_missing_history() {
        let conn = open_in_memory().unwrap();
        crate::pricing::upsert_market_price(
            &conn,
            &crate::pricing::PriceQuote {
                isin: "IE00SYNTH001".to_string(),
                as_of_date: chrono::NaiveDate::from_ymd_opt(2024, 6, 1).unwrap(),
                price: Decimal::from_str("10").unwrap(),
                currency: "CHF".to_string(),
                source: "yahoo".to_string(),
                fetched_at: chrono::DateTime::parse_from_rfc3339("2024-06-10T06:15:00Z")
                    .unwrap()
                    .with_timezone(&chrono::Utc),
            },
        )
        .unwrap();
        crate::pricing::upsert_market_price(
            &conn,
            &crate::pricing::PriceQuote {
                isin: "IE00PENSION1".to_string(),
                as_of_date: crate::settings::snapshot_today(&conn).unwrap(),
                price: Decimal::from_str("20").unwrap(),
                currency: "CHF".to_string(),
                source: crate::fund_price::FUW_SOURCE.to_string(),
                fetched_at: chrono::DateTime::parse_from_rfc3339("2024-06-10T06:15:00Z")
                    .unwrap()
                    .with_timezone(&chrono::Utc),
            },
        )
        .unwrap();
        // An older quote from a fallback source does not count.
        crate::pricing::set_manual_price(
            &conn,
            "IE00SYNTH001",
            "2024-05-01",
            Decimal::from_str("9").unwrap(),
            "CHF",
            Some(crate::fund_price::FUW_SOURCE),
        )
        .unwrap();
        conn.execute(
            "UPDATE market_prices SET fetched_at = '2024-06-09T06:15:00Z'
             WHERE as_of_date = '2024-05-01'",
            [],
        )
        .unwrap();
        let freshness = market_freshness(&conn).unwrap();
        assert_eq!(
            freshness.last_market_refresh_at.as_deref(),
            Some("2024-06-10T06:15:00Z")
        );
        assert_eq!(freshness.cached_quote_count, 1);
        assert_eq!(freshness.fallback_quote_count, 1);
    }

    /// The freshness numbers with one query per question.
    fn freshness_by_query(conn: &Connection) -> MarketFreshness {
        let today = crate::settings::snapshot_today(conn).unwrap();
        let last_market_refresh_at = conn
            .query_row(
                "SELECT MAX(fetched_at) FROM (
                     SELECT MAX(fetched_at) AS fetched_at FROM market_prices
                     UNION ALL
                     SELECT MAX(fetched_at) FROM fx_rates
                 )",
                [],
                |row| row.get(0),
            )
            .unwrap();
        // SQLite takes the other columns of a MAX() query from the row that
        // holds the maximum.
        let newest: Vec<(String, String)> = conn
            .prepare(
                "SELECT as_of_date, source, MAX(as_of_date || fetched_at)
                 FROM market_prices GROUP BY isin",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let missing_historical_count = conn
            .query_row(
                "SELECT COUNT(DISTINCT isin) FROM positions
                 WHERE shares != '0'
                   AND isin NOT IN (SELECT DISTINCT isin FROM historical_security_prices)",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap();
        let count = |keep: &dyn Fn(&(String, String)) -> bool| {
            newest.iter().filter(|quote| keep(quote)).count() as u64
        };
        MarketFreshness {
            last_market_refresh_at,
            cached_quote_count: count(&|(as_of, _)| parse_date(as_of).unwrap() < today),
            fallback_quote_count: count(&|(_, source)| is_fallback_source(source)),
            missing_historical_count: missing_historical_count as u64,
        }
    }

    #[test]
    fn market_freshness_equals_one_query_per_question() {
        let mut conn = open_in_memory().unwrap();
        assert_eq!(market_freshness(&conn).unwrap(), freshness_by_query(&conn));
        let csv = b"date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,CHF,9,4,36,,,IE00SYNTH001,36,CHF,Fund One
2024-01-15,Buy,CHF,9,4,36,,,IE00SYNTH002,36,CHF,Fund Two
2024-01-15,Buy,CHF,9,4,36,,,IE00SYNTH003,36,CHF,Fund Three
2024-01-15,Buy,CHF,9,4,36,,,IE00SYNTH004,36,CHF,Fund Four
2024-01-16,Sell,CHF,9,4,36,,,IE00SYNTH004,-36,CHF,Fund Four
";
        import_bytes(&mut conn, &DepotCsvParser, "Sample", None, csv).unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap().to_string();
        // Newest day before newest fetch, a tie that each of the two sources
        // wins once, and the last fetch on a row that is not the newest quote.
        for (isin, as_of, currency, source, fetched) in [
            (
                "IE00SYNTH001",
                "2024-06-01",
                "CHF",
                FUW_SOURCE,
                "2024-06-30",
            ),
            ("IE00SYNTH001", "2024-06-02", "CHF", "yahoo", "2024-06-03"),
            ("IE00SYNTH002", "2024-06-02", "USD", "yahoo", "2024-06-03"),
            (
                "IE00SYNTH002",
                "2024-06-02",
                "CHF",
                FUW_SOURCE,
                "2024-06-03",
            ),
            (
                "IE00SYNTH003",
                "2024-06-02",
                "USD",
                ONVISTA_SOURCE,
                "2024-06-03",
            ),
            ("IE00SYNTH003", "2024-06-02", "CHF", "yahoo", "2024-06-03"),
            ("IE00SYNTH004", &today, "CHF", ONVISTA_SOURCE, "2024-06-04"),
        ] {
            conn.execute(
                "INSERT INTO market_prices (isin, as_of_date, price, currency, source, fetched_at)
                 VALUES (?1, ?2, '9', ?3, ?4, ?5 || 'T06:15:00Z')",
                rusqlite::params![isin, as_of, currency, source, fetched],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO historical_security_prices
                (isin, price_date, price, currency, source, fetched_at)
             VALUES ('IE00SYNTH002', '2024-06-02', '9', 'CHF', 'yahoo', '2024-06-03T06:15:00Z')",
            [],
        )
        .unwrap();
        let freshness = market_freshness(&conn).unwrap();
        assert_eq!(freshness, freshness_by_query(&conn));
        assert_eq!(
            freshness,
            MarketFreshness {
                last_market_refresh_at: Some("2024-06-30T06:15:00Z".to_string()),
                cached_quote_count: 3,
                fallback_quote_count: 2,
                missing_historical_count: 2,
            }
        );
        conn.execute(
            "INSERT INTO fx_rates
                (base_currency, quote_currency, as_of_date, rate, source, fetched_at)
             VALUES ('USD', 'CHF', '2024-07-01', '0.9', 'ecb', '2024-07-01T06:15:00Z')",
            [],
        )
        .unwrap();
        let freshness = market_freshness(&conn).unwrap();
        assert_eq!(freshness, freshness_by_query(&conn));
        assert_eq!(
            freshness.last_market_refresh_at.as_deref(),
            Some("2024-07-01T06:15:00Z")
        );
    }
}
