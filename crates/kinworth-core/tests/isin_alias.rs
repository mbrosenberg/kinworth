use std::str::FromStr;

use kinworth_core::{
    import_bytes, list_positions, open_in_memory, set_manual_price, upsert_isin_alias, CachePolicy,
    CachingPricingService, DepotCsvParser, NoopProvider,
};
use rust_decimal::Decimal;

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

#[test]
fn alias_merges_split_isin_history_into_one_priced_position() {
    let mut conn = open_in_memory().unwrap();
    let csv = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,CHF,10,10,100,,,IE00OLD00001,100,CHF,Sample Old Fund
2024-03-01,Buy,CHF,20,5,100,,,IE00NEW00002,100,CHF,Sample New Fund
2024-04-01,Sell,CHF,25,3,75,,,IE00NEW00002,-75,CHF,Sample New Fund
";
    import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("synthetic.csv"),
        csv.as_bytes(),
    )
    .unwrap();

    let before = list_positions(&conn).unwrap();
    let old = before
        .iter()
        .find(|position| position.isin == "IE00OLD00001")
        .unwrap();
    let new = before
        .iter()
        .find(|position| position.isin == "IE00NEW00002")
        .unwrap();
    assert_eq!(old.shares, dec("10"));
    assert_eq!(new.shares, dec("2"));

    upsert_isin_alias(&conn, "IE00OLD00001", "IE00NEW00002", Some("fund merger")).unwrap();

    let after = list_positions(&conn).unwrap();
    assert_eq!(after.len(), 1);
    let merged = &after[0];
    assert_eq!(merged.isin, "IE00NEW00002");
    assert_eq!(merged.security_name, "Sample New Fund");
    assert_eq!(merged.shares, dec("12"));
    assert_eq!(merged.cost_basis_chf, dec("160"));
    assert_eq!(merged.realized_pnl_chf, dec("35"));

    set_manual_price(&conn, "IE00NEW00002", "2024-06-01", dec("30"), "CHF", None).unwrap();
    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let valuation = engine
        .value_portfolio(&conn, None, &CachePolicy::default())
        .unwrap();
    assert_eq!(valuation.positions.len(), 1);
    let valued = &valuation.positions[0];
    assert_eq!(valued.isin, "IE00NEW00002");
    assert_eq!(valued.shares, dec("12"));
    assert_eq!(valued.market_value, Some(dec("360")));
}
