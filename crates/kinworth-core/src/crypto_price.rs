//! Free crypto spot prices. No API key is required.
//!
//! The provider tries CoinGecko, then Kraken, then Binance, then Yahoo
//! Finance `<SYMBOL>-USD`. Quotes are stored in `market_prices` under
//! `CRYPTO:SYMBOL` and converted with the existing FX cache.

use std::str::FromStr;

use chrono::{NaiveDate, Utc};
use rusqlite::Connection;
use rust_decimal::Decimal;
use serde_json::Value;

use crate::crypto::{default_coingecko_id, list_crypto_holdings, CryptoHolding};
use crate::currency::{crypto_instrument_id, normalize_crypto_symbol};
use crate::error::{Error, Result};
use crate::http::{get_retrying, MarketHttp};
use crate::pricing::{upsert_market_price, PriceQuote};
use crate::yahoo::{parse_chart_close, YAHOO_SOURCE};

/// Source stored for a CoinGecko simple-price quote.
pub const COINGECKO_SOURCE: &str = "coingecko";
/// Source stored for a Kraken public ticker quote.
pub const KRAKEN_SOURCE: &str = "kraken";
/// Source stored for a Binance public ticker quote.
pub const BINANCE_SOURCE: &str = "binance";

const COINGECKO_PRICE_URL: &str = "https://api.coingecko.com/api/v3/simple/price";
const KRAKEN_TICKER_URL: &str = "https://api.kraken.com/0/public/Ticker";
const BINANCE_TICKER_URL: &str = "https://api.binance.com/api/v3/ticker/price";
const YAHOO_CHART_URL: &str = "https://query1.finance.yahoo.com/v8/finance/chart";

/// Fetch a live quote and store it in `market_prices`.
pub fn fetch_and_store_crypto_price(
    conn: &Connection,
    http: &impl MarketHttp,
    holding: &CryptoHolding,
    today: NaiveDate,
) -> Result<PriceQuote> {
    let quote = fetch_crypto_quote(
        http,
        &holding.symbol,
        holding.coingecko_id.as_deref(),
        today,
    )?;
    upsert_market_price(conn, &quote)
}

/// Try the free providers in order. The first usable quote wins.
pub fn fetch_crypto_quote(
    http: &impl MarketHttp,
    symbol: &str,
    coingecko_id: Option<&str>,
    today: NaiveDate,
) -> Result<PriceQuote> {
    let symbol = normalize_crypto_symbol(symbol)?;
    let instrument = crypto_instrument_id(&symbol)?;
    let gecko_id = coingecko_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .or_else(|| default_coingecko_id(&symbol).map(str::to_string));

    if let Some(id) = gecko_id.as_deref() {
        if let Ok(quote) = fetch_coingecko(http, &instrument, id, today) {
            return Ok(quote);
        }
    }
    if let Ok(quote) = fetch_kraken(http, &instrument, &symbol, today) {
        return Ok(quote);
    }
    if let Ok(quote) = fetch_binance(http, &instrument, &symbol, today) {
        return Ok(quote);
    }
    fetch_yahoo(http, &instrument, &symbol, today)
}

fn fetch_coingecko(
    http: &impl MarketHttp,
    instrument: &str,
    id: &str,
    today: NaiveDate,
) -> Result<PriceQuote> {
    let url = format!("{COINGECKO_PRICE_URL}?ids={id}&vs_currencies=usd");
    let body = get_ok(http, COINGECKO_SOURCE, &url)?;
    parse_coingecko_price(instrument, id, &body, today)
}

fn fetch_kraken(
    http: &impl MarketHttp,
    instrument: &str,
    symbol: &str,
    today: NaiveDate,
) -> Result<PriceQuote> {
    let pair = kraken_pair(symbol);
    let url = format!("{KRAKEN_TICKER_URL}?pair={pair}");
    let body = get_ok(http, KRAKEN_SOURCE, &url)?;
    parse_kraken_price(instrument, &body, today)
}

