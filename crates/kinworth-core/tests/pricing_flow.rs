mod common;

use common::dec;
use kinworth_core::{
    get_base_currency, get_position_detail, import_bytes, list_account_cash, open_in_memory,
    open_path, record_net_worth_snapshot, render_valuation, set_account_cash, set_account_owner,
    set_cash_balance, set_manual_fx_rate, set_manual_price, CachePolicy, CachingPricingService,
    DepotCsvParser, NoopProvider, PositionQuery, ValuationGap, DEFAULT_PERSON_A, DEFAULT_PERSON_B,
};
use rust_decimal::Decimal;

fn header() -> &'static [u8] {
    b"date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n"
}

fn csv(row: &str) -> Vec<u8> {
    let mut bytes = header().to_vec();
    bytes.extend(row.as_bytes());
    bytes
}

struct TempDb {
    path: std::path::PathBuf,
}

impl TempDb {
    fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self {
            path: std::env::temp_dir().join(format!(
                "kinworth-pricing-{}-{nanos}.db",
                std::process::id()
            )),
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[test]
fn portfolio_converts_holdings_and_cash_into_the_base_currency() {
    let db = TempDb::new();
    let mut conn = open_path(&db.path).unwrap();
    assert_eq!(get_base_currency(&conn).unwrap(), "CHF");

    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Growth",
        Some("growth.csv"),
        &csv("2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund\n"),
    )
    .unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Income",
        Some("income.csv"),
        &csv("2024-02-01,Buy,CHF,10,2,20,,,CH00SYNTH001,20,CHF,Sample CHF Fund\n"),
    )
    .unwrap();
    set_cash_balance(&conn, "Growth", dec("100")).unwrap();
    set_cash_balance(&conn, "Income", dec("50")).unwrap();
    set_manual_price(&conn, "US00SYNTH001", "2024-06-01", dec("12"), "USD", None).unwrap();
    set_manual_price(&conn, "CH00SYNTH001", "2024-06-01", dec("11"), "CHF", None).unwrap();
    set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0.9"), None).unwrap();
    set_manual_fx_rate(&conn, "USD", "EUR", "2024-06-01", dec("0.8"), None).unwrap();
    set_manual_fx_rate(&conn, "CHF", "EUR", "2024-06-01", dec("0.95"), None).unwrap();

    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let policy = CachePolicy::default();
    let chf = engine.value_portfolio(&conn, None, &policy).unwrap();
    assert_eq!(chf.base_currency, "CHF");
    assert_eq!(chf.positions[0].market_value, Some(dec("43.2")));
    assert_eq!(chf.positions[0].unrealized_pnl, Some(dec("7.2")));
    assert_eq!(chf.positions[1].market_value, Some(dec("22")));
    assert_eq!(chf.positions[1].unrealized_pnl, Some(dec("2")));
    assert_eq!(chf.cash_total, Some(dec("150")));
    assert_eq!(chf.positions_market_value, Some(dec("65.2")));
    assert_eq!(chf.portfolio_total, Some(dec("215.2")));
    assert_eq!(chf.unrealized_pnl, Some(dec("9.2")));
    let text = render_valuation(&chf);
    assert!(text.contains("Base currency: CHF\n"));
    assert!(text.contains("  portfolio: 215.2\n"));
    assert!(text.contains("  unrealized P&L: 9.2\n"));

    drop(conn);
    let conn = open_path(&db.path).unwrap();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('base_currency', 'EUR')
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
    assert_eq!(get_base_currency(&conn).unwrap(), "CHF");
    let again = engine.value_portfolio(&conn, None, &policy).unwrap();
    assert_eq!(again.base_currency, "CHF");
    assert_eq!(again.portfolio_total, Some(dec("215.2")));
}

