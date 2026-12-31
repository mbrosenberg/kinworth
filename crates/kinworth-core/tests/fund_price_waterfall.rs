use std::cell::RefCell;
use std::collections::HashMap;
use std::str::FromStr;

use chrono::{Duration, Utc};
use kinworth_core::{
    fuw_fund_url, get_position_detail, import_bytes, list_fx_rates, list_market_prices,
    onvista_search_url, open_in_memory, refresh_market_data, swiss_fund_data_details_url,
    swiss_fund_data_suggestions_url, yahoo_search_url, DepotCsvParser, HttpResponse, MarketHttp,
    PositionQuery, RefreshMode,
};
use rust_decimal::Decimal;

fn recent_iso() -> String {
    (Utc::now().date_naive() - Duration::days(1))
        .format("%Y-%m-%d")
        .to_string()
}

fn recent_dmy() -> String {
    (Utc::now().date_naive() - Duration::days(1))
        .format("%d.%m.%Y")
        .to_string()
}

fn csv(isin: &str, currency: &str, name: &str) -> Vec<u8> {
    format!(
        "date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n2024-01-15,Buy,{currency},9,4,36,,,{isin},36,CHF,{name}\n"
    )
    .into_bytes()
}

struct MapHttp {
    gets: HashMap<String, HttpResponse>,
    seen: RefCell<Vec<String>>,
}

impl MarketHttp for MapHttp {
    fn get(&self, url: &str) -> Result<HttpResponse, kinworth_core::Error> {
        self.seen.borrow_mut().push(url.to_string());
        if url == kinworth_core::FRANKFURTER_LATEST_URL {
            return Ok(HttpResponse {
                status: 200,
                body: r#"{"amount":1.0,"base":"EUR","date":"2026-12-18","rates":{"CHF":0.94,"USD":1.08,"GBP":0.85}}"#
                    .to_string(),
            });
        }
        self.gets
            .get(url)
            .cloned()
            .ok_or_else(|| kinworth_core::Error::Provider {
                provider: "http",
                message: format!("offline {url}"),
            })
    }

    fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse, kinworth_core::Error> {
        Ok(HttpResponse {
            status: 200,
            body: r#"[{"warning":"No identifier found."}]"#.to_string(),
        })
    }
}

fn yahoo_miss(isin: &str) -> (String, HttpResponse) {
    (
        yahoo_search_url(isin),
        HttpResponse {
            status: 200,
            body: r#"{"quotes":[]}"#.to_string(),
        },
    )
}

#[test]
fn refresh_prices_an_unlisted_usd_fund_from_a_fallback_and_converts_to_chf() {
    let mut conn = open_in_memory().unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("synthetic.csv"),
        &csv("IE0000000001", "USD", "Sample International Fund"),
    )
    .unwrap();

    let dmy = recent_dmy();
    let mut gets = HashMap::new();
    gets.extend([yahoo_miss("IE0000000001")]);
    gets.insert(
        fuw_fund_url("IE0000000001"),
        HttpResponse {
            status: 200,
            body: format!(
                r#"<span>Kursdaten</span><span>{dmy}</span><dt>Kurs SIX Swiss Exchange in USD</dt><dd>20.10</dd><dt>NAV in USD</dt><dd>20.00</dd>"#
            ),
        },
    );
    let http = MapHttp {
        gets,
        seen: RefCell::new(Vec::new()),
    };

    let report = refresh_market_data(&conn, &http, RefreshMode::Explicit).unwrap();
    assert_eq!(report.prices_updated, 1);
    assert_eq!(report.prices_failed, 0);

    let prices = list_market_prices(&conn, Some("IE0000000001")).unwrap();
    assert_eq!(prices.len(), 1);
    assert_eq!(prices[0].source, "fuw");
    assert_eq!(prices[0].currency, "USD");
    assert_eq!(prices[0].price, Decimal::from_str("20").unwrap());

    let fx = list_fx_rates(&conn).unwrap();
    assert!(fx
        .iter()
        .any(|quote| quote.base_currency == "USD" && quote.quote_currency == "CHF"));

    let detail = get_position_detail(
        &conn,
        &PositionQuery {
            kind: "security".to_string(),
            account_key: "Sample".to_string(),
            instrument: "IE0000000001".to_string(),
        },
    )
    .unwrap();
    assert_eq!(detail.price_source.as_deref(), Some("fuw"));
    assert_eq!(detail.native_currency, "USD");
    assert!(detail.market_value_base.is_some());
    assert!(!detail.missing_fx);
}