fn fetch_binance(
    http: &impl MarketHttp,
    instrument: &str,
    symbol: &str,
    today: NaiveDate,
) -> Result<PriceQuote> {
    let url = format!("{BINANCE_TICKER_URL}?symbol={symbol}USDT");
    let body = get_ok(http, BINANCE_SOURCE, &url)?;
    parse_binance_price(instrument, &body, today)
}

fn fetch_yahoo(
    http: &impl MarketHttp,
    instrument: &str,
    symbol: &str,
    _today: NaiveDate,
) -> Result<PriceQuote> {
    let url = format!("{YAHOO_CHART_URL}/{symbol}-USD?interval=1d&range=5d");
    let body = get_ok(http, YAHOO_SOURCE, &url)?;
    parse_chart_close(instrument, &body)
}

fn get_ok(http: &impl MarketHttp, provider: &'static str, url: &str) -> Result<String> {
    let response = get_retrying(http, url)?;
    if !(200..300).contains(&response.status) {
        return Err(Error::Provider {
            provider,
            message: format!("HTTP {}", response.status),
        });
    }
    Ok(response.body)
}

/// Parse CoinGecko `/simple/price` JSON.
pub fn parse_coingecko_price(
    instrument: &str,
    id: &str,
    body: &str,
    today: NaiveDate,
) -> Result<PriceQuote> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: COINGECKO_SOURCE,
        message: err.to_string(),
    })?;
    let price = value
        .get(id)
        .and_then(|row| row.get("usd"))
        .ok_or_else(|| Error::Provider {
            provider: COINGECKO_SOURCE,
            message: format!("no USD price for {id}"),
        })?;
    quote(
        instrument,
        json_decimal(price)?,
        "USD",
        COINGECKO_SOURCE,
        today,
    )
}

/// Parse a Kraken public ticker payload.
pub fn parse_kraken_price(instrument: &str, body: &str, today: NaiveDate) -> Result<PriceQuote> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: KRAKEN_SOURCE,
        message: err.to_string(),
    })?;
    if value
        .get("error")
        .and_then(Value::as_array)
        .is_some_and(|errors| !errors.is_empty())
    {
        return Err(Error::Provider {
            provider: KRAKEN_SOURCE,
            message: "ticker error".to_string(),
        });
    }
    let result = value
        .get("result")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Provider {
            provider: KRAKEN_SOURCE,
            message: "ticker result missing".to_string(),
        })?;
    let close = result
        .values()
        .find_map(|row| row.get("c").and_then(Value::as_array)?.first())
        .ok_or_else(|| Error::Provider {
            provider: KRAKEN_SOURCE,
            message: "ticker close missing".to_string(),
        })?;
    let price = match close {
        Value::String(text) => Decimal::from_str(text).map_err(|_| Error::InvalidPrice)?,
        other => json_decimal(other)?,
    };
    quote(instrument, price, "USD", KRAKEN_SOURCE, today)
}

/// Parse a Binance public ticker payload. USDT is treated as USD.
pub fn parse_binance_price(instrument: &str, body: &str, today: NaiveDate) -> Result<PriceQuote> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: BINANCE_SOURCE,
        message: err.to_string(),
    })?;
    let price = value.get("price").ok_or_else(|| Error::Provider {
        provider: BINANCE_SOURCE,
        message: "ticker price missing".to_string(),
    })?;
    let price = match price {
        Value::String(text) => Decimal::from_str(text).map_err(|_| Error::InvalidPrice)?,
        other => json_decimal(other)?,
    };
    quote(instrument, price, "USD", BINANCE_SOURCE, today)
}

fn quote(
    instrument: &str,
    price: Decimal,
    currency: &str,
    source: &str,
    today: NaiveDate,
) -> Result<PriceQuote> {
    PriceQuote::new(instrument, today, price, currency, source, Utc::now())
}

fn json_decimal(value: &Value) -> Result<Decimal> {
    if let Some(text) = value.as_str() {
        return Decimal::from_str(text).map_err(|_| Error::InvalidPrice);
    }
    if let Some(number) = value.as_f64() {
        return Decimal::from_str(&number.to_string()).map_err(|_| Error::InvalidPrice);
    }
    if let Some(number) = value.as_i64() {
        return Ok(Decimal::from(number));
    }
    Err(Error::InvalidPrice)
}

