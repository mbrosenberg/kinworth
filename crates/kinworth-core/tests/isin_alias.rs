mod common;

use common::dec;
use kinworth_core::{
    import_bytes, list_positions, open_in_memory, set_manual_price, upsert_isin_alias, CachePolicy,
    CachingPricingService, DepotCsvParser, NoopProvider,
};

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

#[test]
fn a_rebuilt_position_takes_the_name_of_its_latest_trade() {
    let mut conn = open_in_memory().unwrap();
    // Two trades of one day follow the order of the file.
    let csv = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-04-01,Buy,CHF,10,1,10,,,IE00OLD00001,10,CHF,Old Name In April
2024-01-15,Buy,CHF,10,1,10,,,IE00OLD00001,10,CHF,Old Name In January
2024-04-01,Buy,CHF,20,1,20,,,IE00NEW00002,20,CHF,New Name In April
2024-02-01,Buy,CHF,20,1,20,,,IE00NEW00002,20,CHF,New Name In February
2024-03-01,Buy,CHF,30,1,30,,,IE00OTHER003,30,CHF,Unrelated Fund
";
    import_bytes(&mut conn, &DepotCsvParser, "Sample", None, csv.as_bytes()).unwrap();
    let names = |conn: &rusqlite::Connection| -> Vec<(String, String)> {
        list_positions(conn)
            .unwrap()
            .into_iter()
            .map(|position| (position.isin, position.security_name))
            .collect()
    };
    let named = |isin: &str, name: &str| (isin.to_string(), name.to_string());
    assert_eq!(
        names(&conn),
        [
            named("IE00NEW00002", "New Name In April"),
            named("IE00OLD00001", "Old Name In April"),
            named("IE00OTHER003", "Unrelated Fund"),
        ]
    );

    // The successor was never traded here, so it takes the name of the merged
    // trades. Both aliases have to apply to the same rebuild.
    conn.execute(
        "INSERT INTO isin_aliases (from_isin, to_isin, note, created_at)
         VALUES ('IE00NEW00002', 'IE00LATER004', NULL, '2024-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    upsert_isin_alias(&conn, "IE00OLD00001", "IE00LATER004", None).unwrap();
    assert_eq!(
        names(&conn),
        [
            named("IE00LATER004", "New Name In April"),
            named("IE00OTHER003", "Unrelated Fund"),
        ]
    );
}
