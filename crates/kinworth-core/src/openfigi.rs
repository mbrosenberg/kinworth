//! OpenFIGI ISIN-to-listing mapper. The free tier needs no API key.
//!
//! One listing is chosen per ISIN and stored in `instrument_listings`. A
//! manual override is left unchanged.

use rusqlite::Connection;
use serde_json::{json, Value};

use crate::currency::normalize_isin;
use crate::error::{Error, Result};
use crate::http::{post_json_retrying, MarketHttp};
use crate::listings::{get_listing, upsert_listing, InstrumentListing, OPENFIGI_LISTING_SOURCE};

/// OpenFIGI mapping endpoint.
pub const OPENFIGI_MAPPING_URL: &str = "https://api.openfigi.com/v3/mapping";

/// Free no-key tier accepts at most this many jobs in one request.
pub const OPENFIGI_BATCH_SIZE: usize = 10;

/// Preferred listing venues, in order. Swiss listings come first because the
/// ledger default base currency is CHF. A user override still wins.
const EXCHANGE_PREFERENCE: &[&str] = &[
    "SW", "SE", "VX", "GY", "GR", "GF", "GD", "NA", "LN", "LI", "US", "UW", "UN", "UA", "UP", "FP",
    "IM", "SM", "BB",
];

/// Map several ISINs. Existing rows, including overrides, are kept.
pub fn resolve_listings(
    conn: &Connection,
    http: &impl MarketHttp,
    isins: &[String],
) -> Result<Vec<InstrumentListing>> {
    let mut pending = Vec::new();
    let mut resolved = Vec::new();
    for isin in isins {
        let isin = normalize_isin(isin)?;
        if let Some(existing) = get_listing(conn, &isin)? {
            resolved.push(existing);
        } else if !pending.iter().any(|item| item == &isin) {
            pending.push(isin);
        }
    }
    for chunk in pending.chunks(OPENFIGI_BATCH_SIZE) {
        let mapped = map_isins(http, chunk)?;
        for (isin, choice) in chunk.iter().zip(mapped) {
            if let Some(choice) = choice {
                resolved.push(upsert_listing(
                    conn,
                    isin,
                    &choice.exchange,
                    &choice.symbol,
                    &choice.currency,
                    OPENFIGI_LISTING_SOURCE,
                )?);
            }
        }
    }
    Ok(resolved)
}

/// One listing chosen from an OpenFIGI mapping row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingChoice {
    pub exchange: String,
    pub symbol: String,
    pub currency: String,
}

fn map_isins(http: &impl MarketHttp, isins: &[String]) -> Result<Vec<Option<ListingChoice>>> {
    let jobs: Vec<Value> = isins
        .iter()
        .map(|isin| json!({ "idType": "ID_ISIN", "idValue": isin }))
        .collect();
    let body = serde_json::to_string(&jobs).map_err(|err| Error::Provider {
        provider: "openfigi",
        message: err.to_string(),
    })?;
    let response = post_json_retrying(http, OPENFIGI_MAPPING_URL, &body)?;
    if response.status == 429 {
        return Err(Error::Provider {
            provider: "openfigi",
            message: "rate limited".to_string(),
        });
    }
    if !(200..300).contains(&response.status) {
        return Err(Error::Provider {
            provider: "openfigi",
            message: format!("HTTP {}", response.status),
        });
    }
    parse_mapping_response(&response.body, isins.len())
}

/// Parse an OpenFIGI mapping payload into one choice per job.
pub fn parse_mapping_response(body: &str, expected: usize) -> Result<Vec<Option<ListingChoice>>> {
    let value: Value = serde_json::from_str(body).map_err(|err| Error::Provider {
        provider: "openfigi",
        message: err.to_string(),
    })?;
    let rows = value.as_array().ok_or_else(|| Error::Provider {
        provider: "openfigi",
        message: "mapping response is not an array".to_string(),
    })?;
    if rows.len() != expected {
        return Err(Error::Provider {
            provider: "openfigi",
            message: format!("expected {expected} mapping rows, got {}", rows.len()),
        });
    }
    let mut choices = Vec::with_capacity(rows.len());
    for row in rows {
        choices.push(choose_listing(row));
    }
    Ok(choices)
}

fn choose_listing(row: &Value) -> Option<ListingChoice> {
    let data = row.get("data")?.as_array()?;
    let mut ranked: Vec<(usize, ListingChoice)> = Vec::new();
    for item in data {
        let Some(symbol) = item.get("ticker").and_then(Value::as_str) else {
            continue;
        };
        let Some(exchange) = item.get("exchCode").and_then(Value::as_str) else {
            continue;
        };
        let symbol = symbol.trim();
        let exchange = exchange.trim();
        if symbol.is_empty() || exchange.is_empty() {
            continue;
        }
        let Some(currency) = item
            .get("currency")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|code| code.len() == 3)
            .map(|code| code.to_ascii_uppercase())
            .or_else(|| currency_for_exchange(exchange).map(str::to_string))
        else {
            continue;
        };
        let rank = exchange_rank(exchange, item);
        ranked.push((
            rank,
            ListingChoice {
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                currency,
            },
        ));
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().next().map(|(_, choice)| choice)
}