#[test]
fn missing_price_keeps_valued_totals_and_missing_fx_can_empty_the_book() {
    let db = TempDb::new();
    let mut conn = open_path(&db.path).unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Growth",
        None,
        &csv("2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund\n"),
    )
    .unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Growth",
        None,
        &csv("2024-03-01,Buy,CHF,5,1,5,,,XX00SYNTH003,5,CHF,Sample Unpriced Fund\n"),
    )
    .unwrap();
    set_cash_balance(&conn, "Growth", dec("100")).unwrap();
    set_manual_price(&conn, "US00SYNTH001", "2024-06-01", dec("12"), "USD", None).unwrap();
    set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0.9"), None).unwrap();

    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let valued = engine
        .value_portfolio(&conn, None, &CachePolicy::default())
        .unwrap();
    assert_eq!(valued.positions[0].market_value, Some(dec("43.2")));
    assert!(valued.positions[1].price.is_none());
    assert!(valued.positions[1].market_value.is_none());
    assert!(valued.positions[1].unrealized_pnl.is_none());
    assert!(matches!(
        valued.positions[1].gap,
        Some(ValuationGap::MissingPrice { .. })
    ));
    assert_eq!(valued.positions_market_value, Some(dec("43.2")));
    assert_eq!(valued.cash_total, Some(dec("100")));
    assert_eq!(valued.portfolio_total, Some(dec("143.2")));
    assert_eq!(valued.unrealized_pnl, Some(dec("7.2")));
    assert_eq!(valued.unpriced_position_count, 1);
    assert_eq!(valued.missing_price_count, 1);
    let text = render_valuation(&valued);
    assert!(text.contains("    price: missing\n"));
    assert!(text.contains("gap: no price for XX00SYNTH003"));
    assert!(text.contains("  portfolio: 143.2\n"));

    set_account_cash(&conn, "Growth", "GBP", dec("5")).unwrap();
    let missing_fx = engine
        .value_portfolio(&conn, None, &CachePolicy::default())
        .unwrap();
    let gbp = missing_fx
        .cash
        .iter()
        .find(|line| line.currency == "GBP")
        .unwrap();
    assert!(gbp.amount_base.is_none());
    assert!(matches!(gbp.gap, Some(ValuationGap::MissingFx { .. })));
    assert_eq!(missing_fx.positions[0].market_value, Some(dec("43.2")));
    assert_eq!(missing_fx.cash_total, Some(dec("100")));
    assert_eq!(missing_fx.missing_fx_count, 1);
    assert!(render_valuation(&missing_fx).contains("gap: no FX rate from GBP to CHF"));
}

#[test]
fn multi_currency_cash_converts_into_chf_and_survives_reimport() {
    let mut conn = open_in_memory().unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Growth",
        Some("growth.csv"),
        &csv("2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund\n"),
    )
    .unwrap();
    set_account_cash(&conn, "Growth", "CHF", dec("100")).unwrap();
    set_account_cash(&conn, "Growth", "USD", dec("40")).unwrap();
    set_account_cash(&conn, "Growth", "EUR", dec("10")).unwrap();
    set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0.9"), None).unwrap();
    set_manual_fx_rate(&conn, "EUR", "CHF", "2024-06-01", dec("0.95"), None).unwrap();
    set_manual_fx_rate(&conn, "CHF", "EUR", "2024-06-01", dec("1.05"), None).unwrap();
    set_manual_fx_rate(&conn, "USD", "EUR", "2024-06-01", dec("0.8"), None).unwrap();

    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let chf = engine
        .value_portfolio(&conn, None, &CachePolicy::default())
        .unwrap();
    assert_eq!(chf.base_currency, "CHF");
    assert_eq!(chf.cash[0].currency, "CHF");
    assert_eq!(chf.cash[0].amount_base, Some(dec("100")));
    assert_eq!(chf.cash[1].currency, "EUR");
    assert_eq!(chf.cash[1].amount_base, Some(dec("9.5")));
    assert_eq!(chf.cash[2].currency, "USD");
    assert_eq!(chf.cash[2].amount_base, Some(dec("36")));
    assert_eq!(chf.account_cash[0].total_base, Some(dec("145.5")));
    assert_eq!(chf.cash_total, Some(dec("145.5")));
    let text = render_valuation(&chf);
    assert!(text.contains("    balance USD: 40\n"));
    assert!(text.contains("    converted (CHF): 36\n"));
    assert!(text.contains("    cash total (CHF): 145.5\n"));

    set_account_cash(&conn, "Growth", "GBP", dec("5")).unwrap();
    let missing = engine
        .value_portfolio(&conn, None, &CachePolicy::default())
        .unwrap();
    let gbp = missing
        .cash
        .iter()
        .find(|line| line.currency == "GBP")
        .unwrap();
    assert!(gbp.amount_base.is_none());
    assert!(matches!(gbp.gap, Some(ValuationGap::MissingFx { .. })));
    assert_eq!(missing.account_cash[0].total_base, Some(dec("145.5")));
    assert_eq!(missing.cash_total, Some(dec("145.5")));
    assert_eq!(missing.missing_fx_count, 1);
    assert!(render_valuation(&missing).contains("gap: no FX rate from GBP to CHF"));

    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Growth",
        Some("growth.csv"),
        &csv("2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund\n"),
    )
    .unwrap();
    let kept = list_account_cash(&conn, Some("Growth")).unwrap();
    assert_eq!(
        kept.iter()
            .map(|row| (row.currency.as_str(), row.amount))
            .collect::<Vec<_>>(),
        vec![
            ("CHF", dec("100")),
            ("EUR", dec("10")),
            ("GBP", dec("5")),
            ("USD", dec("40")),
        ]
    );
}

