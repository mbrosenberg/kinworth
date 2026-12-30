//! Refreshes in which two listings of one security contradict each other, or
//! in which one of them does not answer.

use std::cell::RefCell;

use super::*;
use crate::http::HttpResponse;
use crate::listings::upsert_listing;
use crate::storage::open_in_memory;

const ISIN: &str = "XX0000000001";
const PRIMARY: &str = "SYN1.SW";
const OTHER: &str = "SYN1.DE";

/// One Yahoo chart. A bar has a day, a close, and a volume.
#[derive(Clone)]
struct Chart {
    currency: &'static str,
    bars: Vec<(NaiveDate, f64, i64)>,
    live: (NaiveDate, f64),
}

impl Chart {
    /// Change the close `back` bars before the last one, and the live quote
    /// with the last one.
    fn with_close(mut self, back: usize, close: f64, volume: i64) -> Self {
        let index = self.bars.len() - 1 - back;
        self.bars[index].1 = close;
        self.bars[index].2 = volume;
        if back == 0 {
            self.live.1 = close;
        }
        self
    }

    fn body(&self, from: i64) -> String {
        let bars: Vec<_> = self
            .bars
            .iter()
            .filter(|(day, _, _)| unix_date(*day) >= from)
            .collect();
        let list = |text: &dyn Fn(&(NaiveDate, f64, i64)) -> String| {
            let items: Vec<String> = bars.iter().map(|bar| text(bar)).collect();
            items.join(",")
        };
        format!(
            r#"{{"chart":{{"result":[{{"meta":{{"currency":"{}","regularMarketPrice":{},"regularMarketTime":{}}},"timestamp":[{}],"indicators":{{"quote":[{{"close":[{}],"volume":[{}]}}]}}}}]}}}}"#,
            self.currency,
            self.live.1,
            unix_date(self.live.0),
            list(&|bar| unix_date(bar.0).to_string()),
            list(&|bar| bar.1.to_string()),
            list(&|bar| bar.2.to_string()),
        )
    }
}

/// Yahoo with the given charts, and one euro for 0.92 francs on every day.
#[derive(Default)]
struct Provider {
    charts: RefCell<BTreeMap<String, Chart>>,
    /// Requests of the primary listing that start at this second fail.
    failing: RefCell<Option<i64>>,
    seen: RefCell<Vec<String>>,
}

impl Provider {
    fn set(&self, symbol: &str, chart: Chart) {
        self.charts.borrow_mut().insert(symbol.to_string(), chart);
    }

    fn remove(&self, symbol: &str) -> Option<Chart> {
        self.charts.borrow_mut().remove(symbol)
    }
}