fn exchange_rank(exchange: &str, item: &Value) -> usize {
    let preferred = EXCHANGE_PREFERENCE
        .iter()
        .position(|code| *code == exchange)
        .unwrap_or(EXCHANGE_PREFERENCE.len() + 10);
    let kind = item
        .get("securityType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_uppercase();
    let etp_penalty = if kind.contains("ETP") || kind.contains("ETF") || kind.contains("FUND") {
        0
    } else {
        1
    };
    preferred * 2 + etp_penalty
}

/// Infer a quote currency from a common OpenFIGI exchange code.
pub fn currency_for_exchange(exchange: &str) -> Option<&'static str> {
    match exchange {
        "SW" | "SE" | "VX" => Some("CHF"),
        "GY" | "GR" | "GF" | "GD" | "NA" | "FP" | "IM" | "SM" | "BB" | "FH" | "AV" | "PL" => {
            Some("EUR")
        }
        "LN" | "LI" => Some("GBP"),
        "US" | "UW" | "UN" | "UA" | "UP" | "UQ" | "UR" => Some("USD"),
        "CN" | "CT" => Some("CAD"),
        "AU" => Some("AUD"),
        "JT" | "JP" => Some("JPY"),
        "HK" => Some("HKD"),
        "SS" => Some("SEK"),
        "NO" => Some("NOK"),
        "DC" => Some("DKK"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;
    use crate::listings::{get_listing, set_manual_listing};
    use crate::storage::open_in_memory;
    use std::cell::RefCell;

    struct StubHttp {
        body: String,
        posts: RefCell<u32>,
    }

    impl MarketHttp for StubHttp {
        fn get(&self, _url: &str) -> Result<HttpResponse> {
            unreachable!("OpenFIGI uses POST")
        }

        fn post_json(&self, url: &str, _body: &str) -> Result<HttpResponse> {
            assert_eq!(url, OPENFIGI_MAPPING_URL);
            *self.posts.borrow_mut() += 1;
            Ok(HttpResponse {
                status: 200,
                body: self.body.clone(),
            })
        }
    }

    #[test]
    fn prefers_swiss_etp_and_keeps_a_manual_override() {
        let body = r#"[{"data":[
            {"ticker":"SAMP","exchCode":"LN","securityType":"ETP"},
            {"ticker":"SAMP","exchCode":"SW","securityType":"ETP"},
            {"ticker":"SAMP","exchCode":"US","securityType":"ETP"}
        ]}]"#;
        let parsed = parse_mapping_response(body, 1).unwrap();
        let choice = parsed[0].as_ref().unwrap();
        assert_eq!(choice.exchange, "SW");
        assert_eq!(choice.currency, "CHF");

        let conn = open_in_memory().unwrap();
        let http = StubHttp {
            body: body.to_string(),
            posts: RefCell::new(0),
        };
        let isins = ["IE00SYNTH001".to_string()];
        let stored = resolve_listings(&conn, &http, &isins).unwrap().remove(0);
        assert_eq!(stored.symbol, "SAMP");
        assert_eq!(*http.posts.borrow(), 1);
        set_manual_listing(&conn, "IE00SYNTH001", "GY", "SAMP", "EUR").unwrap();
        let again = resolve_listings(&conn, &http, &isins).unwrap().remove(0);
        assert_eq!(again.exchange, "GY");
        assert_eq!(again.source, "manual");
        assert_eq!(*http.posts.borrow(), 1);
        assert_eq!(
            get_listing(&conn, "IE00SYNTH001")
                .unwrap()
                .unwrap()
                .currency,
            "EUR"
        );
    }

    #[test]
    fn unknown_exchange_listing_is_skipped_when_a_valid_listing_exists() {
        let body = r#"[{"data":[
            {"ticker":"SAMP","exchCode":"XX","securityType":"ETP"},
            {"ticker":"SAMP","exchCode":"SW","securityType":"ETP"},
            {"ticker":"SAMP","exchCode":"GY","securityType":"ETP"}
        ]}]"#;
        let parsed = parse_mapping_response(body, 1).unwrap();
        let choice = parsed[0].as_ref().expect("valid listing should be chosen");
        assert_eq!(choice.exchange, "SW");
        assert_eq!(choice.symbol, "SAMP");
        assert_eq!(choice.currency, "CHF");
    }
}
