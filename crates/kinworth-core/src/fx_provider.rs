//! Free ECB reference rates via Frankfurter, with the ECB daily XML as fallback.
//!
//! No API key is required. The daily table is fetched once per process refresh
//! and then used for every requested pair.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::str::FromStr;

use chrono::{NaiveDate, Utc};
use rust_decimal::Decimal;
use serde_json::Value;

use crate::currency::normalize_currency;
use crate::error::{Error, Result};
use crate::http::{get_retrying, MarketHttp};
use crate::pricing::{FxQuote, FxRateProvider};

/// Frankfurter latest-rates URL. `providers=ecb` keeps the source official.
pub const FRANKFURTER_LATEST_URL: &str = "https://api.frankfurter.dev/v1/latest?providers=ecb";
/// ECB euro foreign-exchange reference rates, published each TARGET business day.
pub const ECB_DAILY_XML_URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";

const FRANKFURTER_SOURCE: &str = "frankfurter";
const ECB_SOURCE: &str = "ecb";

/// Daily EUR-based reference table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyFxTable {
    pub as_of_date: NaiveDate,
    pub source: String,
    /// Units of the named currency per 1 EUR.
    pub eur_rates: BTreeMap<String, Decimal>,
}

/// [`FxRateProvider`] that reads Frankfurter and falls back to the ECB XML.
pub struct EcbFxProvider<H> {
    http: H,
    cache: RefCell<Option<DailyFxTable>>,
}

impl<H> EcbFxProvider<H> {
    pub fn new(http: H) -> Self {
        Self {
            http,
            cache: RefCell::new(None),
        }
    }
}

impl<H: MarketHttp> EcbFxProvider<H> {
    /// Load the daily table, using the in-memory copy after the first success.
    pub fn daily_table(&self) -> Result<DailyFxTable> {
        if let Some(table) = self.cache.borrow().clone() {
            return Ok(table);
        }
        let table = fetch_daily_table(&self.http)?;
        *self.cache.borrow_mut() = Some(table.clone());
        Ok(table)
    }
}

impl<H: MarketHttp> FxRateProvider for EcbFxProvider<H> {
    fn fetch_rate(
        &self,
        base_currency: &str,
        quote_currency: &str,
        as_of: Option<NaiveDate>,
    ) -> Result<FxQuote> {
        let base_currency = normalize_currency(base_currency)?;
        let quote_currency = normalize_currency(quote_currency)?;
        let table = self.daily_table()?;
        if as_of.is_some_and(|date| table.as_of_date > date) {
            return Err(Error::MissingFx {
                base_currency,
                quote_currency,
            });
        }
        let rate = cross_rate(&table, &base_currency, &quote_currency)?;
        FxQuote::new(
            &base_currency,
            &quote_currency,
            table.as_of_date,
            rate,
            &table.source,
            Utc::now(),
        )
    }
}

fn fetch_daily_table(http: &impl MarketHttp) -> Result<DailyFxTable> {
    match fetch_frankfurter(http) {
        Ok(table) => Ok(table),
        Err(frankfurter_err) => match fetch_ecb_xml(http) {
            Ok(table) => Ok(table),
            Err(ecb_err) => Err(Error::Provider {
                provider: "ecb-fx",
                message: format!("{frankfurter_err}; fallback: {ecb_err}"),
            }),
        },
    }
}

fn fetch_frankfurter(http: &impl MarketHttp) -> Result<DailyFxTable> {
    let response = get_retrying(http, FRANKFURTER_LATEST_URL)?;
    if response.status == 429 {
        return Err(Error::Provider {
            provider: FRANKFURTER_SOURCE,
            message: "rate limited".to_string(),
        });
    }
    if !(200..300).contains(&response.status) {
        return Err(Error::Provider {
            provider: FRANKFURTER_SOURCE,
            message: format!("HTTP {}", response.status),
        });
    }
    parse_frankfurter_json(&response.body)
}