#[test]
fn two_priced_positions_and_one_unpriced_keep_partial_totals_and_weights() {
    let mut conn = open_in_memory().unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Growth",
        Some("growth.csv"),
        &csv("2024-01-15,Buy,CHF,10,2,20,,,CH00SYNTH001,20,CHF,Sample CHF Fund\n"),
    )
    .unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Growth",
        Some("growth.csv"),
        &csv("2024-02-01,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund\n"),
    )
    .unwrap();
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Income",
        Some("income.csv"),
        &csv("2024-03-01,Buy,CHF,5,3,15,,,XX00SYNTH003,15,CHF,Sample Unpriced Fund\n"),
    )
    .unwrap();
    set_cash_balance(&conn, "Growth", dec("50")).unwrap();
    set_cash_balance(&conn, "Income", dec("10")).unwrap();
    set_manual_price(&conn, "CH00SYNTH001", "2024-06-01", dec("11"), "CHF", None).unwrap();
    set_manual_price(&conn, "US00SYNTH001", "2024-06-01", dec("12"), "USD", None).unwrap();
    set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0.9"), None).unwrap();

    let members = kinworth_core::list_family_members(&conn).unwrap();
    let person_a = members
        .iter()
        .find(|member| member.name == DEFAULT_PERSON_A)
        .unwrap()
        .id;
    let person_b = members
        .iter()
        .find(|member| member.name == DEFAULT_PERSON_B)
        .unwrap()
        .id;
    set_account_owner(&conn, "Growth", person_a).unwrap();
    set_account_owner(&conn, "Income", person_b).unwrap();

    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let valued = engine
        .value_portfolio(&conn, None, &CachePolicy::default())
        .unwrap();

    let priced_chf = valued
        .positions
        .iter()
        .find(|position| position.isin == "CH00SYNTH001")
        .unwrap();
    let priced_usd = valued
        .positions
        .iter()
        .find(|position| position.isin == "US00SYNTH001")
        .unwrap();
    let unpriced = valued
        .positions
        .iter()
        .find(|position| position.isin == "XX00SYNTH003")
        .unwrap();
    assert_eq!(priced_chf.market_value, Some(dec("22")));
    assert_eq!(priced_usd.market_value, Some(dec("43.2")));
    assert!(unpriced.market_value.is_none());
    assert!(unpriced.unrealized_pnl.is_none());
    assert!(matches!(
        unpriced.gap,
        Some(ValuationGap::MissingPrice { .. })
    ));

    assert_eq!(valued.unpriced_position_count, 1);
    assert_eq!(valued.missing_price_count, 1);
    assert_eq!(valued.positions_market_value, Some(dec("65.2")));
    assert_eq!(valued.cash_total, Some(dec("60")));
    assert_eq!(valued.portfolio_total, Some(dec("125.2")));
    assert_eq!(valued.unrealized_pnl, Some(dec("9.2")));

    let growth_cash = valued
        .account_cash
        .iter()
        .find(|account| account.account_label == "Growth")
        .unwrap();
    let income_cash = valued
        .account_cash
        .iter()
        .find(|account| account.account_label == "Income")
        .unwrap();
    assert_eq!(growth_cash.total_base, Some(dec("50")));
    assert_eq!(income_cash.total_base, Some(dec("10")));
    let growth_total = dec("22") + dec("43.2") + dec("50");
    let income_total = dec("10");
    assert_eq!(growth_total + income_total, dec("125.2"));

    let assets_total = valued.portfolio_total.unwrap();
    let chf_weight = priced_chf.market_value.unwrap() * dec("100") / assets_total;
    let usd_weight = priced_usd.market_value.unwrap() * dec("100") / assets_total;
    assert_eq!(chf_weight, dec("22") * dec("100") / dec("125.2"));
    assert_eq!(usd_weight, dec("43.2") * dec("100") / dec("125.2"));

    let chf_detail = get_position_detail(
        &conn,
        &PositionQuery {
            kind: "security".to_string(),
            account_key: "Growth".to_string(),
            instrument: "CH00SYNTH001".to_string(),
        },
    )
    .unwrap();
    let usd_detail = get_position_detail(
        &conn,
        &PositionQuery {
            kind: "security".to_string(),
            account_key: "Growth".to_string(),
            instrument: "US00SYNTH001".to_string(),
        },
    )
    .unwrap();
    let unpriced_detail = get_position_detail(
        &conn,
        &PositionQuery {
            kind: "security".to_string(),
            account_key: "Income".to_string(),
            instrument: "XX00SYNTH003".to_string(),
        },
    )
    .unwrap();
    assert_eq!(chf_detail.cost_basis_native, chf_detail.cost_basis_base);
    assert!(chf_detail.avg_cost_native.is_some());
    assert_eq!(usd_detail.native_currency, "USD");
    assert!(usd_detail.cost_basis_base.is_some());
    assert_eq!(
        usd_detail.cost_basis_native, None,
        "the cost is known in CHF"
    );
    assert_eq!(usd_detail.avg_cost_native, None);
    assert!(chf_detail.portfolio_weight_pct.is_some());
    assert!(usd_detail.portfolio_weight_pct.is_some());
    assert!(unpriced_detail.portfolio_weight_pct.is_none());
    assert!(unpriced_detail.market_value_base.is_none());
    assert!(unpriced_detail.missing_price);

    let mut allocation_growth = Decimal::ZERO;
    let mut allocation_income = Decimal::ZERO;
    let mut currency_chf = Decimal::ZERO;
    let mut currency_usd = Decimal::ZERO;
    for position in &valued.positions {
        let Some(market) = position.market_value else {
            continue;
        };
        if position.account_label == "Growth" {
            allocation_growth += market;
        } else if position.account_label == "Income" {
            allocation_income += market;
        }
        match position.price.as_ref().map(|quote| quote.currency.as_str()) {
            Some("USD") => currency_usd += market,
            Some("CHF") | None => currency_chf += market,
            Some(_) => {}
        }
    }
    currency_chf += valued.cash_total.unwrap();
    assert_eq!(allocation_growth, dec("65.2"));
    assert_eq!(allocation_income, Decimal::ZERO);
    assert_eq!(currency_usd, dec("43.2"));
    assert_eq!(currency_chf, dec("82"));

    let owner_a = growth_total;
    let owner_b = income_total;
    assert_eq!(owner_a + owner_b, assets_total);
    assert_eq!(
        kinworth_core::account_owner_id(&conn, "Growth").unwrap(),
        person_a
    );
    assert_eq!(
        kinworth_core::account_owner_id(&conn, "Income").unwrap(),
        person_b
    );

    let snapshot = record_net_worth_snapshot(&conn).unwrap();
    assert_eq!(snapshot.total_net_worth, dec("125.2"));
    assert_eq!(snapshot.invested_assets, dec("65.2"));
    assert_eq!(snapshot.cash_total, dec("60"));
}
