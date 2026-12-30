use std::path::PathBuf;

use kinworth_core::{
    import_bytes, list_transactions, open_in_memory, preview_import_bytes, Connection,
    DepotCsvParser,
};

fn fixture_bytes() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic_depot.csv");
    std::fs::read(path).unwrap()
}

fn table_count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

fn ledger_counts(conn: &Connection) -> (i64, i64, i64, i64) {
    (
        table_count(conn, "accounts"),
        table_count(conn, "transactions"),
        table_count(conn, "securities"),
        table_count(conn, "positions"),
    )
}

/// The dashboard offers this file for download, so it has to import as it is.
#[test]
fn the_template_imports_without_changes() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/web/public/depot-template.csv");
    let bytes = std::fs::read(path).unwrap();
    let conn = open_in_memory().unwrap();
    let preview = preview_import_bytes(&conn, &DepotCsvParser, "Sample", &bytes).unwrap();
    assert_eq!((preview.new_rows, preview.duplicate_rows), (5, 0));
    assert!(preview.skipped.is_empty());
}

#[test]
fn dry_run_classifies_new_and_duplicate_rows_without_writing() {
    let bytes = fixture_bytes();
    let mut conn = open_in_memory().unwrap();
    let before = ledger_counts(&conn);

    let first = preview_import_bytes(&conn, &DepotCsvParser, "Sample", &bytes).unwrap();
    assert_eq!(ledger_counts(&conn), before);
    assert_eq!(first.broker_profile, "Kinworth CSV");
    assert_eq!(first.account_name, "Sample");
    assert_eq!(first.account_id, None);
    assert!(first.account_would_be_created);
    assert_eq!(first.total_rows, 9);
    assert_eq!(first.new_rows, 9);
    assert_eq!(first.duplicate_rows, 0);
    assert_eq!(first.skipped_rows, 0);
    assert_eq!(first.date_from.unwrap().to_string(), "2024-01-02");
    assert_eq!(first.date_to.unwrap().to_string(), "2024-06-01");
    assert_eq!(first.sample_new_rows.len(), 5);
    assert_eq!(
        first.sample_new_rows[0].isin.as_deref(),
        Some("IE00SYNTH001")
    );
    assert!(first
        .securities
        .iter()
        .any(|security| security.isin.as_deref() == Some("IE00SYNTH001") && security.new_rows > 0));
    assert!(first
        .warnings
        .iter()
        .any(|warning| warning.contains("would be created")));

    let imported = import_bytes(&mut conn, &DepotCsvParser, "Sample", None, &bytes).unwrap();
    assert_eq!(imported.inserted, first.new_rows);
    assert_eq!(list_transactions(&conn).unwrap().len(), first.new_rows);

    let after_import = ledger_counts(&conn);
    let second = preview_import_bytes(&conn, &DepotCsvParser, "Sample", &bytes).unwrap();
    assert_eq!(ledger_counts(&conn), after_import);
    assert!(second.account_id.is_some());
    assert!(!second.account_would_be_created);
    assert_eq!(second.new_rows, 0);
    assert_eq!(second.duplicate_rows, 9);
    assert_eq!(second.sample_new_rows.len(), 0);

    let rewritten = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-02,Buy,CHF,10,2,20,0.1,0.05,IE00SYNTH001,20.15,CHF,\"Sample Equity ETF, Class A\"
2024-07-01,Buy,CHF,9,1,9,,,IE00SYNTH003,9,CHF,Sample Commodity ETF
";
    let mixed =
        preview_import_bytes(&conn, &DepotCsvParser, "Sample", rewritten.as_bytes()).unwrap();
    assert_eq!(ledger_counts(&conn), after_import);
    assert_eq!(mixed.total_rows, 2);
    assert_eq!(mixed.new_rows, 1);
    assert_eq!(mixed.duplicate_rows, 1);
    assert_eq!(mixed.sample_new_rows.len(), 1);
    assert_eq!(
        mixed.sample_new_rows[0].isin.as_deref(),
        Some("IE00SYNTH003")
    );

    let committed = import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("rewritten.csv"),
        rewritten.as_bytes(),
    )
    .unwrap();
    assert_eq!(committed.inserted, mixed.new_rows);
    assert_eq!(
        list_transactions(&conn).unwrap().len(),
        first.new_rows + mixed.new_rows
    );
}

#[test]
fn dry_run_reports_skipped_rows_and_unknown_currency() {
    let csv = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-02,Buy,USD,10,1,10,,,IE00SYNTH001,10,USD,Sample Equity ETF
2024-01-03,Transfer,CHF,0,0,0,,,,,,Cash
";
    let conn = open_in_memory().unwrap();
    let before = ledger_counts(&conn);
    let preview = preview_import_bytes(&conn, &DepotCsvParser, "Sample", csv.as_bytes()).unwrap();
    assert_eq!(ledger_counts(&conn), before);
    assert_eq!(preview.total_rows, 2);
    assert_eq!(preview.new_rows, 1);
    assert_eq!(preview.duplicate_rows, 0);
    assert_eq!(preview.skipped_rows, 1);
    assert_eq!(preview.skipped[0].row_type, "Transfer");
    assert!(preview
        .warnings
        .iter()
        .any(|warning| warning.contains("unsupported transaction type 'Transfer'")));
    assert!(preview
        .unknown_currencies
        .iter()
        .any(|currency| currency == "USD"));
    assert!(preview
        .warnings
        .iter()
        .any(|warning| warning.contains("Unknown currency 'USD'")));
}

#[test]
fn dry_run_then_import_inserts_the_reported_new_row_count() {
    let bytes = fixture_bytes();
    let mut conn = open_in_memory().unwrap();
    import_bytes(&mut conn, &DepotCsvParser, "Sample", None, &bytes).unwrap();

    let extra = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-02,Buy,CHF,10,2,20,0.1,0.05,IE00SYNTH001,20.15,CHF,\"Sample Equity ETF, Class A\"
2024-08-01,Dividend,CHF,1.00,,1.00,,,IE00SYNTH001,1.00,CHF,Sample Equity ETF
2024-08-02,Buy,CHF,8,2,16,,,IE00SYNTH002,16,CHF,Sample Bond Fund
";
    let before = ledger_counts(&conn);
    let preview = preview_import_bytes(&conn, &DepotCsvParser, "Sample", extra.as_bytes()).unwrap();
    assert_eq!(ledger_counts(&conn), before);
    assert_eq!(preview.new_rows, 2);
    assert_eq!(preview.duplicate_rows, 1);

    let outcome = import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("extra.csv"),
        extra.as_bytes(),
    )
    .unwrap();
    assert_eq!(outcome.inserted, preview.new_rows);
    assert_eq!(outcome.duplicates_skipped, preview.duplicate_rows);
}