fn fetch_ecb_xml(http: &impl MarketHttp) -> Result<DailyFxTable> {
    let response = get_retrying(http, ECB_DAILY_XML_URL)?;
    if !(200..300).contains(&response.status) {
        return Err(Error::Provider {
            provider: ECB_SOURCE,
            message: format!("HTTP {}", response.status),
        });
    }
    parse_ecb_xml(&response.body)
}

/// Parse a Frankfurter `latest` payload. Rates are quote units per 1 EUR.
pub fn parse_frankfurter_json(body: &str) -> Result<DailyFxTable> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: FRANKFURTER_SOURCE,
        message: err.to_string(),
    })?;
    let base = value
        .get("base")
        .and_then(Value::as_str)
        .unwrap_or("EUR")
        .to_ascii_uppercase();
    if base != "EUR" {
        return Err(Error::Provider {
            provider: FRANKFURTER_SOURCE,
            message: format!("expected EUR base, got {base}"),
        });
    }
    let date = value
        .get("date")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Provider {
            provider: FRANKFURTER_SOURCE,
            message: "missing date".to_string(),
        })?;
    let as_of_date = NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map_err(|_| Error::InvalidDate(date.to_string()))?;
    let rates = value
        .get("rates")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Provider {
            provider: FRANKFURTER_SOURCE,
            message: "missing rates".to_string(),
        })?;
    let mut eur_rates = BTreeMap::new();
    eur_rates.insert("EUR".to_string(), Decimal::ONE);
    for (currency, rate) in rates {
        eur_rates.insert(normalize_currency(currency)?, json_decimal(rate)?);
    }
    Ok(DailyFxTable {
        as_of_date,
        source: FRANKFURTER_SOURCE.to_string(),
        eur_rates,
    })
}

/// Parse the ECB daily XML. Cube rates are quote units per 1 EUR.
pub fn parse_ecb_xml(body: &str) -> Result<DailyFxTable> {
    let date = xml_attr(body, "time").ok_or_else(|| Error::Provider {
        provider: ECB_SOURCE,
        message: "missing time".to_string(),
    })?;
    let as_of_date =
        NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|_| Error::InvalidDate(date))?;
    let mut eur_rates = BTreeMap::new();
    eur_rates.insert("EUR".to_string(), Decimal::ONE);
    let mut rest = body;
    while let Some(start) = rest.find("currency=") {
        rest = &rest[start + "currency=".len()..];
        let Some(currency) = quoted_value(rest) else {
            break;
        };
        let Some(rate_at) = rest.find("rate=") else {
            break;
        };
        rest = &rest[rate_at + "rate=".len()..];
        let Some(rate_text) = quoted_value(rest) else {
            break;
        };
        let currency = normalize_currency(&currency)?;
        let rate = Decimal::from_str(&rate_text)
            .map_err(|_| Error::Data(format!("invalid ECB rate '{rate_text}'")))?;
        if rate <= Decimal::ZERO {
            return Err(Error::InvalidFxRate);
        }
        eur_rates.insert(currency, rate);
    }
    if eur_rates.len() < 2 {
        return Err(Error::Provider {
            provider: ECB_SOURCE,
            message: "no currency rates in XML".to_string(),
        });
    }
    Ok(DailyFxTable {
        as_of_date,
        source: ECB_SOURCE.to_string(),
        eur_rates,
    })
}

fn cross_rate(table: &DailyFxTable, base: &str, quote: &str) -> Result<Decimal> {
    let base_per_eur = table
        .eur_rates
        .get(base)
        .copied()
        .ok_or_else(|| Error::MissingFx {
            base_currency: base.to_string(),
            quote_currency: quote.to_string(),
        })?;
    let quote_per_eur = table
        .eur_rates
        .get(quote)
        .copied()
        .ok_or_else(|| Error::MissingFx {
            base_currency: base.to_string(),
            quote_currency: quote.to_string(),
        })?;
    if base_per_eur <= Decimal::ZERO {
        return Err(Error::InvalidFxRate);
    }
    quote_per_eur
        .checked_div(base_per_eur)
        .ok_or_else(|| Error::Data("FX cross rate could not be computed".to_string()))
}