impl MarketHttp for Provider {
    fn get(&self, url: &str) -> Result<HttpResponse> {
        self.seen.borrow_mut().push(url.to_string());
        let value = |key: &str| {
            let (_, rest) = url.split_once(key)?;
            rest.split('&').next()
        };
        let charts = self.charts.borrow();
        let body = if let Some(base) = value("from=") {
            Some(format!(
                r#"{{"base":"{base}","rates":{{"2015-01-02":{{"CHF":"0.92"}}}}}}"#
            ))
        } else if url.contains("/search") {
            let quotes: Vec<String> = charts
                .keys()
                .map(|symbol| format!(r#"{{"symbol":"{symbol}","quoteType":"ETF"}}"#))
                .collect();
            Some(format!(r#"{{"quotes":[{}]}}"#, quotes.join(",")))
        } else {
            let path = url.split('?').next().unwrap();
            let symbol = path.rsplit('/').next().unwrap();
            let from = value("period1=").unwrap().parse().unwrap();
            charts
                .get(symbol)
                .filter(|_| symbol != PRIMARY || *self.failing.borrow() != Some(from))
                .map(|chart| chart.body(from))
        };
        Ok(HttpResponse {
            status: if body.is_some() { 200 } else { 404 },
            body: body.unwrap_or_default(),
        })
    }

    fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse> {
        Err(Error::Data("not used".to_string()))
    }
}

struct Ledger {
    conn: Connection,
    today: NaiveDate,
    http: Provider,
}

impl Ledger {
    /// A ledger with one purchase `ago` days ago.
    fn with_purchase(ago: i64) -> Self {
        let conn = open_in_memory().unwrap();
        let today = crate::settings::snapshot_today(&conn).unwrap();
        upsert_listing(&conn, ISIN, "SW", "SYN1", "CHF", "openfigi").unwrap();
        let account = crate::accounts::AccountInput {
            name: "Sample".to_string(),
            kind: "broker".to_string(),
            category: Some("free_assets".to_string()),
            owner_id: None,
            institution: None,
        };
        crate::accounts::create_account(&conn, account).unwrap();
        conn.execute(
            "INSERT INTO securities (isin, name, as_of) VALUES (?1, 'Synthetic', '2024-01-01')",
            params![ISIN],
        )
        .unwrap();
        let ledger = Self {
            conn,
            today,
            http: Provider::default(),
        };
        ledger.buy(ago);
        ledger
    }

    fn day(&self, ago: i64) -> NaiveDate {
        self.today - chrono::Duration::days(ago)
    }

    fn buy(&self, ago: i64) {
        self.conn
            .execute(
                "INSERT INTO transactions (
                    account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                    isin, value, value_currency, security_name, raw_type, imported_at
                 ) SELECT id, ?1, ?1, 'Buy', 'CHF', '100', '2', '200',
                    ?2, '200', 'CHF', 'Synthetic', 'Buy', ?1
                 FROM accounts WHERE kind = 'broker' LIMIT 1",
                params![self.day(ago).to_string(), ISIN],
            )
            .unwrap();
    }

    /// Closes that move a little around `level`, one per day.
    fn chart(&self, currency: &'static str, from: i64, to: i64, level: f64) -> Chart {
        let bars: Vec<_> = (to..=from)
            .rev()
            .map(|ago| (self.day(ago), level * (1.0 + 0.002 * (ago % 3) as f64), 10))
            .collect();
        let last = bars[bars.len() - 1];
        Chart {
            currency,
            live: (last.0, last.1),
            bars,
        }
    }

    /// Store a chart as the history that an earlier refresh has chosen.
    fn store(&self, symbol: &str, chart: &Chart) {
        let closes = parse_yahoo_daily_closes(&chart.body(0)).unwrap();
        let closes: Vec<_> = closes
            .into_iter()
            .map(|close| (close.date, close.price, close.currency))
            .collect();
        let range = (closes[0].0, self.today);
        store_closes(&self.conn, ISIN, symbol, &closes, range, true).unwrap();
        remember_coverage(&self.conn, &format!("checked:{ISIN}"), range.0).unwrap();
    }

    fn euro_rate(&self) {
        self.conn
            .execute(
                "INSERT INTO fx_rates
                    (base_currency, quote_currency, as_of_date, rate, source, fetched_at)
                 VALUES ('EUR', 'CHF', ?1, '0.92', 'ecb', ?1)",
                params![self.today.to_string()],
            )
            .unwrap();
    }

    /// Forget the whole fetch, as in a ledger of an earlier version.
    fn forget_check(&self) {
        self.conn
            .execute(
                "DELETE FROM historical_coverage WHERE series LIKE 'checked:%'",
                [],
            )
            .unwrap();
    }

    /// What the price refresh takes from the primary listing.
    fn quote(&self) -> (NaiveDate, Decimal, String) {
        let body = self.http.charts.borrow()[PRIMARY].body(0);
        parse_chart_live_quote(&body).unwrap()
    }

    fn live_price(&self, ago: i64, price: &str, source: &str) {
        let price = Decimal::from_str(price).unwrap();
        let quote = PriceQuote::new(ISIN, self.day(ago), price, "CHF", source, Utc::now());
        upsert_market_price(&self.conn, &quote.unwrap()).unwrap();
    }

    /// Refresh, and return the stored closes.
    fn refresh(&self) -> Vec<DatedClose> {
        self.http.seen.borrow_mut().clear();
        refresh_historical_market(&self.conn, &self.http).unwrap();
        historical_closes(&self.conn, ISIN).unwrap()
    }

    fn symbol(&self) -> String {
        history_series(&self.conn, ISIN).unwrap().unwrap().0
    }

    fn live(&self) -> DatedClose {
        latest_stored_live_quote(&self.conn, ISIN).unwrap().unwrap()
    }
}

#[test]
fn a_short_listing_does_not_replace_a_long_one_that_ended() {
    let ledger = Ledger::with_purchase(400);
    ledger
        .http
        .set(PRIMARY, ledger.chart("CHF", 400, 30, 100.0));
    assert_eq!(ledger.refresh().len(), 371);
    ledger.http.set(OTHER, ledger.chart("EUR", 40, 0, 108.0));
    assert_eq!(ledger.refresh().len(), 371);
}

#[test]
fn a_listing_that_goes_on_replaces_one_that_ended() {
    let ledger = Ledger::with_purchase(400);
    ledger
        .http
        .set(PRIMARY, ledger.chart("CHF", 400, 30, 100.0));
    ledger.http.set(OTHER, ledger.chart("EUR", 400, 0, 108.0));
    assert_eq!(ledger.refresh().len(), 401);
    assert_eq!(ledger.symbol(), OTHER);
}

#[test]
fn another_share_class_is_not_taken() {
    let ledger = Ledger::with_purchase(100);
    ledger.http.set(PRIMARY, ledger.chart("CHF", 100, 6, 100.0));
    ledger.http.set(OTHER, ledger.chart("EUR", 100, 0, 5.0));
    ledger.euro_rate();
    ledger.live_price(6, "100", YAHOO_SOURCE);
    ledger.refresh();
    assert_eq!(ledger.symbol(), PRIMARY);
    assert_eq!(ledger.live().2, "CHF");
}

#[test]
fn a_listing_out_of_reach_keeps_its_closes() {
    let ledger = Ledger::with_purchase(400);
    ledger
        .http
        .set(PRIMARY, ledger.chart("CHF", 400, 390, 100.0));
    ledger.store(OTHER, &ledger.chart("EUR", 400, 7, 108.0));
    assert_eq!(ledger.refresh().len(), 394);
    ledger.http.set(OTHER, ledger.chart("EUR", 400, 0, 108.0));
    assert_eq!(ledger.refresh().len(), 401);
}

#[test]
fn a_frozen_primary_does_not_return_while_the_other_is_out_of_reach() {
    let ledger = Ledger::with_purchase(60);
    let mut frozen = ledger.chart("CHF", 60, 0, 50.0);
    for bar in &mut frozen.bars {
        bar.1 = 50.0;
    }
    frozen.live.1 = 62.0;
    ledger.http.set(PRIMARY, frozen);
    ledger.store(OTHER, &ledger.chart("EUR", 60, 7, 67.0));
    assert_eq!(ledger.refresh().len(), 54);
    assert_eq!(ledger.symbol(), OTHER);
}

#[test]
fn a_shorter_answer_does_not_shorten_the_history() {
    let ledger = Ledger::with_purchase(400);
    ledger
        .http
        .set(PRIMARY, ledger.chart("CHF", 400, 10, 100.0));
    ledger.refresh();
    ledger.http.set(PRIMARY, ledger.chart("CHF", 10, 10, 100.0));
    assert_eq!(ledger.refresh().len(), 391);
}

#[test]
fn a_real_move_does_not_bring_the_wrong_currency_back() {
    let ledger = Ledger::with_purchase(20);
    // The primary listing prints euro closes and a franc quote, all as francs.
    let print = |ago: i64, before: f64, last: f64| {
        let euros = ledger
            .chart("EUR", 20, ago, 100.0)
            .with_close(1, before, 10)
            .with_close(0, last, 10);
        let mut mixed = euros.clone().with_close(0, last * 0.92, 10);
        mixed.currency = "CHF";
        ledger.http.set(OTHER, euros);
        ledger.http.set(PRIMARY, mixed);
    };
    for (ago, before, last) in [(2, 100.0, 100.0), (1, 100.0, 107.0), (0, 107.0, 107.2)] {
        print(ago, before, last);
        let closes = ledger.refresh();
        assert_eq!(ledger.symbol(), OTHER);
        assert!(closes.iter().all(|(_, _, currency)| currency == "EUR"));
    }
}

#[test]
fn older_days_are_requested_again_after_a_failure() {
    let ledger = Ledger::with_purchase(20);
    ledger.http.set(OTHER, ledger.chart("EUR", 200, 0, 108.0));
    ledger.refresh();
    ledger
        .http
        .set(PRIMARY, ledger.chart("CHF", 200, 190, 100.0));
    ledger.buy(200);
    let other = ledger.http.remove(OTHER).unwrap();
    assert_eq!(ledger.refresh().len(), 21);
    ledger.http.set(OTHER, other);
    assert_eq!(ledger.refresh().len(), 201);
}

#[test]
fn a_traded_spike_is_kept_and_the_history_fetched_once() {
    let ledger = Ledger::with_purchase(100);
    let spike = ledger.chart("CHF", 100, 0, 100.0).with_close(50, 115.0, 10);
    ledger.http.set(PRIMARY, spike);
    let from = unix_date(ledger.day(100));
    let to = unix_date(ledger.today.succ_opt().unwrap());
    let whole = yahoo_daily_history_url(PRIMARY, from, to);
    let requested: Vec<bool> = (0..3)
        .map(|_| {
            let closes = ledger.refresh();
            assert_eq!(closes[50].1, Decimal::from(115));
            ledger.http.seen.borrow().contains(&whole)
        })
        .collect();
    assert_eq!(requested, [true, false, false]);
}

#[test]
fn a_misprint_does_not_return_at_the_edge_of_the_window() {
    let ledger = Ledger::with_purchase(100);
    let misprint = ledger.chart("CHF", 100, 0, 100.0).with_close(7, 130.0, 0);
    ledger.http.set(PRIMARY, misprint);
    for _ in 0..3 {
        let closes = ledger.refresh();
        assert_eq!(closes.len(), 100);
        assert!(closes.iter().all(|close| close.0 != ledger.day(7)));
    }
}

#[test]
fn a_misprint_on_the_last_day_does_not_become_the_live_quote() {
    let ledger = Ledger::with_purchase(30);
    let mut misprint = ledger.chart("CHF", 30, 0, 90.0).with_close(0, 120.8, 0);
    misprint.live = (ledger.day(1), 90.0);
    ledger.http.set(PRIMARY, misprint);
    ledger.live_price(1, "90", YAHOO_SOURCE);
    assert_eq!(ledger.refresh().len(), 30);
    assert_eq!(ledger.live().1, Decimal::from(90));
}

#[test]
fn a_quiet_price_is_no_reason_to_take_a_short_listing() {
    let ledger = Ledger::with_purchase(300);
    let quiet = (0..6).fold(ledger.chart("CHF", 300, 0, 100.0), |chart, back| {
        chart.with_close(back, 100.0, 10)
    });
    ledger.http.set(PRIMARY, quiet);
    ledger.refresh();
    ledger.http.set(OTHER, ledger.chart("EUR", 10, 0, 108.0));
    assert_eq!(ledger.refresh().len(), 301);
}

#[test]
fn an_older_trade_elsewhere_does_not_deny_a_real_move() {
    let ledger = Ledger::with_purchase(300);
    let moved = ledger.chart("CHF", 300, 0, 100.0).with_close(0, 96.0, 10);
    ledger.http.set(PRIMARY, moved);
    // Reaches back far enough, but had its last trade four days ago.
    ledger.http.set(OTHER, ledger.chart("EUR", 300, 4, 104.5));
    ledger.refresh();
    assert_eq!(ledger.symbol(), PRIMARY);
}

#[test]
fn a_failed_request_for_the_whole_history_keeps_the_updated_one() {
    let ledger = Ledger::with_purchase(300);
    ledger.http.set(PRIMARY, ledger.chart("CHF", 300, 0, 100.0));
    ledger.refresh();
    let moved = ledger.chart("CHF", 300, 0, 100.0).with_close(0, 96.0, 10);
    ledger.http.set(PRIMARY, moved);
    *ledger.http.failing.borrow_mut() = Some(unix_date(ledger.day(300)));
    ledger.http.set(OTHER, ledger.chart("EUR", 6, 2, 108.0));
    let closes = ledger.refresh();
    assert_eq!(closes.len(), 301);
    assert_eq!(closes[300].1, Decimal::from(96));
}

#[test]
fn a_renamed_ticker_keeps_the_old_closes() {
    let ledger = Ledger::with_purchase(400);
    ledger.store(PRIMARY, &ledger.chart("CHF", 400, 6, 100.0));
    upsert_listing(&ledger.conn, ISIN, "SW", "NEW1", "CHF", "openfigi").unwrap();
    ledger.http.set("NEW1.SW", ledger.chart("CHF", 2, 0, 100.0));
    assert_eq!(ledger.refresh().len(), 395);
    ledger
        .http
        .set("NEW1.SW", ledger.chart("CHF", 400, 0, 100.0));
    assert_eq!(ledger.refresh().len(), 401);
    assert_eq!(ledger.symbol(), "NEW1.SW");
}

#[test]
fn a_ticker_set_by_hand_replaces_the_stored_listing() {
    let ledger = Ledger::with_purchase(100);
    ledger.store(OTHER, &ledger.chart("CHF", 100, 0, 5.0));
    ledger
        .conn
        .execute(
            "UPDATE historical_security_series SET updated_at = '2020-01-01T00:00:00Z'",
            [],
        )
        .unwrap();
    crate::listings::set_manual_listing(&ledger.conn, ISIN, "SW", "SYN1", "CHF").unwrap();
    ledger.http.set(OTHER, ledger.chart("CHF", 100, 0, 5.0));
    ledger.http.set(PRIMARY, ledger.chart("CHF", 80, 0, 100.0));
    assert_eq!(ledger.refresh().len(), 81);
    assert_eq!(ledger.symbol(), PRIMARY);
}

#[test]
fn a_price_by_hand_does_not_judge_the_closes() {
    let ledger = Ledger::with_purchase(30);
    ledger.http.set(PRIMARY, ledger.chart("CHF", 30, 7, 100.0));
    ledger.live_price(0, "120", "manual");
    for _ in 0..2 {
        assert_eq!(ledger.refresh().len(), 24);
        assert_eq!(ledger.live().1, Decimal::from(120));
    }
}

/// Euro closes without a trade under a franc label, last traded yesterday.
fn untraded_euros(ledger: &Ledger) -> Chart {
    let mut chart = ledger.chart("CHF", 30, 0, 100.0);
    for bar in &mut chart.bars {
        bar.2 = 0;
    }
    chart.live = (ledger.day(1), 92.0);
    chart
}

#[test]
fn closes_without_a_trade_do_not_replace_the_market_price() {
    let ledger = Ledger::with_purchase(30);
    ledger.http.set(PRIMARY, untraded_euros(&ledger));
    ledger.http.set(OTHER, ledger.chart("EUR", 30, 0, 100.0));
    assert_eq!(ledger.quote().1, Decimal::from(92));
    ledger.refresh();
    assert_eq!(ledger.symbol(), OTHER);
}

#[test]
fn two_misprints_in_a_row_do_not_become_the_live_quote() {
    let ledger = Ledger::with_purchase(30);
    let mut chart = ledger
        .chart("CHF", 30, 0, 92.0)
        .with_close(1, 100.0, 0)
        .with_close(0, 100.2, 0);
    chart.live = (ledger.day(2), 92.0);
    ledger.http.set(PRIMARY, chart);
    ledger.live_price(2, "92", YAHOO_SOURCE);
    assert_eq!(ledger.refresh().len(), 29);
    assert_eq!(ledger.live().1, Decimal::from(92));
}

#[test]
fn a_misprint_of_an_earlier_version_is_removed() {
    let ledger = Ledger::with_purchase(30);
    let mut chart = ledger.chart("CHF", 30, 0, 90.0).with_close(0, 120.8, 0);
    ledger.store(
        PRIMARY,
        &ledger.chart("CHF", 30, 0, 90.0).with_close(0, 120.8, 10),
    );
    ledger.forget_check();
    chart.live = (ledger.day(1), 90.0);
    ledger.http.set(PRIMARY, chart);
    ledger.live_price(1, "90", YAHOO_SOURCE);
    assert_eq!(ledger.refresh().len(), 30);
    assert_eq!(ledger.live().1, Decimal::from(90));
}

#[test]
fn a_misprint_that_was_the_last_bar_is_removed_later() {
    let ledger = Ledger::with_purchase(100);
    ledger.store(
        PRIMARY,
        &ledger.chart("CHF", 100, 3, 90.0).with_close(0, 120.8, 10),
    );
    let chart = ledger.chart("CHF", 100, 0, 90.0).with_close(3, 120.8, 0);
    ledger.http.set(PRIMARY, chart);
    let closes = ledger.refresh();
    assert!(closes.iter().all(|close| close.1 < Decimal::from(100)));
}

#[test]
fn an_empty_answer_does_not_let_another_share_class_in() {
    for (ended, market) in [(6, 100.0), (1, 96.0)] {
        let ledger = Ledger::with_purchase(100);
        ledger.store(PRIMARY, &ledger.chart("CHF", 100, ended, 100.0));
        ledger.live_price(ended, "100", YAHOO_SOURCE);
        ledger.euro_rate();
        let mut empty = ledger.chart("CHF", 100, 0, market);
        empty.bars.clear();
        ledger.http.set(PRIMARY, empty);
        ledger.http.set(OTHER, ledger.chart("EUR", 100, 0, 5.0));
        ledger.refresh();
        assert_eq!(ledger.symbol(), PRIMARY);
        assert_eq!(ledger.live().1, Decimal::from(100));
    }
}

#[test]
fn a_short_answer_does_not_count_as_the_whole_history() {
    let ledger = Ledger::with_purchase(20);
    ledger.http.set(PRIMARY, ledger.chart("CHF", 200, 0, 100.0));
    ledger.refresh();
    ledger.buy(200);
    ledger.http.set(PRIMARY, ledger.chart("CHF", 5, 0, 100.0));
    assert_eq!(ledger.refresh().len(), 21);
    ledger.http.set(PRIMARY, ledger.chart("CHF", 200, 0, 100.0));
    assert_eq!(ledger.refresh().len(), 201);
}

#[test]
fn an_older_purchase_on_a_moving_day_keeps_the_chosen_listing() {
    let ledger = Ledger::with_purchase(20);
    ledger.store(OTHER, &ledger.chart("EUR", 20, 1, 100.0));
    let euros = ledger
        .chart("EUR", 200, 0, 100.0)
        .with_close(1, 100.0, 10)
        .with_close(0, 107.0, 10);
    let mut mixed = euros.clone().with_close(0, 107.0 * 0.92, 10);
    mixed.currency = "CHF";
    ledger.http.set(OTHER, euros);
    ledger.http.set(PRIMARY, mixed);
    ledger.buy(200);
    assert_eq!(ledger.refresh().len(), 201);
    assert_eq!(ledger.symbol(), OTHER);
}

#[test]
fn a_young_listing_gives_way_to_the_longer_primary_one() {
    let ledger = Ledger::with_purchase(20);
    ledger.store(OTHER, &ledger.chart("EUR", 20, 1, 100.0));
    ledger.http.set(OTHER, ledger.chart("EUR", 100, 0, 100.0));
    ledger.buy(400);
    // Another price level is not the same security.
    ledger.http.set(PRIMARY, ledger.chart("CHF", 400, 0, 50.0));
    assert_eq!(ledger.refresh().len(), 101);
    ledger.http.set(PRIMARY, ledger.chart("CHF", 400, 0, 92.0));
    ledger.forget_check();
    assert_eq!(ledger.refresh().len(), 401);
    assert_eq!(ledger.symbol(), PRIMARY);
}

#[test]
fn closes_from_before_the_first_purchase_are_kept() {
    let ledger = Ledger::with_purchase(400);
    ledger.buy(50);
    ledger.http.set(PRIMARY, ledger.chart("CHF", 400, 0, 100.0));
    assert_eq!(ledger.refresh().len(), 401);
    let first = ledger.day(400).to_string();
    ledger
        .conn
        .execute(
            "DELETE FROM transactions WHERE trade_date = ?1",
            params![first],
        )
        .unwrap();
    ledger.forget_check();
    assert_eq!(ledger.refresh().len(), 401);
}

#[test]
fn closes_from_before_a_split_stay_unadjusted() {
    let ledger = Ledger::with_purchase(100);
    let mut stored = ledger.chart("CHF", 100, 1, 100.0);
    for bar in &mut stored.bars {
        if bar.0 < ledger.day(30) {
            bar.1 *= 10.0;
        }
    }
    ledger.store(PRIMARY, &stored);
    ledger.forget_check();
    ledger.buy(30);
    ledger
        .conn
        .execute(
            "UPDATE transactions SET raw_type = 'Split', shares = '10', price = '0', amount = '0'
             WHERE trade_date = ?1",
            params![ledger.day(30).to_string()],
        )
        .unwrap();
    ledger.http.set(PRIMARY, ledger.chart("CHF", 100, 0, 100.0));
    let closes = ledger.refresh();
    assert_eq!(closes.len(), 101);
    assert!(closes[10].1 >= Decimal::from(1000));
    assert!(closes[90].1 < Decimal::from(101));
}

#[test]
fn the_live_quote_follows_a_listing_that_replaced_a_frozen_one() {
    let ledger = Ledger::with_purchase(60);
    ledger.euro_rate();
    let mut frozen = ledger.chart("CHF", 60, 0, 100.0);
    let mut other = ledger.chart("EUR", 60, 0, 100.0 / 0.92);
    for (index, bar) in frozen.bars.iter_mut().enumerate() {
        if index >= 52 {
            *bar = (bar.0, 100.0, 0);
            other.bars[index].1 = 130.0 + (index % 2) as f64;
        }
    }
    other.bars[52].1 = 100.0 / 0.92;
    other.live.1 = 130.0;
    frozen.live = (ledger.day(0), 100.0);
    ledger.http.set(PRIMARY, frozen);
    ledger.http.set(OTHER, other);
    ledger.live_price(0, "100", YAHOO_SOURCE);
    ledger.refresh();
    assert_eq!(ledger.symbol(), OTHER);
    assert_eq!(ledger.live().1, Decimal::from(130));
}

#[test]
fn an_older_last_trade_still_beats_closes_without_one() {
    let ledger = Ledger::with_purchase(30);
    let mut chart = untraded_euros(&ledger);
    chart.live = (ledger.day(8), 92.0);
    ledger.http.set(PRIMARY, chart);
    ledger.http.set(OTHER, ledger.chart("EUR", 30, 0, 100.0));
    assert_eq!(ledger.quote().1, Decimal::from(92));
    ledger.refresh();
    assert_eq!(ledger.symbol(), OTHER);
}

#[test]
fn a_frozen_listing_is_replaced_on_the_day_of_the_move() {
    let ledger = Ledger::with_purchase(60);
    let frozen = (1..7).fold(ledger.chart("CHF", 60, 0, 90.0), |chart, back| {
        chart.with_close(back, 90.0, 10)
    });
    ledger.http.set(PRIMARY, frozen.with_close(0, 94.0, 10));
    let other = ledger.chart("EUR", 60, 0, 90.5 / 0.92);
    ledger.http.set(OTHER, other.with_close(0, 94.0 / 0.92, 10));
    ledger.refresh();
    assert_eq!(ledger.symbol(), OTHER);
}