fn kraken_pair(symbol: &str) -> String {
    match symbol {
        "BTC" => "XBTUSD".to_string(),
        other => format!("{other}USD"),
    }
}

/// Unique symbols currently held, used by refresh.
pub fn held_crypto_symbols(conn: &Connection) -> Result<Vec<CryptoHolding>> {
    let mut seen = Vec::new();
    for holding in list_crypto_holdings(conn)? {
        if !seen
            .iter()
            .any(|existing: &CryptoHolding| existing.symbol == holding.symbol)
        {
            seen.push(holding);
        }
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::CryptoHoldingInput;
    use crate::http::HttpResponse;
    use crate::pricing::list_market_prices;
    use crate::storage::open_in_memory;

    struct ScriptedHttp {
        coingecko: Option<&'static str>,
        kraken: Option<&'static str>,
        binance: Option<&'static str>,
        yahoo: Option<&'static str>,
    }

    impl MarketHttp for ScriptedHttp {
        fn get(&self, url: &str) -> Result<HttpResponse> {
            let body = if url.contains("coingecko") {
                self.coingecko
            } else if url.contains("kraken") {
                self.kraken
            } else if url.contains("binance") {
                self.binance
            } else {
                self.yahoo
            };
            match body {
                Some(body) => Ok(HttpResponse {
                    status: 200,
                    body: body.to_string(),
                }),
                None => Err(Error::Provider {
                    provider: "http",
                    message: "offline".to_string(),
                }),
            }
        }

        fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse> {
            Err(Error::Provider {
                provider: "http",
                message: "unused".to_string(),
            })
        }
    }

    #[test]
    fn parses_free_provider_payloads() {
        let today = NaiveDate::from_ymd_opt(2024, 6, 1).unwrap();
        let gecko = parse_coingecko_price(
            "CRYPTO:BTC",
            "bitcoin",
            r#"{"bitcoin":{"usd":65000.25}}"#,
            today,
        )
        .unwrap();
        assert_eq!(gecko.price, Decimal::from_str("65000.25").unwrap());
        assert_eq!(gecko.source, COINGECKO_SOURCE);
        let kraken = parse_kraken_price(
            "CRYPTO:ETH",
            r#"{"error":[],"result":{"XETHZUSD":{"c":["3200.10","1"]}}}"#,
            today,
        )
        .unwrap();
        assert_eq!(kraken.price, Decimal::from_str("3200.10").unwrap());
        let binance = parse_binance_price(
            "CRYPTO:SOL",
            r#"{"symbol":"SOLUSDT","price":"140.5"}"#,
            today,
        )
        .unwrap();
        assert_eq!(binance.price, Decimal::from_str("140.5").unwrap());
    }

    #[test]
    fn falls_back_when_coingecko_is_offline() {
        let today = NaiveDate::from_ymd_opt(2024, 6, 1).unwrap();
        let http = ScriptedHttp {
            coingecko: None,
            kraken: Some(r#"{"error":[],"result":{"XXBTZUSD":{"c":["64000","1"]}}}"#),
            binance: None,
            yahoo: None,
        };
        let quote = fetch_crypto_quote(&http, "BTC", Some("bitcoin"), today).unwrap();
        assert_eq!(quote.source, KRAKEN_SOURCE);
        assert_eq!(quote.isin, "CRYPTO:BTC");
    }

    #[test]
    fn stores_a_fetched_quote_under_the_crypto_instrument_key() {
        let conn = open_in_memory().unwrap();
        let holding = crate::crypto::create_crypto_holding(
            &conn,
            CryptoHoldingInput {
                symbol: "ETH".to_string(),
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
        let http = ScriptedHttp {
            coingecko: Some(r#"{"ethereum":{"usd":3100}}"#),
            kraken: None,
            binance: None,
            yahoo: None,
        };
        let today = NaiveDate::from_ymd_opt(2024, 6, 1).unwrap();
        fetch_and_store_crypto_price(&conn, &http, &holding, today).unwrap();
        let prices = list_market_prices(&conn, Some("CRYPTO:ETH")).unwrap();
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].currency, "USD");
    }
}