fn json_decimal(value: &Value) -> Result<Decimal> {
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => {
            return Err(Error::Provider {
                provider: FRANKFURTER_SOURCE,
                message: "rate is not a number".to_string(),
            })
        }
    };
    let rate = Decimal::from_str(&text)
        .map_err(|_| Error::Data(format!("invalid Frankfurter rate '{text}'")))?;
    if rate <= Decimal::ZERO {
        return Err(Error::InvalidFxRate);
    }
    Ok(rate)
}

fn xml_attr(body: &str, name: &str) -> Option<String> {
    let key = format!("{name}=");
    let start = body.find(&key)? + key.len();
    quoted_value(&body[start..])
}

fn quoted_value(text: &str) -> Option<String> {
    let mut chars = text.chars();
    let quote = chars.next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let rest: String = chars.collect();
    let end = rest.find(quote)?;
    Some(rest[..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;
    use std::cell::Cell;
    use std::collections::HashMap;

    struct MapHttp {
        gets: HashMap<String, HttpResponse>,
        calls: Cell<u32>,
    }

    impl MarketHttp for MapHttp {
        fn get(&self, url: &str) -> Result<HttpResponse> {
            self.calls.set(self.calls.get() + 1);
            self.gets.get(url).cloned().ok_or_else(|| Error::Provider {
                provider: "fake",
                message: format!("no stub for {url}"),
            })
        }

        fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse> {
            unreachable!("FX provider does not POST")
        }
    }

    fn frankfurter_body() -> String {
        r#"{"amount":1.0,"base":"EUR","date":"2024-06-03","rates":{"CHF":0.97,"USD":1.08,"GBP":0.85}}"#
            .to_string()
    }

    fn ecb_body() -> String {
        "<?xml version='1.0'?><Cube><Cube time='2024-06-03'><Cube currency='USD' rate='1.08'/><Cube currency='CHF' rate='0.97'/></Cube></Cube>".to_string()
    }

    #[test]
    fn frankfurter_cross_rate_and_ecb_fallback() {
        let mut gets = HashMap::new();
        gets.insert(
            FRANKFURTER_LATEST_URL.to_string(),
            HttpResponse {
                status: 200,
                body: frankfurter_body(),
            },
        );
        let http = MapHttp {
            gets,
            calls: Cell::new(0),
        };
        let provider = EcbFxProvider::new(http);
        let usd_chf = provider.fetch_rate("USD", "CHF", None).unwrap();
        assert_eq!(
            usd_chf.as_of_date,
            NaiveDate::from_ymd_opt(2024, 6, 3).unwrap()
        );
        assert_eq!(usd_chf.source, "frankfurter");
        let expected = Decimal::from_str("0.97").unwrap() / Decimal::from_str("1.08").unwrap();
        assert_eq!(usd_chf.rate, expected);
        let eur_chf = provider.fetch_rate("EUR", "CHF", None).unwrap();
        assert_eq!(eur_chf.rate, Decimal::from_str("0.97").unwrap());
        assert_eq!(provider.http.calls.get(), 1);

        let mut fallback = HashMap::new();
        fallback.insert(
            FRANKFURTER_LATEST_URL.to_string(),
            HttpResponse {
                status: 503,
                body: "down".to_string(),
            },
        );
        fallback.insert(
            ECB_DAILY_XML_URL.to_string(),
            HttpResponse {
                status: 200,
                body: ecb_body(),
            },
        );
        let provider = EcbFxProvider::new(MapHttp {
            gets: fallback,
            calls: Cell::new(0),
        });
        let quote = provider.fetch_rate("USD", "CHF", None).unwrap();
        assert_eq!(quote.source, "ecb");
        assert_eq!(
            quote.rate,
            Decimal::from_str("0.97").unwrap() / Decimal::from_str("1.08").unwrap()
        );
    }

    #[test]
    fn missing_currency_is_not_invented() {
        let table = parse_frankfurter_json(&frankfurter_body()).unwrap();
        assert!(matches!(
            cross_rate(&table, "USD", "JPY"),
            Err(Error::MissingFx { .. })
        ));
    }
}