#[test]
fn refresh_continues_after_one_holding_fails_every_provider() {
    let mut conn = open_in_memory().unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("missing.csv"),
        &csv("CH0000000002", "CHF", "Sample Missing Fund"),
    )
    .unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("priced.csv"),
        &csv("CH0000000001", "CHF", "Sample Priced Fund"),
    )
    .unwrap();

    let dmy = recent_dmy();
    let mut gets = HashMap::new();
    gets.extend([yahoo_miss("CH0000000001"), yahoo_miss("CH0000000002")]);
    gets.insert(
        fuw_fund_url("CH0000000001"),
        HttpResponse {
            status: 200,
            body: format!(
                r#"<span>Kursdaten</span><span>{dmy}</span><dt>Kurs SIX Swiss Exchange in CHF</dt><dd>12.40</dd><dt>NAV in CHF</dt><dd>12.50</dd>"#
            ),
        },
    );
    let http = MapHttp {
        gets,
        seen: RefCell::new(Vec::new()),
    };

    let report = refresh_market_data(&conn, &http, RefreshMode::Explicit).unwrap();
    assert_eq!(report.prices_updated, 1);
    assert_eq!(report.prices_failed, 1);
    assert!(report
        .failed_prices
        .iter()
        .any(|failure| failure.instrument == "CH0000000002"));

    let priced = list_market_prices(&conn, Some("CH0000000001")).unwrap();
    assert_eq!(priced[0].source, "fuw");
    assert_eq!(priced[0].price, Decimal::from_str("12.50").unwrap());
    assert!(list_market_prices(&conn, Some("CH0000000002"))
        .unwrap()
        .is_empty());

    let detail = get_position_detail(
        &conn,
        &PositionQuery {
            kind: "security".to_string(),
            account_key: "Sample".to_string(),
            instrument: "CH0000000001".to_string(),
        },
    )
    .unwrap();
    assert_eq!(detail.price_source.as_deref(), Some("fuw"));
}

#[test]
fn stale_quote_is_ignored_during_refresh() {
    let mut conn = open_in_memory().unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("synthetic.csv"),
        &csv("CH0000000001", "CHF", "Sample Swiss Fund"),
    )
    .unwrap();

    let stale = (Utc::now().date_naive() - Duration::days(60)).format("%d.%m.%Y");
    let recent = recent_iso();
    let mut gets = HashMap::new();
    gets.extend([yahoo_miss("CH0000000001")]);
    gets.insert(
        fuw_fund_url("CH0000000001"),
        HttpResponse {
            status: 200,
            body: format!(
                r#"<span>Kursdaten</span><span>{stale}</span><dt>NAV in CHF</dt><dd>10.00</dd>"#
            ),
        },
    );
    gets.insert(
        swiss_fund_data_suggestions_url("CH0000000001"),
        HttpResponse {
            status: 200,
            body: r#"{"groups":{"shareClasses":[{"id":"id-1","shareClassIsin":"CH0000000001","shareClassLifecycle":"ACTIVE"}]}}"#
                .to_string(),
        },
    );
    gets.insert(
        swiss_fund_data_details_url("id-1"),
        HttpResponse {
            status: 200,
            body: format!(
                r#"{{"isAccessRestricted":false,"priceData":{{"nav":{{"value":13.40,"referenceDate":"{recent}"}}}},"staticData":{{"shareClassCurrency":"CHF"}}}}"#
            ),
        },
    );
    let http = MapHttp {
        gets,
        seen: RefCell::new(Vec::new()),
    };
    let report = refresh_market_data(&conn, &http, RefreshMode::Explicit).unwrap();
    assert_eq!(report.prices_updated, 1);
    let prices = list_market_prices(&conn, Some("CH0000000001")).unwrap();
    assert_eq!(prices[0].source, "swissfunddata");
    assert_eq!(prices[0].price, Decimal::from_str("13.40").unwrap());
}

#[test]
fn swiss_fund_data_and_onvista_urls_are_part_of_the_public_waterfall() {
    assert!(swiss_fund_data_suggestions_url("CH0000000001").contains("suggestions?q=CH0000000001"));
    assert!(swiss_fund_data_details_url("id-1").ends_with("/id-1/details"));
    assert!(onvista_search_url("IE0000000001").contains("searchValue=IE0000000001"));
}
